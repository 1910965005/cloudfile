//! Classified client errors shared by all kernel consumers.
//!
//! `ApiError` captures the raw `{error:{code,message}}` response shape and
//! `KernelError` is the classified error used by the SDK/transfer/store/sync
//! layers. The CLI shell maps `KernelError::kind` to its historical exit-code
//! contract (including `General` for unclassified HTTP 4xx responses).

use std::fmt;

use http::StatusCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    General,
    Usage,
    Authentication,
    NotFound,
    Conflict,
    Network,
    LocalIo,
    Server,
    Validation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub code: Option<String>,
    pub message: String,
    pub retry_after_seconds: Option<u64>,
}

impl ApiError {
    pub fn from_response(status: u16, body: &[u8], retry_after_seconds: Option<u64>) -> Self {
        let mut code: Option<String> = None;
        let mut message: Option<String> = None;
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(body)
            && let Some(error) = value.get("error")
        {
            code = error
                .get("code")
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            message = error
                .get("message")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
        }
        let message = message.unwrap_or_else(|| {
            let text = String::from_utf8_lossy(body);
            let text = text.trim();
            if text.is_empty() {
                format!("HTTP {status}")
            } else {
                format!(
                    "HTTP {status}: {}",
                    text.chars().take(300).collect::<String>()
                )
            }
        });
        Self {
            status,
            code,
            message,
            retry_after_seconds,
        }
    }

    pub fn kind(&self) -> ErrorKind {
        match self.status {
            401 | 403 => ErrorKind::Authentication,
            404 => ErrorKind::NotFound,
            409 | 410 | 412 | 413 | 416 => ErrorKind::Conflict,
            408 | 429 | 500..=599 => ErrorKind::Server,
            _ => ErrorKind::General,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelError {
    pub kind: ErrorKind,
    pub message: String,
    pub code: Option<String>,
    pub status: Option<u16>,
    pub hint: Option<String>,
    pub retry_after_seconds: Option<u64>,
}

impl KernelError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            code: None,
            status: None,
            hint: None,
            retry_after_seconds: None,
        }
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn general(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::General, message)
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Usage, message)
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Authentication, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Conflict, message)
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network, message)
    }

    pub fn local_io(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::LocalIo, message)
    }

    pub fn server(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Server, message)
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Validation, message)
    }

    pub fn from_api_error(error: ApiError) -> Self {
        let kind = error.kind();
        let full = if let Some(code) = error.code.as_deref() {
            format!("{} (http {}, code {code})", error.message, error.status)
        } else {
            format!("{} (http {})", error.message, error.status)
        };
        Self {
            kind,
            message: full,
            code: error.code,
            status: Some(error.status),
            hint: None,
            retry_after_seconds: error.retry_after_seconds,
        }
    }

    pub fn from_http(status: StatusCode, body: &[u8]) -> Self {
        Self::from_api_error(ApiError::from_response(status.as_u16(), body, None))
    }

    pub fn from_http_with_headers(
        status: StatusCode,
        body: &[u8],
        headers: &http::HeaderMap,
    ) -> Self {
        let retry_after_seconds = headers
            .get(http::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        Self::from_api_error(ApiError::from_response(
            status.as_u16(),
            body,
            retry_after_seconds,
        ))
    }
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for KernelError {}

impl From<std::io::Error> for KernelError {
    fn from(error: std::io::Error) -> Self {
        Self::local_io(format!("local I/O error: {error}"))
    }
}

impl From<serde_json::Error> for KernelError {
    fn from(error: serde_json::Error) -> Self {
        Self::general(format!("JSON error: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_error_into_stable_classification() {
        let error = KernelError::from_http(
            StatusCode::CONFLICT,
            br#"{"error":{"code":"quota_exceeded","message":"space quota exceeded"}}"#,
        );
        assert_eq!(error.kind, ErrorKind::Conflict);
        assert_eq!(error.status, Some(409));
        assert_eq!(error.code.as_deref(), Some("quota_exceeded"));
        assert!(error.message.contains("space quota exceeded"));
        assert!(error.message.contains("http 409"));
        assert!(error.message.contains("quota_exceeded"));

        assert_eq!(
            KernelError::from_http(StatusCode::UNAUTHORIZED, b"").kind,
            ErrorKind::Authentication
        );
        assert_eq!(
            KernelError::from_http(StatusCode::NOT_FOUND, b"").kind,
            ErrorKind::NotFound
        );
        assert_eq!(
            KernelError::from_http(StatusCode::BAD_GATEWAY, b"").kind,
            ErrorKind::Server
        );
        assert_eq!(
            KernelError::from_http(StatusCode::GONE, b"").kind,
            ErrorKind::Conflict
        );
        assert_eq!(
            KernelError::from_http(StatusCode::BAD_REQUEST, b"").kind,
            ErrorKind::General
        );
    }

    #[test]
    fn captures_retry_after_from_headers() {
        let mut headers = http::HeaderMap::new();
        headers.insert(http::header::RETRY_AFTER, "12".parse().unwrap());
        let error =
            KernelError::from_http_with_headers(StatusCode::TOO_MANY_REQUESTS, b"", &headers);
        assert_eq!(error.kind, ErrorKind::Server);
        assert_eq!(error.retry_after_seconds, Some(12));
    }
}
