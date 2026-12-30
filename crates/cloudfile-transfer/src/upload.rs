//! Upload engine: single/multipart, proxy/direct, CRC64NVME, concurrency,
//! resume information, progress and cancellation.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use cloudfile_sdk::{
    dto::{CompleteUploadResponse, PresignedUploadDto, UploadPartsResponse, UploadSessionDto},
    error::KernelError,
    transport::{ApiClient, PresignedUpload},
};
use http::Method;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::JoinSet};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::progress::{ProgressSink, TransferPhase, TransferProgress};

pub fn crc64_nvme_base64(data: &[u8]) -> String {
    let mut digest = crc64fast_nvme::Digest::new();
    digest.write(data);
    STANDARD.encode(digest.sum64().to_be_bytes())
}

pub fn guess_content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("txt" | "md" | "csv" | "log") => "text/plain",
        Some("json") => "application/json",
        Some("html" | "htm") => "text/html",
        Some("xml") => "application/xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("zip") => "application/zip",
        Some("tar") => "application/x-tar",
        Some("gz" | "tgz") => "application/gzip",
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("xls") => "application/vnd.ms-excel",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadMode {
    Auto,
    Proxy,
    Direct,
}

#[derive(Debug, Clone)]
pub struct UploadParams {
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: Option<String>,
    pub content_type: Option<String>,
    pub target_file_id: Option<Uuid>,
    pub resume: Option<Uuid>,
    pub mode: UploadMode,
    pub transfers: usize,
}

#[derive(Debug, Clone)]
pub struct UploadResult {
    pub file: cloudfile_sdk::dto::FileDto,
    pub file_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub upload_id: Uuid,
    pub mode: String,
    pub strategy: String,
    pub resumed: bool,
}

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, KernelError> {
    serde_json::from_value(value).map_err(KernelError::from)
}

fn cancelled(cancel: Option<&CancellationToken>) -> Result<(), KernelError> {
    if cancel.is_some_and(|token| token.is_cancelled()) {
        Err(KernelError::general("transfer cancelled"))
    } else {
        Ok(())
    }
}

fn with_resume_hint(error: KernelError, upload_id: Uuid) -> KernelError {
    let mut wrapped = KernelError::new(
        error.kind,
        format!("{error} (retry with --resume {upload_id})"),
    );
    wrapped.code = error.code;
    wrapped.hint = error.hint;
    wrapped.status = error.status;
    wrapped.retry_after_seconds = error.retry_after_seconds;
    wrapped
}

