//! Compatibility suite for an S3-compatible backend (RustFS in development).
//!
//! Run inside the dev container with:
//!
//! ```text
//! cargo test -p cloudfile-storage --test rustfs -- --ignored --nocapture
//! ```

use std::{process::Stdio, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use bytes::Bytes;
use cloudfile_storage::{PresignedRequest, S3Config, S3Storage, StorageError};
use tokio::{io::AsyncWriteExt, process::Command};
use uuid::Uuid;

const MIB: usize = 1024 * 1024;

fn payload(len: usize, seed: u64) -> Bytes {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut data = Vec::with_capacity(len);
    for _ in 0..len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        data.push((state >> 33) as u8);
    }
    Bytes::from(data)
}

fn crc64_nvme(data: &[u8]) -> String {
    let mut digest = crc64fast_nvme::Digest::new();
    digest.write(data);
    BASE64.encode(digest.sum64().to_be_bytes())
}

async fn curl_put(request: &PresignedRequest, body: Bytes) -> u16 {
    let mut command = Command::new("curl");
    command
        .args(["-sS", "-w", "\n%{http_code}", "-X", "PUT"])
        .args(["-H", "Content-Type:", "--data-binary", "@-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in &request.headers {
        if name.eq_ignore_ascii_case("host") {
            continue;
        }
        command.args(["-H", &format!("{name}: {value}")]);
    }
    command.arg(&request.url);

    let mut child = command
        .spawn()
        .expect("curl is installed in the test image");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(&body)
        .await
        .expect("presigned body can be sent");
    let output = child.wait_with_output().await.expect("curl completes");
    assert!(
        output.status.success(),
        "curl PUT failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (body, status) = stdout
        .rsplit_once('\n')
        .expect("curl prints body and status");
    let status = status
        .trim()
        .parse::<u16>()
        .expect("curl prints an HTTP status");
    if status != 200 {
        eprintln!(
            "curl PUT failed: status={status} headers={:?} body={body}",
            request.headers
        );
    }
    status
}

async fn curl_preflight(url: &str, origin: &str) -> (u16, Option<String>) {
    let output = Command::new("curl")
        .args([
            "-sS",
            "-o",
            "/dev/null",
            "-D",
            "-",
            "-X",
            "OPTIONS",
            "-H",
            &format!("Origin: {origin}"),
            "-H",
            "Access-Control-Request-Method: PUT",
            "-H",
            "Access-Control-Request-Headers: content-type",
            url,
        ])
        .output()
        .await
        .expect("curl completes");
    assert!(
        output.status.success(),
        "curl preflight failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let headers = String::from_utf8_lossy(&output.stdout);
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .expect("curl prints an HTTP status line");
    let allow_origin = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("access-control-allow-origin")
            .then(|| value.trim().to_owned())
    });
    (status, allow_origin)
}

async fn curl_get(request: &PresignedRequest) -> (u16, Bytes) {
    let path = std::env::temp_dir().join(format!("cloudfile-presign-{}.bin", Uuid::now_v7()));
    let mut command = Command::new("curl");
    command
        .args(["-sS", "-o"])
        .arg(&path)
        .args(["-w", "%{http_code}", "-X", "GET"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in &request.headers {
        if name.eq_ignore_ascii_case("host") {
            continue;
        }
        command.args(["-H", &format!("{name}: {value}")]);
    }
    command.arg(&request.url);

    let output = command.output().await.expect("curl completes");
    assert!(
        output.status.success(),
        "curl GET failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u16>()
        .expect("curl prints an HTTP status");
    let body = if status == 200 {
        let body = tokio::fs::read(&path)
            .await
            .expect("curl wrote response body");
        Bytes::from(body)
    } else {
        Bytes::new()
    };
    let _ = tokio::fs::remove_file(&path).await;
    (status, body)
}

#[tokio::test]
#[ignore = "requires S3-compatible service (CLOUDFILE_S3_* environment)"]
async fn rustfs_core_compatibility() {
    let config = S3Config::from_env().expect("storage env is configured");
    let storage = S3Storage::new(config);
    storage.ensure_bucket().await.expect("bucket exists");

    let run = Uuid::now_v7();
    let prefix = format!("compat/{run}");

    eprintln!(
        "== single PUT > 16 MiB with {}",
        storage.checksum_algorithm()
    );
    let single_key = format!("{prefix}/single.bin");
    let single = payload(20 * MIB + 123, 1);
    let single_crc = crc64_nvme(&single);
    let put = storage
        .put_object(&single_key, single.clone())
        .await
        .expect("single PutObject succeeds");
    assert_eq!(
        put.checksum_crc64_nvme.as_deref(),
        Some(single_crc.as_str())
    );

    let head = storage
        .head_object(&single_key)
        .await
        .expect("HEAD succeeds");
    assert_eq!(head.content_length, single.len() as u64);
    assert_eq!(
        head.checksum_crc64_nvme.as_deref(),
        Some(single_crc.as_str())
    );
    assert_eq!(head.checksum_type.as_deref(), Some("FULL_OBJECT"));

    let downloaded = storage
        .get_object(&single_key)
        .await
        .expect("full GET succeeds");
    assert_eq!(downloaded, single);

    let range_start = (16 * MIB - 100) as u64;
    let range_end = range_start + 4095;
    let range = storage
        .get_object_range(&single_key, range_start, range_end)
        .await
        .expect("range GET succeeds");
    assert_eq!(
        range,
        single.slice(range_start as usize..=range_end as usize)
    );

    eprintln!("== multipart upload with CRC64NVME full-object checksum");
    let multipart_key = format!("{prefix}/multipart.bin");
    let part_1 = payload(5 * MIB, 2);
    let part_2 = payload(5 * MIB, 3);
    let part_3 = payload(MIB + 333, 4);
    let whole = Bytes::from([part_1.as_ref(), part_2.as_ref(), part_3.as_ref()].concat());
    let whole_crc = crc64_nvme(&whole);

    let upload_id = storage
        .create_multipart_upload(&multipart_key)
        .await
        .expect("CreateMultipartUpload succeeds");

    let uploaded_1 = storage
        .upload_part(&multipart_key, &upload_id, 1, part_1.clone())
        .await
        .expect("part 1 upload succeeds");
    let uploaded_2 = storage
        .upload_part(&multipart_key, &upload_id, 2, part_2.clone())
        .await
        .expect("part 2 upload succeeds");
    let uploaded_3 = storage
        .upload_part(&multipart_key, &upload_id, 3, part_3.clone())
        .await
        .expect("part 3 upload succeeds");
    assert_eq!(
        uploaded_1.checksum_crc64_nvme.as_deref(),
        Some(crc64_nvme(&part_1).as_str())
    );

    let listed = storage
        .list_parts(&multipart_key, &upload_id)
        .await
        .expect("ListParts succeeds");
    assert_eq!(
        listed
            .iter()
            .map(|part| part.part_number)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(listed[0].size, Some(part_1.len() as u64));

    let completed = storage
        .complete_multipart_upload(
            &multipart_key,
            &upload_id,
            &[uploaded_1, uploaded_2, uploaded_3],
            Some(&whole_crc),
            Some(whole.len() as u64),
        )
        .await
        .expect("CompleteMultipartUpload succeeds");
    assert_eq!(
        completed.checksum_crc64_nvme.as_deref(),
        Some(whole_crc.as_str())
    );

    let multipart_head = storage
        .head_object(&multipart_key)
        .await
        .expect("multipart HEAD succeeds");
    assert_eq!(multipart_head.content_length, whole.len() as u64);
    assert_eq!(
        multipart_head.checksum_crc64_nvme.as_deref(),
        Some(whole_crc.as_str())
    );
    assert_eq!(multipart_head.checksum_type.as_deref(), Some("FULL_OBJECT"));
    assert_eq!(storage.get_object(&multipart_key).await.unwrap(), whole);

    eprintln!("== presigned PUT/GET");
    let presigned_key = format!("{prefix}/presigned.bin");
    let presigned_body = payload(2 * MIB + 77, 5);
    let presigned_put = storage
        .presign_put(&presigned_key, Duration::from_secs(900))
        .await
        .expect("presign PUT");
    assert_eq!(
        curl_put(&presigned_put, presigned_body.clone()).await,
        200,
        "presigned PUT status"
    );

    let presigned_head = storage
        .head_object(&presigned_key)
        .await
        .expect("presigned object exists");
    assert_eq!(presigned_head.content_length, presigned_body.len() as u64);

    let presigned_get = storage
        .presign_get(&presigned_key, Duration::from_secs(900))
        .await
        .expect("presign GET");
    let (status, body) = curl_get(&presigned_get).await;
    assert_eq!(status, 200);
    assert_eq!(body, presigned_body);

    eprintln!("== CORS preflight for browser direct upload");
    let origin = "http://localhost:5173";
    let (preflight_status, allow_origin) = curl_preflight(&presigned_put.url, origin).await;
    assert!(
        matches!(preflight_status, 200 | 204),
        "preflight status was {preflight_status}"
    );
    assert_eq!(
        allow_origin.as_deref(),
        Some(origin),
        "RustFS must allow the configured SPA origin"
    );

    eprintln!("== presigned UploadPart and abort");
    let abort_key = format!("{prefix}/aborted.bin");
    let abort_upload_id = storage
        .create_multipart_upload(&abort_key)
        .await
        .expect("CreateMultipartUpload for abort test");
    let abort_part = payload(5 * MIB, 6);
    let abort_part_checksum = crc64_nvme(&abort_part);
    let presigned_part = storage
        .presign_upload_part(
            &abort_key,
            &abort_upload_id,
            1,
            &abort_part_checksum,
            Duration::from_secs(900),
        )
        .await
        .expect("presign UploadPart");
    assert_eq!(
        curl_put(&presigned_part, abort_part.clone()).await,
        200,
        "presigned UploadPart status"
    );
    let listed = storage
        .list_parts(&abort_key, &abort_upload_id)
        .await
        .expect("ListParts sees presigned part");
    let listed_part = &listed[0];
    assert_eq!(
        listed_part.checksum_crc64_nvme.as_deref(),
        Some(abort_part_checksum.as_str())
    );
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].size, Some(abort_part.len() as u64));

    storage
        .abort_multipart_upload(&abort_key, &abort_upload_id)
        .await
        .expect("AbortMultipartUpload succeeds");
    assert!(
        storage
            .list_parts(&abort_key, &abort_upload_id)
            .await
            .is_err(),
        "aborted upload must not be listable"
    );

    eprintln!("== delete and 404 semantics");
    for key in [&single_key, &multipart_key, &presigned_key, &abort_key] {
        storage
            .delete_object(key)
            .await
            .expect("DeleteObject succeeds");
    }
    assert!(matches!(
        storage.head_object(&single_key).await,
        Err(StorageError::NotFound(_))
    ));

    eprintln!("== rustfs compatibility suite passed");
}
