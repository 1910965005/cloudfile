//! Upload/download transfer engine: single/multipart, proxy/direct, checksum,
//! bounded retries, concurrency and resume.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::JoinSet};
use uuid::Uuid;

use crate::{
    args::UploadModeArg,
    client::{ApiClient, PresignedUpload, expect_i64, expect_string},
    error::{CliError, CliResult},
    output::Output,
};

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

#[derive(Debug, Clone)]
pub struct UploadParams {
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: Option<String>,
    pub content_type: Option<String>,
    pub target_file_id: Option<Uuid>,
    pub resume: Option<Uuid>,
    pub mode: UploadModeArg,
    pub transfers: usize,
}

#[derive(Debug, Clone)]
pub struct UploadResult {
    pub file: Value,
    pub file_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub upload_id: Uuid,
    pub mode: String,
    pub strategy: String,
    pub resumed: bool,
}

pub async fn upload_file(
    client: &ApiClient,
    output: &Output,
    local_path: &Path,
    params: &UploadParams,
) -> CliResult<UploadResult> {
    let metadata = tokio::fs::metadata(local_path).await.map_err(|error| {
        CliError::local_io(format!("cannot read {}: {error}", local_path.display()))
    })?;
    if !metadata.is_file() {
        return Err(CliError::local_io(format!(
            "{} is not a regular file",
            local_path.display()
        )));
    }
    let size = i64::try_from(metadata.len())
        .map_err(|_| CliError::usage("file is too large for the API upload size range"))?;
    let default_name = local_path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| CliError::usage("file name is not valid UTF-8; pass --name"))?
        .to_owned();
    let content_type = params
        .content_type
        .clone()
        .unwrap_or_else(|| guess_content_type(local_path).to_owned());

    let resumed = params.resume.is_some();
    let session = if let Some(upload_id) = params.resume {
        let current = client
            .get_json(&format!("/api/v1/uploads/{upload_id}"))
            .await?;
        let session_size = expect_i64(&current, "sizeBytes")?;
        if session_size != size {
            return Err(CliError::usage(format!(
                "resume session expects {session_size} bytes, but local file is {size} bytes"
            )));
        }
        current
    } else {
        let (preferred_mode, allow_fallback) = match params.mode {
            UploadModeArg::Auto => (Value::Null, false),
            UploadModeArg::Proxy => (json!("proxy"), false),
            UploadModeArg::Direct => (json!("direct"), true),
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
        client
            .post_json(
                &format!("/api/v1/spaces/{}/uploads", params.space_id),
                &body,
            )
            .await?
    };

    let upload_id = Uuid::parse_str(expect_string(&session, "id")?)
        .map_err(|_| CliError::general("upload session has invalid id"))?;
    let status = expect_string(&session, "status")?.to_owned();
    if status == "committed" {
        let completed = client
            .post_empty(&format!("/api/v1/uploads/{upload_id}/complete"))
            .await?;
        return build_result(completed, upload_id, &session, resumed);
    }
    if !matches!(status.as_str(), "created" | "uploading" | "verifying") {
        return Err(CliError::general(format!(
            "upload session {upload_id} is {status}"
        )));
    }

    let mode = expect_string(&session, "mode")?.to_owned();
    let strategy = expect_string(&session, "strategy")?.to_owned();
    let part_count = expect_i64(&session, "partCount")?.max(0) as i32;
    let part_size = expect_i64(&session, "partSizeBytes")?;

    let upload_result: CliResult<Value> = async {
        if strategy == "single" {
            if status != "verifying" {
                upload_single_content(client, output, local_path, upload_id, &mode, size).await?;
            }
        } else if strategy == "multipart" {
            if part_size <= 0 || part_count <= 0 {
                return Err(CliError::general(
                    "upload session has invalid multipart parameters",
                ));
            }
            upload_multipart(
                client,
                output,
                local_path,
                upload_id,
                &mode,
                size,
                part_size,
                part_count,
                params.transfers,
            )
            .await?;
        } else {
            return Err(CliError::general(format!(
                "unsupported upload strategy {strategy}"
            )));
        }
        client
            .post_empty(&format!("/api/v1/uploads/{upload_id}/complete"))
            .await
    }
    .await;

    let completed = upload_result.map_err(|upload_error| {
        CliError::new(
            upload_error.exit_code,
            format!("{upload_error} (retry with --resume {upload_id})"),
        )
    })?;
    build_result(completed, upload_id, &session, resumed)
}

fn build_result(
    completed: Value,
    upload_id: Uuid,
    session: &Value,
    resumed: bool,
) -> CliResult<UploadResult> {
    let file = completed
        .get("file")
        .cloned()
        .unwrap_or_else(|| completed.clone());
    let file_id = Uuid::parse_str(expect_string(&file, "id")?)
        .map_err(|_| CliError::general("complete response has invalid file id"))?;
    let name = expect_string(&file, "name")?.to_owned();
    let size_bytes = expect_i64(&file, "sizeBytes")?;
    Ok(UploadResult {
        file,
        file_id,
        name,
        size_bytes,
        upload_id,
        mode: expect_string(session, "mode")
            .unwrap_or("unknown")
            .to_owned(),
        strategy: expect_string(session, "strategy")
            .unwrap_or("unknown")
            .to_owned(),
        resumed,
    })
}