pub async fn upload_file(
    client: &ApiClient,
    local_path: &Path,
    params: &UploadParams,
    sink: &dyn ProgressSink,
    cancel: Option<&CancellationToken>,
) -> Result<UploadResult, KernelError> {
    cancelled(cancel)?;
    let metadata = tokio::fs::metadata(local_path).await.map_err(|error| {
        KernelError::local_io(format!("cannot read {}: {error}", local_path.display()))
    })?;
    if !metadata.is_file() {
        return Err(KernelError::local_io(format!(
            "{} is not a regular file",
            local_path.display()
        )));
    }
    let size = i64::try_from(metadata.len())
        .map_err(|_| KernelError::usage("file is too large for the API upload size range"))?;
    let default_name = local_path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| KernelError::usage("file name is not valid UTF-8; pass --name"))?
        .to_owned();
    let content_type = params
        .content_type
        .clone()
        .unwrap_or_else(|| guess_content_type(local_path).to_owned());

    let resumed = params.resume.is_some();
    let session: UploadSessionDto = if let Some(upload_id) = params.resume {
        let current = client
            .get_json(&format!("/api/v1/uploads/{upload_id}"))
            .await?;
        let session: UploadSessionDto = decode(current)?;
        if session.size_bytes != size {
            return Err(KernelError::usage(format!(
                "resume session expects {} bytes, but local file is {size} bytes",
                session.size_bytes
            )));
        }
        session
    } else {
        let (preferred_mode, allow_fallback) = match params.mode {
            UploadMode::Auto => (Value::Null, false),
            UploadMode::Proxy => (json!("proxy"), false),
            UploadMode::Direct => (json!("direct"), true),
        };
        let body = json!({
            "parentId": params.parent_id,
            "name": params.name.clone().unwrap_or(default_name.clone()),
            "contentType": content_type,
            "sizeBytes": size,
            "preferredMode": preferred_mode,
            "allowFallback": allow_fallback,
            "targetFileId": params.target_file_id,
        });
        let session = client
            .post_json(
                &format!("/api/v1/spaces/{}/uploads", params.space_id),
                &body,
            )
            .await?;
        decode(session)?
    };

    let upload_id = session.id;
    if session.status == "committed" {
        let completed = client
            .post_empty(&format!("/api/v1/uploads/{upload_id}/complete"))
            .await?;
        let completed: CompleteUploadResponse = decode(completed)?;
        return build_result(completed, &session, resumed);
    }
    if !matches!(
        session.status.as_str(),
        "preparing" | "created" | "uploading" | "verifying" | "committing"
    ) {
        return Err(KernelError::general(format!(
            "upload session {upload_id} is {}",
            session.status
        )));
    }

    let mode = session.mode.clone();
    let strategy = session.strategy.clone();
    let part_count = session.part_count;
    let part_size = session.part_size_bytes;

    let upload_result: Result<CompleteUploadResponse, KernelError> = async {
        if strategy == "single" {
            if session.status != "verifying" && session.status != "committing" {
                upload_single_content(client, local_path, upload_id, &mode, size, sink, cancel)
                    .await?;
            }
        } else if strategy == "multipart" {
            if part_size <= 0 || part_count <= 0 {
                return Err(KernelError::general(
                    "upload session has invalid multipart parameters",
                ));
            }
            if session.status != "committing" {
                upload_multipart(
                    client,
                    local_path,
                    upload_id,
                    &mode,
                    size,
                    part_size,
                    part_count,
                    params.transfers,
                    sink,
                    cancel,
                )
                .await?;
            }
        } else {
            return Err(KernelError::general(format!(
                "unsupported upload strategy {strategy}"
            )));
        }
        let completed = client
            .post_empty(&format!("/api/v1/uploads/{upload_id}/complete"))
            .await?;
        decode(completed)
    }
    .await;

    let completed = upload_result.map_err(|error| with_resume_hint(error, upload_id))?;
    build_result(completed, &session, resumed)
}

fn build_result(
    completed: CompleteUploadResponse,
    session: &UploadSessionDto,
    resumed: bool,
) -> Result<UploadResult, KernelError> {
    let file = completed.file;
    Ok(UploadResult {
        file_id: file.id,
        name: file.name.clone(),
        size_bytes: file.size_bytes,
        file,
        upload_id: session.id,
        mode: session.mode.clone(),
        strategy: session.strategy.clone(),
        resumed,
    })
}

