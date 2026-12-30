//! Download engine: proxy/presigned streams, Range resume, version targets,
//! span counts, cancellation and verification.

use std::path::Path;

use cloudfile_sdk::{
    error::KernelError,
    transport::{ApiClient, DownloadOutcome},
};
use http::{HeaderMap, Method, StatusCode};
use http_body_util::BodyExt;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::progress::{ProgressSink, TransferPhase, TransferProgress};

#[derive(Debug, Clone)]
pub struct DownloadRequest<'a> {
    pub path_or_url: &'a str,
    pub output: &'a Path,
    pub resume: bool,
    pub expected_size: Option<u64>,
    pub label: &'a str,
}

fn cancelled(cancel: Option<&CancellationToken>) -> Result<(), KernelError> {
    if cancel.is_some_and(|token| token.is_cancelled()) {
        Err(KernelError::general("transfer cancelled"))
    } else {
        Ok(())
    }
}

pub async fn download_file(
    client: &ApiClient,
    request: &DownloadRequest<'_>,
    sink: &dyn ProgressSink,
    cancel: Option<&CancellationToken>,
) -> Result<DownloadOutcome, KernelError> {
    cancelled(cancel)?;
    if let Some(parent) = request.output.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await?;
    }
    let url = client.url(request.path_or_url);
    let mut existing = if request.resume && request.output.exists() {
        tokio::fs::metadata(request.output).await?.len()
    } else {
        0
    };
    let resumed_from = existing;
    let policy = client.retry_policy();
    let attempts = (policy.max_retries as usize).saturating_add(1);
    let mut last_error: Option<KernelError> = None;

    for attempt in 0..attempts {
        cancelled(cancel)?;
        let headers: Vec<(String, String)> = if existing > 0 {
            vec![("Range".to_owned(), format!("bytes={existing}-"))]
        } else {
            Vec::new()
        };
        sink.report(TransferProgress {
            label: request.label.to_owned(),
            phase: TransferPhase::Downloading,
            bytes: existing,
            total_bytes: request.expected_size,
        });
        let mut response = match client
            .open_stream(Method::GET, &url, &headers, None, true, cancel)
            .await
        {
            Ok(response) => response,
            Err(error) if error.kind == cloudfile_sdk::error::ErrorKind::Network => {
                if attempt + 1 < attempts {
                    tokio::time::sleep(policy.delay(attempt, &HeaderMap::new())).await;
                    last_error = Some(error);
                    continue;
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        let status = response.status;
        let response_headers = response.headers.clone();
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            return Err(KernelError::conflict(
                "range not satisfiable: local file may already be complete",
            ));
        }
        if !status.is_success() {
            let body = tokio::time::timeout(client.timeout(), response.body.collect())
                .await
                .map_err(|_| KernelError::network("error response timed out"))?
                .map_err(|error| {
                    KernelError::network(format!("failed to read error response: {error}"))
                })?
                .to_bytes();
            let error = KernelError::from_http_with_headers(status, &body, &response_headers);
            let retryable = matches!(status.as_u16(), 408 | 425 | 429 | 500 | 502 | 503 | 504);
            if retryable && attempt + 1 < attempts {
                tokio::time::sleep(policy.delay(attempt, &response_headers)).await;
                last_error = Some(error);
                continue;
            }
            return Err(error);
        }
        let append = status == StatusCode::PARTIAL_CONTENT && existing > 0;
        let mut file = if append {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(request.output)
                .await?
        } else {
            tokio::fs::File::create(request.output).await?
        };
        let mut written = if append { existing } else { 0 };
        let mut stream_error: Option<KernelError> = None;
        loop {
            cancelled(cancel)?;
            let next = tokio::time::timeout(client.timeout(), response.body.frame());
            let frame = match cancel {
                Some(token) => tokio::select! {
                    _ = token.cancelled() => {
                        return Err(KernelError::general("transfer cancelled"));
                    }
                    result = next => result,
                },
                None => next.await,
            };
            match frame {
                Ok(Some(Ok(frame))) => {
                    if let Some(data) = frame.data_ref() {
                        file.write_all(data).await?;
                        written += data.len() as u64;
                        sink.report(TransferProgress {
                            label: request.label.to_owned(),
                            phase: TransferPhase::Downloading,
                            bytes: written,
                            total_bytes: request.expected_size,
                        });
                    }
                }
                Ok(Some(Err(error))) => {
                    stream_error = Some(KernelError::network(format!(
                        "download stream failed: {error}"
                    )));
                    break;
                }
                Ok(None) => break,
                Err(_) => {
                    stream_error = Some(KernelError::network("download stream timed out"));
                    break;
                }
            }
        }
        let _ = file.flush().await;
        if let Some(error) = stream_error {
            existing = written;
            if attempt + 1 < attempts {
                last_error = Some(error);
                tokio::time::sleep(policy.delay(attempt, &HeaderMap::new())).await;
                continue;
            }
            return Err(error);
        }
        if let Some(expected) = request.expected_size
            && written != expected
        {
            return Err(KernelError::validation(format!(
                "downloaded size mismatch for {}: expected {expected} bytes, got {written}",
                request.label
            )));
        }
        sink.report(TransferProgress {
            label: request.label.to_owned(),
            phase: TransferPhase::Completed,
            bytes: written,
            total_bytes: Some(written),
        });
        return Ok(DownloadOutcome {
            written_bytes: written.saturating_sub(resumed_from),
            total_bytes: written,
            resumed_from,
        });
    }
    Err(last_error.unwrap_or_else(|| KernelError::network("download failed after retries")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancelled_download_fails_before_network() {
        let client = ApiClient::new_public(
            "http://127.0.0.1:1",
            std::time::Duration::from_secs(1),
            0,
            false,
        )
        .unwrap();
        let token = CancellationToken::new();
        token.cancel();
        let output = std::env::temp_dir().join("cloudfile-cancelled-download");
        let error = download_file(
            &client,
            &DownloadRequest {
                path_or_url: "/api/v1/files/x/content",
                output: &output,
                resume: false,
                expected_size: None,
                label: "test",
            },
            &crate::progress::NoopProgress,
            Some(&token),
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind, cloudfile_sdk::error::ErrorKind::General);
    }
}
