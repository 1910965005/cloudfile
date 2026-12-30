//! HTTP transport, retry/cancellation and TLS root-provider boundary.
//!
//! This is the single network execution layer for the shared client kernel.
//! It keeps the existing CLI behavior: hyper HTTP/1 + rustls native roots,
//! bearer authentication, bounded retries for idempotent requests, JSON error
//! parsing, presigned direct-upload PUTs and streaming Range downloads.

use std::{collections::BTreeMap, fmt, future::Future, path::Path, sync::Arc, time::Duration};

use bytes::Bytes;
use http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::error::KernelError;

type HttpsClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

/// Platform injection point for TLS root certificates.
///
/// The default implementation preserves the CLI's native-root behavior; future
/// Android builds can provide a platform-specific root provider.
pub trait TlsRootsProvider: Send + Sync {
    fn https_connector(&self) -> Result<HttpsConnector<HttpConnector>, KernelError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NativeRootsProvider;

impl TlsRootsProvider for NativeRootsProvider {
    fn https_connector(&self) -> Result<HttpsConnector<HttpConnector>, KernelError> {
        #[allow(deprecated)]
        let connector = HttpsConnectorBuilder::new()
            .with_native_roots()
            .map_err(|error| KernelError::network(format!("TLS roots unavailable: {error}")))?
            .https_or_http()
            .enable_http1()
            .build();
        Ok(connector)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
    pub max_retry_after_seconds: u64,
}

impl RetryPolicy {
    pub fn new(max_retries: u32) -> Self {
        Self {
            max_retries,
            base_delay_ms: 300,
            max_delay_ms: 8_000,
            max_retry_after_seconds: 30,
        }
    }

    pub fn disabled() -> Self {
        Self::new(0)
    }

    pub fn delay(&self, attempt: usize, headers: &HeaderMap) -> Duration {
        if let Some(retry_after) = headers
            .get(header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
        {
            return Duration::from_secs(retry_after.min(self.max_retry_after_seconds));
        }
        let base_ms = self.base_delay_ms.saturating_mul(1_u64 << attempt.min(5));
        Duration::from_millis(base_ms.min(self.max_delay_ms))
    }
}

pub type DiagnosticCallback = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct ApiResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl ApiResponse {
    pub fn into_json(self) -> Result<Value, KernelError> {
        if !self.status.is_success() {
            return Err(KernelError::from_http_with_headers(
                self.status,
                &self.body,
                &self.headers,
            ));
        }
        if self.body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&self.body)
            .map_err(|error| KernelError::general(format!("invalid JSON response: {error}")))
    }
}

#[derive(Debug, Clone)]
pub struct PresignedUpload {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

impl PresignedUpload {
    pub fn from_value(value: &Value) -> Result<Self, KernelError> {
        let method = value
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| KernelError::general("presign response is missing method"))?
            .to_owned();
        let url = value
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| KernelError::general("presign response is missing url"))?
            .to_owned();
        let headers = value
            .get("headers")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .filter_map(|(key, value)| {
                        value.as_str().map(|text| (key.clone(), text.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            method,
            url,
            headers,
        })
    }
}

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    pub written_bytes: u64,
    pub total_bytes: u64,
    pub resumed_from: u64,
}

/// Streaming response for long-lived endpoints such as SSE; the caller owns
/// frame/body consumption and cancellation.
pub struct StreamResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: hyper::body::Incoming,
}

#[derive(Clone)]
pub struct ApiClient {
    base_url: String,
    token: String,
    client: HttpsClient,
    timeout: Duration,
    retry_policy: RetryPolicy,
    verbose: bool,
    diagnostic: Option<DiagnosticCallback>,
}

impl fmt::Debug for ApiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiClient")
            .field("base_url", &self.base_url)
            .field("timeout", &self.timeout)
            .field("retry_policy", &self.retry_policy)
            .field("verbose", &self.verbose)
            .finish_non_exhaustive()
    }
}