#[allow(clippy::too_many_arguments)]
async fn upload_single_content(
    client: &ApiClient,
    local_path: &Path,
    upload_id: Uuid,
    mode: &str,
    size: i64,
    sink: &dyn ProgressSink,
    cancel: Option<&CancellationToken>,
) -> Result<(), KernelError> {
    cancelled(cancel)?;
    let bytes = tokio::fs::read(local_path).await.map_err(|error| {
        KernelError::local_io(format!("cannot read {}: {error}", local_path.display()))
    })?;
    sink.report(TransferProgress {
        label: local_path.display().to_string(),
        phase: TransferPhase::Uploading,
        bytes: 0,
        total_bytes: Some(size.max(0) as u64),
    });
    if mode == "direct" {
        let checksum = crc64_nvme_base64(&bytes);
        let signed = client
            .post_json(
                &format!("/api/v1/uploads/{upload_id}/content/presign"),
                &json!({ "checksumValue": checksum }),
            )
            .await?;
        let signed: PresignedUploadDto = decode(signed)?;
        let presigned = PresignedUpload {
            method: signed.method,
            url: signed.url,
            headers: signed.headers.into_iter().collect(),
        };
        client.put_presigned(&presigned, Bytes::from(bytes)).await?;
    } else {
        let headers = vec![(
            "Content-Type".to_owned(),
            "application/octet-stream".to_owned(),
        )];
        let response = client
            .request_cancellable(
                Method::PUT,
                &format!("/api/v1/uploads/{upload_id}/content"),
                &headers,
                Some(Bytes::from(bytes)),
                true,
                true,
                cancel,
            )
            .await?;
        if !response.status.is_success() {
            return Err(KernelError::from_http_with_headers(
                response.status,
                &response.body,
                &response.headers,
            ));
        }
    }
    sink.report(TransferProgress {
        label: local_path.display().to_string(),
        phase: TransferPhase::Completed,
        bytes: size.max(0) as u64,
        total_bytes: Some(size.max(0) as u64),
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn upload_multipart(
    client: &ApiClient,
    local_path: &Path,
    upload_id: Uuid,
    mode: &str,
    size: i64,
    part_size: i64,
    part_count: i32,
    transfers: usize,
    sink: &dyn ProgressSink,
    cancel: Option<&CancellationToken>,
) -> Result<(), KernelError> {
    cancelled(cancel)?;
    let parts = client
        .get_json(&format!("/api/v1/uploads/{upload_id}/parts"))
        .await?;
    let parts: UploadPartsResponse = decode(parts)?;
    let mut uploaded = BTreeSet::new();
    for part in parts.parts {
        let expected = expected_part_size(size, part_size, part_count, part.part_number);
        if part.size_bytes == Some(expected) {
            uploaded.insert(part.part_number);
        }
    }
    let missing: Vec<i32> = (1..=part_count)
        .filter(|number| !uploaded.contains(number))
        .collect();
    sink.report(TransferProgress {
        label: local_path.display().to_string(),
        phase: TransferPhase::Uploading,
        bytes: 0,
        total_bytes: Some(size.max(0) as u64),
    });
    if missing.is_empty() {
        return Ok(());
    }
    let concurrency = transfers.clamp(1, 16);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut tasks = JoinSet::new();
    for part_number in missing {
        cancelled(cancel)?;
        let permit = semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| KernelError::general("upload semaphore closed"))?;
        let client = client.clone();
        let path = local_path.to_path_buf();
        let mode = mode.to_owned();
        let cancel = cancel.cloned();
        tasks.spawn(async move {
            let _permit = permit;
            cancelled(cancel.as_ref())?;
            let expected = expected_part_size(size, part_size, part_count, part_number);
            let offset = u64::try_from((i64::from(part_number) - 1) * part_size)
                .map_err(|_| KernelError::general("invalid multipart offset"))?;
            let bytes = read_part(&path, offset, expected).await?;
            upload_part(
                &client,
                upload_id,
                part_number,
                &mode,
                bytes,
                cancel.as_ref(),
            )
            .await?;
            Ok::<(), KernelError>(())
        });
    }
    let mut first_error: Option<KernelError> = None;
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
                tasks.abort_all();
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(KernelError::general(format!(
                        "upload worker task failed: {error}"
                    )));
                }
                tasks.abort_all();
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    sink.report(TransferProgress {
        label: local_path.display().to_string(),
        phase: TransferPhase::Completed,
        bytes: size.max(0) as u64,
        total_bytes: Some(size.max(0) as u64),
    });
    Ok(())
}

pub(crate) fn expected_part_size(
    total_size: i64,
    part_size: i64,
    part_count: i32,
    part_number: i32,
) -> i64 {
    if part_number == part_count {
        total_size - (i64::from(part_number) - 1) * part_size
    } else {
        part_size
    }
}

async fn read_part(path: &Path, offset: u64, length: i64) -> Result<Bytes, KernelError> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(path).await.map_err(|error| {
        KernelError::local_io(format!("cannot open {}: {error}", path.display()))
    })?;
    file.seek(std::io::SeekFrom::Start(offset)).await?;
    let mut buffer = vec![
        0_u8;
        usize::try_from(length).map_err(|_| KernelError::usage(
            "multipart part is too large for this platform"
        ))?
    ];
    file.read_exact(&mut buffer).await.map_err(|error| {
        KernelError::local_io(format!("cannot read part from {}: {error}", path.display()))
    })?;
    Ok(Bytes::from(buffer))
}