async fn upload_single_content(
    client: &ApiClient,
    output: &Output,
    local_path: &Path,
    upload_id: Uuid,
    mode: &str,
    size: i64,
) -> CliResult<()> {
    let bytes = tokio::fs::read(local_path).await.map_err(|error| {
        CliError::local_io(format!("cannot read {}: {error}", local_path.display()))
    })?;
    if mode == "direct" {
        let checksum = crc64_nvme_base64(&bytes);
        let signed = client
            .post_json(
                &format!("/api/v1/uploads/{upload_id}/content/presign"),
                &json!({ "checksumValue": checksum }),
            )
            .await?;
        let presigned = PresignedUpload::from_value(&signed)?;
        output.progress(format!(
            "uploading {} bytes (direct, crc64={checksum})",
            bytes.len()
        ));
        client.put_presigned(&presigned, Bytes::from(bytes)).await?;
    } else {
        output.progress(format!("uploading {} bytes (proxy)", bytes.len()));
        let headers = vec![(
            "Content-Type".to_owned(),
            "application/octet-stream".to_owned(),
        )];
        let response = client
            .request(
                Method::PUT,
                &format!("/api/v1/uploads/{upload_id}/content"),
                &headers,
                Some(Bytes::from(bytes)),
                true,
                true,
            )
            .await?;
        if !response.status.is_success() {
            return Err(CliError::from_http(response.status, &response.body));
        }
    }
    output.debug(format!("single upload content sent (size={size})"));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn upload_multipart(
    client: &ApiClient,
    output: &Output,
    local_path: &Path,
    upload_id: Uuid,
    mode: &str,
    size: i64,
    part_size: i64,
    part_count: i32,
    transfers: usize,
) -> CliResult<()> {
    let parts = client
        .get_json(&format!("/api/v1/uploads/{upload_id}/parts"))
        .await?;
    let mut uploaded = BTreeSet::new();
    for part in parts
        .get("parts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(number) = part.get("partNumber").and_then(Value::as_i64) {
            let expected = expected_part_size(size, part_size, part_count, number as i32);
            let actual = part.get("sizeBytes").and_then(Value::as_i64);
            if actual == Some(expected) {
                uploaded.insert(number as i32);
            }
        }
    }
    let missing: Vec<i32> = (1..=part_count)
        .filter(|number| !uploaded.contains(number))
        .collect();
    output.progress(format!(
        "multipart upload: {} part(s), {} already uploaded, {} to send (mode={mode}, concurrency={})",
        part_count,
        uploaded.len(),
        missing.len(),
        transfers.clamp(1, 16)
    ));
    if missing.is_empty() {
        return Ok(());
    }
    let concurrency = transfers.clamp(1, 16);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut tasks = JoinSet::new();
    for part_number in missing {
        let permit = semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| CliError::general("upload semaphore closed"))?;
        let client = client.clone();
        let output = *output;
        let path = local_path.to_path_buf();
        let mode = mode.to_owned();
        tasks.spawn(async move {
            let _permit = permit;
            let expected = expected_part_size(size, part_size, part_count, part_number);
            let offset = u64::try_from((part_number as i64 - 1) * part_size)
                .map_err(|_| CliError::general("invalid multipart offset"))?;
            let bytes = read_part(&path, offset, expected).await?;
            upload_part(&client, &output, upload_id, part_number, &mode, bytes).await?;
            Ok::<(), CliError>(())
        });
    }
    let mut first_error: Option<CliError> = None;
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
                    first_error = Some(CliError::general(format!(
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
    Ok(())
}

fn expected_part_size(total_size: i64, part_size: i64, part_count: i32, part_number: i32) -> i64 {
    if part_number == part_count {
        total_size - (i64::from(part_number) - 1) * part_size
    } else {
        part_size
    }
}

async fn read_part(path: &Path, offset: u64, length: i64) -> CliResult<Bytes> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|error| CliError::local_io(format!("cannot open {}: {error}", path.display())))?;
    file.seek(std::io::SeekFrom::Start(offset)).await?;
    let mut buffer = vec![
        0_u8;
        usize::try_from(length).map_err(|_| CliError::usage(
            "multipart part is too large for this platform"
        ))?
    ];
    file.read_exact(&mut buffer).await.map_err(|error| {
        CliError::local_io(format!("cannot read part from {}: {error}", path.display()))
    })?;
    Ok(Bytes::from(buffer))
}

async fn upload_part(
    client: &ApiClient,
    output: &Output,
    upload_id: Uuid,
    part_number: i32,
    mode: &str,
    bytes: Bytes,
) -> CliResult<()> {
    if mode == "direct" {
        let checksum = crc64_nvme_base64(&bytes);
        let signed = client
            .post_json(
                &format!("/api/v1/uploads/{upload_id}/parts/{part_number}/presign"),
                &json!({ "checksumValue": checksum }),
            )
            .await?;
        let presigned = PresignedUpload::from_value(&signed)?;
        output.progress(format!(
            "uploading part {part_number} ({} bytes, direct)",
            bytes.len()
        ));
        client.put_presigned(&presigned, bytes).await?;
    } else {
        output.progress(format!(
            "uploading part {part_number} ({} bytes, proxy)",
            bytes.len()
        ));
        let headers = vec![(
            "Content-Type".to_owned(),
            "application/octet-stream".to_owned(),
        )];
        let response = client
            .request(
                Method::PUT,
                &format!("/api/v1/uploads/{upload_id}/parts/{part_number}"),
                &headers,
                Some(bytes),
                true,
                true,
            )
            .await?;
        if !response.status.is_success() {
            return Err(CliError::from_http(response.status, &response.body));
        }
    }
    Ok(())
}

/// Recursively collect local files as (absolute path, relative path from root).
pub fn collect_local_files(root: &Path) -> CliResult<Vec<(PathBuf, String)>> {
    let mut files = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let mut entries = std::fs::read_dir(&dir)
            .map_err(|error| CliError::local_io(format!("cannot read {}: {error}", dir.display())))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| {
                CliError::local_io(format!("cannot read {}: {error}", dir.display()))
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
                CliError::local_io(format!("cannot stat {}: {error}", path.display()))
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
}
