//! HTTP client for the cloudfile REST API.
//!
//! This crate intentionally talks only to the public HTTP API (never to the
//! database or object storage SDK). Requests support timeout, bounded retries
//! with exponential backoff for idempotent operations, streaming downloads and
//! presigned direct-upload PUTs.

use std::{collections::BTreeMap, path::Path, time::Duration};

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use crate::error::{CliError, CliResult};

type HttpsClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

#[derive(Debug, Clone)]
pub struct ApiResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl ApiResponse {
    pub fn into_json(self) -> CliResult<Value> {
        if !self.status.is_success() {
            return Err(CliError::from_http(self.status, &self.body));
        }
        if self.body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&self.body)
            .map_err(|error| CliError::general(format!("invalid JSON response: {error}")))
    }
}

#[derive(Debug, Clone)]
pub struct PresignedUpload {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

impl PresignedUpload {
    pub fn from_value(value: &Value) -> CliResult<Self> {
        let method = value
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| CliError::general("presign response is missing method"))?
            .to_owned();
        let url = value
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| CliError::general("presign response is missing url"))?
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

#[derive(Clone)]
pub struct ApiClient {
    base_url: String,
    token: String,
    client: HttpsClient,
    timeout: Duration,
    retries: u32,
    verbose: bool,
}

impl ApiClient {
    pub fn new(
        base_url: &str,
        token: &str,
        timeout: Duration,
        retries: u32,
        verbose: bool,
    ) -> CliResult<Self> {
        #[allow(deprecated)]
        let connector = HttpsConnectorBuilder::new()
            .with_native_roots()
            .map_err(|error| CliError::network(format!("TLS roots unavailable: {error}")))?
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build(connector);
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            client,
            timeout,
            retries,
            verbose,
        })
    }

    /// Create an unauthenticated client for public device-flow endpoints.
    pub fn new_public(
        base_url: &str,
        timeout: Duration,
        retries: u32,
        verbose: bool,
    ) -> CliResult<Self> {
        Self::new(base_url, "", timeout, retries, verbose)
    }

    /// POST JSON without an Authorization header and without automatic
    /// retries (device polling needs to observe pending/slow_down responses).
    pub async fn post_public_json(&self, path: &str, body: &Value) -> CliResult<ApiResponse> {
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

    fn build_request(
        &self,
        method: &Method,
        url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
    ) -> CliResult<Request<Full<Bytes>>> {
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
            CliError::general(format!("failed to build request for {url}: {error}"))
        })
    }

    async fn send_once(
        &self,
        method: &Method,
        url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
    ) -> CliResult<ApiResponse> {
        let request = self.build_request(method, url, headers, body, authorized)?;
        let response = tokio::time::timeout(self.timeout, self.client.request(request))
            .await
            .map_err(|_| CliError::network(format!("request timed out: {method} {url}")))?
            .map_err(|error| {
                CliError::network(format!("request failed: {method} {url}: {error}"))
            })?;
        let status = response.status();
        let headers = response.headers().clone();
        let body = tokio::time::timeout(self.timeout, response.into_body().collect())
            .await
            .map_err(|_| CliError::network(format!("response body timed out: {method} {url}")))?
            .map_err(|error| CliError::network(format!("failed to read response body: {error}")))?
            .to_bytes();
        if self.verbose {
            eprintln!("debug: {method} {url} -> {}", status.as_u16());
        }
        Ok(ApiResponse {
            status,
            headers,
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
    ) -> CliResult<ApiResponse> {
        let url = self.url(path_or_url);
        let attempts = if retry {
            (self.retries as usize).saturating_add(1)
        } else {
            1
        };
        let mut last_error: Option<CliError> = None;
        for attempt in 0..attempts {
            match self
                .send_once(&method, &url, headers, body.clone(), authorized)
                .await
            {
                Ok(response) => {
                    let retryable_status = matches!(
                        response.status.as_u16(),
                        408 | 425 | 429 | 500 | 502 | 503 | 504
                    );
                    if retryable_status && attempt + 1 < attempts {
                        let delay = retry_delay(attempt, &response.headers);
                        tokio::time::sleep(delay).await;
                        last_error = Some(CliError::from_http(response.status, &response.body));
                        continue;
                    }
                    return Ok(response);
                }
                Err(error) => {
                    if error.exit_code == crate::error::EXIT_NETWORK && attempt + 1 < attempts {
                        tokio::time::sleep(retry_delay(attempt, &HeaderMap::new())).await;
                        last_error = Some(error);
                        continue;
                    }
                    return Err(error);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| CliError::network("request failed after retries")))
    }

    pub async fn send_json(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> CliResult<Value> {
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

    pub async fn get_json(&self, path: &str) -> CliResult<Value> {
        self.send_json(Method::GET, path, None).await
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> CliResult<Value> {
        self.send_json(Method::POST, path, Some(body)).await
    }

    pub async fn post_empty(&self, path: &str) -> CliResult<Value> {
        self.send_json(Method::POST, path, None).await
    }

    pub async fn put_json(&self, path: &str, body: &Value) -> CliResult<Value> {
        self.send_json(Method::PUT, path, Some(body)).await
    }

    pub async fn delete_json(&self, path: &str) -> CliResult<Value> {
        self.send_json(Method::DELETE, path, None).await
    }

    pub async fn head_json(&self, path: &str) -> CliResult<Value> {
        let response = self
            .request(Method::HEAD, path, &[], None, true, true)
            .await?;
        response.into_json()
    }

    /// Send a presigned direct-upload PUT (no API Authorization header).
    pub async fn put_presigned(&self, presigned: &PresignedUpload, body: Bytes) -> CliResult<()> {
        let method = Method::from_bytes(presigned.method.as_bytes())
            .map_err(|_| CliError::general("presign response has invalid HTTP method"))?;
        let headers: Vec<(String, String)> = presigned
            .headers
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let response = self
            .request(method, &presigned.url, &headers, Some(body), false, true)
            .await?;
        if !response.status.is_success() {
            return Err(CliError::from_http(response.status, &response.body));
        }
        Ok(())
    }

    /// Download a file (or historical version) to `output`, optionally resuming
    /// a partial file with Range. Retries interrupted streams by reopening from
    /// the bytes already written on disk.
    pub async fn download_to_path(
        &self,
        path_or_url: &str,
        output: &Path,
        resume: bool,
        expected_size: Option<u64>,
        progress_label: &str,
    ) -> CliResult<DownloadOutcome> {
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
        let attempts = (self.retries as usize).saturating_add(1);
        let mut last_error: Option<CliError> = None;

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
                CliError::general(format!("failed to build download request: {error}"))
            })?;
            let response =
                match tokio::time::timeout(self.timeout, self.client.request(request)).await {
                    Ok(Ok(response)) => response,
                    Ok(Err(error)) => {
                        let err = CliError::network(format!("download request failed: {error}"));
                        if attempt + 1 < attempts {
                            tokio::time::sleep(retry_delay(attempt, &HeaderMap::new())).await;
                            last_error = Some(err);
                            continue;
                        }
                        return Err(err);
                    }
                    Err(_) => {
                        let err = CliError::network("download request timed out");
                        if attempt + 1 < attempts {
                            tokio::time::sleep(retry_delay(attempt, &HeaderMap::new())).await;
                            last_error = Some(err);
                            continue;
                        }
                        return Err(err);
                    }
                };
            let status = response.status();
            let headers = response.headers().clone();
            if status == StatusCode::RANGE_NOT_SATISFIABLE {
                return Err(CliError::conflict(
                    "range not satisfiable: local file may already be complete",
                ));
            }
            if !status.is_success() {
                let body = tokio::time::timeout(self.timeout, response.into_body().collect())
                    .await
                    .map_err(|_| CliError::network("error response timed out"))?
                    .map_err(|error| {
                        CliError::network(format!("failed to read error response: {error}"))
                    })?
                    .to_bytes();
                let err = CliError::from_http(status, &body);
                let retryable_status =
                    matches!(status.as_u16(), 408 | 425 | 429 | 500 | 502 | 503 | 504);
                if retryable_status && attempt + 1 < attempts {
                    tokio::time::sleep(retry_delay(attempt, &headers)).await;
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
            let mut stream_error: Option<CliError> = None;
            loop {
                match tokio::time::timeout(self.timeout, body.frame()).await {
                    Ok(Some(Ok(frame))) => {
                        if let Some(data) = frame.data_ref() {
                            file.write_all(data).await?;
                            written += data.len() as u64;
                        }
                    }
                    Ok(Some(Err(error))) => {
                        stream_error = Some(CliError::network(format!(
                            "download stream failed: {error}"
                        )));
                        break;
                    }
                    Ok(None) => break,
                    Err(_) => {
                        stream_error = Some(CliError::network("download stream timed out"));
                        break;
                    }
                }
            }
            let _ = file.flush().await;
            if let Some(error) = stream_error {
                existing = written;
                if attempt + 1 < attempts {
                    last_error = Some(error);
                    tokio::time::sleep(retry_delay(attempt, &HeaderMap::new())).await;
                    continue;
                }
                return Err(error);
            }
            if let Some(expected) = expected_size
                && written != expected
            {
                return Err(CliError::verify(format!(
                    "downloaded size mismatch for {progress_label}: expected {expected} bytes, got {written}"
                )));
            }
            if self.verbose {
                eprintln!(
                    "debug: GET {url} -> {} ({} bytes written, resumed from {existing})",
                    status.as_u16(),
                    written
                );
            }
            return Ok(DownloadOutcome {
                written_bytes: written.saturating_sub(resumed_from),
                total_bytes: written,
                resumed_from,
            });
        }
        Err(last_error.unwrap_or_else(|| CliError::network("download failed after retries")))
    }
}

fn retry_delay(attempt: usize, headers: &HeaderMap) -> Duration {
    if let Some(retry_after) = headers
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
    {
        return Duration::from_secs(retry_after.min(30));
    }
    let base_ms = 300_u64.saturating_mul(1_u64 << attempt.min(5));
    Duration::from_millis(base_ms.min(8_000))
}

/// Helper to parse response values with typed error context.
pub fn expect_string<'a>(value: &'a Value, field: &str) -> CliResult<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| CliError::general(format!("response is missing string field {field}")))
}

pub fn expect_i64(value: &Value, field: &str) -> CliResult<i64> {
    value
        .get(field)
        .and_then(Value::as_i64)
        .ok_or_else(|| CliError::general(format!("response is missing integer field {field}")))
}

/// A presigned request helper that builds headers from a header map.
pub fn header_pairs(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.to_string(), value.to_owned()))
        })
        .collect()
}

/// Convert a string header value safely (used by callers constructing custom requests).
pub fn header_value(value: &str) -> CliResult<HeaderValue> {
    HeaderValue::from_str(value)
        .map_err(|_| CliError::usage(format!("invalid header value: {value}")))
}