async fn cancel_or<F, T>(cancel: Option<&CancellationToken>, future: F) -> Result<T, KernelError>
where
    F: Future<Output = Result<T, KernelError>>,
{
    if let Some(token) = cancel {
        tokio::select! {
            _ = token.cancelled() => Err(KernelError::general("request cancelled")),
            result = future => result,
        }
    } else {
        future.await
    }
}

impl ApiClient {
    pub fn new(
        base_url: &str,
        token: &str,
        timeout: Duration,
        retries: u32,
        verbose: bool,
    ) -> Result<Self, KernelError> {
        Self::with_roots_provider(
            base_url,
            token,
            timeout,
            retries,
            verbose,
            &NativeRootsProvider,
        )
    }

    pub fn with_roots_provider(
        base_url: &str,
        token: &str,
        timeout: Duration,
        retries: u32,
        verbose: bool,
        roots: &dyn TlsRootsProvider,
    ) -> Result<Self, KernelError> {
        let connector = roots.https_connector()?;
        let client = Client::builder(TokioExecutor::new()).build(connector);
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            client,
            timeout,
            retry_policy: RetryPolicy::new(retries),
            verbose,
            diagnostic: None,
        })
    }

    /// Create an unauthenticated client for public device-flow endpoints.
    pub fn new_public(
        base_url: &str,
        timeout: Duration,
        retries: u32,
        verbose: bool,
    ) -> Result<Self, KernelError> {
        Self::new(base_url, "", timeout, retries, verbose)
    }

    pub fn with_diagnostic(mut self, callback: DiagnosticCallback) -> Self {
        self.diagnostic = Some(callback);
        self
    }

    pub fn with_retry_policy(mut self, retry_policy: RetryPolicy) -> Self {
        self.retry_policy = retry_policy;
        self
    }

    pub fn retry_policy(&self) -> RetryPolicy {
        self.retry_policy
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// POST JSON without an Authorization header and without automatic
    /// retries (device polling needs to observe pending/slow_down responses).
    pub async fn post_public_json(
        &self,
        path: &str,
        body: &Value,
    ) -> Result<ApiResponse, KernelError> {
        let body_bytes = Bytes::from(serde_json::to_vec(body)?);
        let headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
        self.request(Method::POST, path, &headers, Some(body_bytes), false, false)
            .await
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn url(&self, path_or_url: &str) -> String {
        if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
            path_or_url.to_owned()
        } else {
            format!("{}{}", self.base_url, path_or_url)
        }
    }

    fn emit_debug(&self, message: &str) {
        if !self.verbose {
            return;
        }
        if let Some(callback) = &self.diagnostic {
            callback(message);
        } else {
            eprintln!("debug: {message}");
        }
    }

    fn build_request(
        &self,
        method: &Method,
        url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
    ) -> Result<Request<Full<Bytes>>, KernelError> {
        let mut builder = Request::builder().method(method.clone()).uri(url);
        let mut has_content_type = false;
        if authorized {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {}", self.token));
            builder = builder.header(header::ACCEPT, "application/json");
        }
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("content-type") {
                has_content_type = true;
            }
            builder = builder.header(name.as_str(), value.as_str());
        }
        let send_body = if let Some(body) = body {
            builder = builder.header(header::CONTENT_LENGTH, body.len().to_string());
            if authorized && !has_content_type {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
            }
            body
        } else {
            Bytes::new()
        };
        builder.body(Full::new(send_body)).map_err(|error| {
            KernelError::general(format!("failed to build request for {url}: {error}"))
        })
    }

    async fn send_once(
        &self,
        method: &Method,
        url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
        cancel: Option<&CancellationToken>,
    ) -> Result<ApiResponse, KernelError> {
        let request = self.build_request(method, url, headers, body, authorized)?;
        let response = cancel_or(cancel, async {
            let response = tokio::time::timeout(self.timeout, self.client.request(request))
                .await
                .map_err(|_| KernelError::network(format!("request timed out: {method} {url}")))?
                .map_err(|error| {
                    KernelError::network(format!("request failed: {method} {url}: {error}"))
                })?;
            Ok(response)
        })
        .await?;
        let status = response.status();
        let response_headers = response.headers().clone();
        let body = cancel_or(cancel, async {
            let body = tokio::time::timeout(self.timeout, response.into_body().collect())
                .await
                .map_err(|_| {
                    KernelError::network(format!("response body timed out: {method} {url}"))
                })?
                .map_err(|error| {
                    KernelError::network(format!("failed to read response body: {error}"))
                })?
                .to_bytes();
            Ok(body)
        })
        .await?;
        self.emit_debug(&format!("{method} {url} -> {}", status.as_u16()));
        Ok(ApiResponse {
            status,
            headers: response_headers,
            body,
        })
    }

    /// Send an HTTP request with bounded retries for idempotent operations.
    pub async fn request(
        &self,
        method: Method,
        path_or_url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
        retry: bool,
    ) -> Result<ApiResponse, KernelError> {
        self.request_cancellable(method, path_or_url, headers, body, authorized, retry, None)
            .await
    }

    /// Send an HTTP request with optional cancellation and bounded retries.
    #[allow(clippy::too_many_arguments)]
    pub async fn request_cancellable(
        &self,
        method: Method,
        path_or_url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
        retry: bool,
        cancel: Option<&CancellationToken>,
    ) -> Result<ApiResponse, KernelError> {
        let url = self.url(path_or_url);
        let attempts = if retry {
            (self.retry_policy.max_retries as usize).saturating_add(1)
        } else {
            1
        };
        let mut last_error: Option<KernelError> = None;
        for attempt in 0..attempts {
            match self
                .send_once(&method, &url, headers, body.clone(), authorized, cancel)
                .await
            {
                Ok(response) => {
                    let retryable_status = matches!(
                        response.status.as_u16(),
                        408 | 425 | 429 | 500 | 502 | 503 | 504
                    );
                    if retryable_status && attempt + 1 < attempts {
                        let delay = self.retry_policy.delay(attempt, &response.headers);
                        tokio::time::sleep(delay).await;
                        last_error = Some(KernelError::from_http_with_headers(
                            response.status,
                            &response.body,
                            &response.headers,
                        ));
                        continue;
                    }
                    return Ok(response);
                }
                Err(error) => {
                    if error.kind == crate::error::ErrorKind::Network && attempt + 1 < attempts {
                        tokio::time::sleep(self.retry_policy.delay(attempt, &HeaderMap::new()))
                            .await;
                        last_error = Some(error);
                        continue;
                    }
                    return Err(error);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| KernelError::network("request failed after retries")))
    }

    pub async fn send_json(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, KernelError> {
        let retry = method != Method::POST;
        let body_bytes = match body {
            Some(value) => Some(Bytes::from(serde_json::to_vec(value)?)),
            None => None,
        };
        let headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
        let response = self
            .request(method, path, &headers, body_bytes, true, retry)
            .await?;
        response.into_json()
    }

    pub async fn get_json(&self, path: &str) -> Result<Value, KernelError> {
        self.send_json(Method::GET, path, None).await
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> Result<Value, KernelError> {
        self.send_json(Method::POST, path, Some(body)).await
    }

    pub async fn post_empty(&self, path: &str) -> Result<Value, KernelError> {
        self.send_json(Method::POST, path, None).await
    }

    pub async fn put_json(&self, path: &str, body: &Value) -> Result<Value, KernelError> {
        self.send_json(Method::PUT, path, Some(body)).await
    }

    pub async fn delete_json(&self, path: &str) -> Result<Value, KernelError> {
        self.send_json(Method::DELETE, path, None).await
    }

    pub async fn head_json(&self, path: &str) -> Result<Value, KernelError> {
        let response = self
            .request(Method::HEAD, path, &[], None, true, true)
            .await?;
        response.into_json()
    }

    /// Open a streaming response (no automatic retry) for SSE or other
    /// long-lived endpoints. Errors use the same classified kernel error shape.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_stream(
        &self,
        method: Method,
        path_or_url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
        cancel: Option<&CancellationToken>,
    ) -> Result<StreamResponse, KernelError> {
        let url = self.url(path_or_url);
        let request = self.build_request(&method, &url, headers, body, authorized)?;
        let response = cancel_or(cancel, async {
            let response = tokio::time::timeout(self.timeout, self.client.request(request))
                .await
                .map_err(|_| KernelError::network(format!("request timed out: {method} {url}")))?
                .map_err(|error| {
                    KernelError::network(format!("request failed: {method} {url}: {error}"))
                })?;
            Ok(response)
        })
        .await?;
        let status = response.status();
        let response_headers = response.headers().clone();
        self.emit_debug(&format!("{method} {url} -> {}", status.as_u16()));
        Ok(StreamResponse {
            status,
            headers: response_headers,
            body: response.into_body(),
        })
    }

    /// Send a presigned direct-upload PUT (no API Authorization header).
    pub async fn put_presigned(
        &self,
        presigned: &PresignedUpload,
        body: Bytes,
    ) -> Result<(), KernelError> {
        let method = Method::from_bytes(presigned.method.as_bytes())
            .map_err(|_| KernelError::general("presign response has invalid HTTP method"))?;
        let headers: Vec<(String, String)> = presigned
            .headers
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let response = self
            .request(method, &presigned.url, &headers, Some(body), false, true)
            .await?;
        if !response.status.is_success() {
            return Err(KernelError::from_http_with_headers(
                response.status,
                &response.body,
                &response.headers,
            ));
        }
        Ok(())
    }

    /// Download a file (or historical version) to `output`, optionally resuming
    /// a partial file with Range. Retries interrupted streams by reopening from
    /// the bytes already written on disk. K3a moves this into `cloudfile-transfer`.
    pub async fn download_to_path(
        &self,
        path_or_url: &str,
        output: &Path,
        resume: bool,
        expected_size: Option<u64>,
        progress_label: &str,
    ) -> Result<DownloadOutcome, KernelError> {
        if let Some(parent) = output.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }
        let url = self.url(path_or_url);
        let mut existing = if resume && output.exists() {
            tokio::fs::metadata(output).await?.len()
        } else {
            0
        };
        let resumed_from = existing;
        let attempts = (self.retry_policy.max_retries as usize).saturating_add(1);
        let mut last_error: Option<KernelError> = None;

        for attempt in 0..attempts {
            let mut request_headers = Vec::new();
            if existing > 0 {
                request_headers.push(("Range".to_owned(), format!("bytes={existing}-")));
            }
            let mut builder = Request::builder()
                .method(Method::GET)
                .uri(&url)
                .header(header::AUTHORIZATION, format!("Bearer {}", self.token));
            for (name, value) in &request_headers {
                builder = builder.header(name.as_str(), value.as_str());
            }
            let request = builder.body(Full::new(Bytes::new())).map_err(|error| {
                KernelError::general(format!("failed to build download request: {error}"))
            })?;
            let response =
                match tokio::time::timeout(self.timeout, self.client.request(request)).await {
                    Ok(Ok(response)) => response,
                    Ok(Err(error)) => {
                        let err = KernelError::network(format!("download request failed: {error}"));
                        if attempt + 1 < attempts {
                            tokio::time::sleep(self.retry_policy.delay(attempt, &HeaderMap::new()))
                                .await;
                            last_error = Some(err);
                            continue;
                        }
                        return Err(err);
                    }
                    Err(_) => {
                        let err = KernelError::network("download request timed out");
                        if attempt + 1 < attempts {
                            tokio::time::sleep(self.retry_policy.delay(attempt, &HeaderMap::new()))
                                .await;
                            last_error = Some(err);
                            continue;
                        }
                        return Err(err);
                    }
                };
            let status = response.status();
            let headers = response.headers().clone();
            if status == StatusCode::RANGE_NOT_SATISFIABLE {
                return Err(KernelError::conflict(
                    "range not satisfiable: local file may already be complete",
                ));
            }
            if !status.is_success() {
                let body = tokio::time::timeout(self.timeout, response.into_body().collect())
                    .await
                    .map_err(|_| KernelError::network("error response timed out"))?
                    .map_err(|error| {
                        KernelError::network(format!("failed to read error response: {error}"))
                    })?
                    .to_bytes();
                let err = KernelError::from_http_with_headers(status, &body, &headers);
                let retryable_status =
                    matches!(status.as_u16(), 408 | 425 | 429 | 500 | 502 | 503 | 504);
                if retryable_status && attempt + 1 < attempts {
                    tokio::time::sleep(self.retry_policy.delay(attempt, &headers)).await;
                    last_error = Some(err);
                    continue;
                }
                return Err(err);
            }
            let append = status == StatusCode::PARTIAL_CONTENT && existing > 0;
            let mut file = if append {
                tokio::fs::OpenOptions::new()
                    .append(true)
                    .open(output)
                    .await?
            } else {
                tokio::fs::File::create(output).await?
            };
            let mut written = if append { existing } else { 0 };
            let mut body = response.into_body();
            let mut stream_error: Option<KernelError> = None;
            loop {
                match tokio::time::timeout(self.timeout, body.frame()).await {
                    Ok(Some(Ok(frame))) => {
                        if let Some(data) = frame.data_ref() {
                            file.write_all(data).await?;
                            written += data.len() as u64;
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
                    tokio::time::sleep(self.retry_policy.delay(attempt, &HeaderMap::new())).await;
                    continue;
                }
                return Err(error);
            }
            if let Some(expected) = expected_size
                && written != expected
            {
                return Err(KernelError::validation(format!(
                    "downloaded size mismatch for {progress_label}: expected {expected} bytes, got {written}"
                )));
            }
            self.emit_debug(&format!(
                "GET {url} -> {} ({} bytes written, resumed from {existing})",
                status.as_u16(),
                written
            ));
            return Ok(DownloadOutcome {
                written_bytes: written.saturating_sub(resumed_from),
                total_bytes: written,
                resumed_from,
            });
        }
        Err(last_error.unwrap_or_else(|| KernelError::network("download failed after retries")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_policy_preserves_existing_delay_contract() {
        let policy = RetryPolicy::new(3);
        let headers = HeaderMap::new();
        assert_eq!(policy.delay(0, &headers), Duration::from_millis(300));
        assert_eq!(policy.delay(1, &headers), Duration::from_millis(600));
        assert_eq!(policy.delay(5, &headers), Duration::from_millis(8_000));

        let mut retry_after = HeaderMap::new();
        retry_after.insert(header::RETRY_AFTER, "120".parse().unwrap());
        assert_eq!(policy.delay(0, &retry_after), Duration::from_secs(30));
    }

    #[test]
    fn client_url_join_matches_cli_behavior() {
        let client =
            ApiClient::new_public("http://127.0.0.1:8080/", Duration::from_secs(5), 0, false)
                .expect("native roots available");
        assert_eq!(client.base_url(), "http://127.0.0.1:8080");
        assert_eq!(
            client.url("/api/v1/auth/me"),
            "http://127.0.0.1:8080/api/v1/auth/me"
        );
        assert_eq!(
            client.url("https://storage.example.test/object"),
            "https://storage.example.test/object"
        );
    }

    #[test]
    fn parses_presigned_upload_payload() {
        let presigned = PresignedUpload::from_value(&serde_json::json!({
            "method": "PUT",
            "url": "https://storage.example.test/object",
            "headers": {"x-amz-checksum-crc64nvme": "abc"}
        }))
        .unwrap();
        assert_eq!(presigned.method, "PUT");
        assert_eq!(presigned.headers["x-amz-checksum-crc64nvme"], "abc");
    }

    #[test]
    fn api_error_without_body_keeps_status_only_message() {
        let error =
            KernelError::from_api_error(crate::error::ApiError::from_response(418, b"", None));
        assert_eq!(error.message, "HTTP 418 (http 418)");
        assert_eq!(error.kind, crate::error::ErrorKind::General);
    }
}