async fn upload_part(
    client: &ApiClient,
    upload_id: Uuid,
    part_number: i32,
    mode: &str,
    bytes: Bytes,
    cancel: Option<&CancellationToken>,
) -> Result<(), KernelError> {
    cancelled(cancel)?;
    if mode == "direct" {
        let checksum = crc64_nvme_base64(&bytes);
        let signed = client
            .post_json(
                &format!("/api/v1/uploads/{upload_id}/parts/{part_number}/presign"),
                &json!({ "checksumValue": checksum }),
            )
            .await?;
        let signed: PresignedUploadDto = decode(signed)?;
        let presigned = PresignedUpload {
            method: signed.method,
            url: signed.url,
            headers: signed.headers.into_iter().collect(),
        };
        client.put_presigned(&presigned, bytes).await?;
    } else {
        let headers = vec![(
            "Content-Type".to_owned(),
            "application/octet-stream".to_owned(),
        )];
        let response = client
            .request_cancellable(
                Method::PUT,
                &format!("/api/v1/uploads/{upload_id}/parts/{part_number}"),
                &headers,
                Some(bytes),
                true,
                true,
                cancel,
            )
            .await?;
        if !response.status.is_success() {
            return Err(KernelError::from_http_with_headers(
                response.status,
                &response.body,
                &response.headers,
            ));
        }
    }
    Ok(())
}

/// Recursively collect local files as (absolute path, relative path from root).
pub fn collect_local_files(root: &Path) -> Result<Vec<(PathBuf, String)>, KernelError> {
    let mut files = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let mut entries = std::fs::read_dir(&dir)
            .map_err(|error| {
                KernelError::local_io(format!("cannot read {}: {error}", dir.display()))
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| {
                KernelError::local_io(format!("cannot read {}: {error}", dir.display()))
            })?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let metadata = std::fs::metadata(&path).map_err(|error| {
                KernelError::local_io(format!("cannot stat {}: {error}", path.display()))
            })?;
            if metadata.is_dir() {
                stack.push((path, relative));
            } else if metadata.is_file() {
                files.push((path, relative));
            }
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(files)
}

/// Sleep helper used by sync retry loops.
pub async fn sleep_backoff(attempt: usize) {
    let ms = 300_u64.saturating_mul(1_u64 << attempt.min(5)).min(8_000);
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc64_nvme_matches_standard_check_vector() {
        assert_eq!(crc64_nvme_base64(b""), "AAAAAAAAAAA=");
        assert_eq!(crc64_nvme_base64(b"123456789"), "rosUhgp5mIg=");
    }

    #[test]
    fn guesses_common_content_types() {
        assert_eq!(guess_content_type(Path::new("a.txt")), "text/plain");
        assert_eq!(guess_content_type(Path::new("a.JSON")), "application/json");
        assert_eq!(
            guess_content_type(Path::new("a.bin")),
            "application/octet-stream"
        );
    }

    #[test]
    fn computes_multipart_part_boundaries() {
        assert_eq!(expected_part_size(100, 30, 4, 1), 30);
        assert_eq!(expected_part_size(100, 30, 4, 4), 10);
    }

    #[tokio::test]
    async fn reads_exact_file_ranges() {
        let path = std::env::temp_dir().join(format!(
            "cloudfile-transfer-part-{}.bin",
            Uuid::now_v7().simple()
        ));
        tokio::fs::write(&path, b"0123456789").await.unwrap();
        let bytes = read_part(&path, 3, 4).await.unwrap();
        assert_eq!(&bytes[..], b"3456");
        let _ = tokio::fs::remove_file(path).await;
    }

    #[tokio::test]
    async fn cancelled_upload_fails_before_network() {
        let client =
            ApiClient::new_public("http://127.0.0.1:1", Duration::from_secs(1), 0, false).unwrap();
        let token = CancellationToken::new();
        token.cancel();
        let error = upload_file(
            &client,
            Path::new("does-not-matter"),
            &UploadParams {
                space_id: Uuid::now_v7(),
                parent_id: None,
                name: None,
                content_type: None,
                target_file_id: None,
                resume: None,
                mode: UploadMode::Auto,
                transfers: 1,
            },
            &crate::progress::NoopProgress,
            Some(&token),
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind, cloudfile_sdk::error::ErrorKind::General);
    }
}
