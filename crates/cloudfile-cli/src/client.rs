//! CLI compatibility wrapper over the shared kernel HTTP transport.
//!
//! Network, retry, timeout, TLS, error parsing and presigned/download helpers
//! now live in `cloudfile-sdk`; this wrapper keeps the CLI's `CliResult`
//! surface stable while legacy CLI modules are migrated in K3b/K5.

use std::{path::Path, time::Duration};

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method};
use serde_json::Value;

use crate::error::{CliError, CliResult};

pub use cloudfile_client::sdk::transport::{ApiResponse, DownloadOutcome, PresignedUpload};

#[derive(Clone, Debug)]
pub struct ApiClient {
    inner: cloudfile_client::sdk::transport::ApiClient,
}

impl ApiClient {
    pub fn new(
        base_url: &str,
        token: &str,
        timeout: Duration,
        retries: u32,
        verbose: bool,
    ) -> CliResult<Self> {
        Ok(Self {
            inner: cloudfile_client::sdk::transport::ApiClient::new(
                base_url, token, timeout, retries, verbose,
            )?,
        })
    }

    pub fn new_public(
        base_url: &str,
        timeout: Duration,
        retries: u32,
        verbose: bool,
    ) -> CliResult<Self> {
        Ok(Self {
            inner: cloudfile_client::sdk::transport::ApiClient::new_public(
                base_url, timeout, retries, verbose,
            )?,
        })
    }

    pub async fn post_public_json(&self, path: &str, body: &Value) -> CliResult<ApiResponse> {
        self.inner
            .post_public_json(path, body)
            .await
            .map_err(CliError::from)
    }

    pub fn base_url(&self) -> &str {
        self.inner.base_url()
    }

    pub fn sdk(&self) -> &cloudfile_client::sdk::transport::ApiClient {
        &self.inner
    }

    pub fn domains(&self) -> cloudfile_client::services::DomainClient<'_> {
        cloudfile_client::services::DomainClient::new(&self.inner)
    }

    pub fn url(&self, path_or_url: &str) -> String {
        self.inner.url(path_or_url)
    }

    pub async fn request(
        &self,
        method: Method,
        path_or_url: &str,
        headers: &[(String, String)],
        body: Option<Bytes>,
        authorized: bool,
        retry: bool,
    ) -> CliResult<ApiResponse> {
        self.inner
            .request(method, path_or_url, headers, body, authorized, retry)
            .await
            .map_err(CliError::from)
    }

    pub async fn send_json(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> CliResult<Value> {
        self.inner
            .send_json(method, path, body)
            .await
            .map_err(CliError::from)
    }

    pub async fn get_json(&self, path: &str) -> CliResult<Value> {
        self.inner.get_json(path).await.map_err(CliError::from)
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> CliResult<Value> {
        self.inner
            .post_json(path, body)
            .await
            .map_err(CliError::from)
    }

    pub async fn post_empty(&self, path: &str) -> CliResult<Value> {
        self.inner.post_empty(path).await.map_err(CliError::from)
    }

    pub async fn put_json(&self, path: &str, body: &Value) -> CliResult<Value> {
        self.inner
            .put_json(path, body)
            .await
            .map_err(CliError::from)
    }

    pub async fn delete_json(&self, path: &str) -> CliResult<Value> {
        self.inner.delete_json(path).await.map_err(CliError::from)
    }

    pub async fn head_json(&self, path: &str) -> CliResult<Value> {
        self.inner.head_json(path).await.map_err(CliError::from)
    }

    pub async fn put_presigned(&self, presigned: &PresignedUpload, body: Bytes) -> CliResult<()> {
        self.inner
            .put_presigned(presigned, body)
            .await
            .map_err(CliError::from)
    }

    pub async fn download_to_path(
        &self,
        path_or_url: &str,
        output: &Path,
        resume: bool,
        expected_size: Option<u64>,
        progress_label: &str,
    ) -> CliResult<DownloadOutcome> {
        let request = cloudfile_client::transfer::DownloadRequest {
            path_or_url,
            output,
            resume,
            expected_size,
            label: progress_label,
        };
        cloudfile_client::transfer::download_file(
            &self.inner,
            &request,
            &cloudfile_client::transfer::NoopProgress,
            None,
        )
        .await
        .map_err(CliError::from)
    }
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
