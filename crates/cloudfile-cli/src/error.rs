//! Uniform CLI errors and script-friendly exit codes.

use std::fmt;

pub const EXIT_OK: i32 = 0;
pub const EXIT_GENERAL: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_AUTH: i32 = 3;
pub const EXIT_NOT_FOUND: i32 = 4;
pub const EXIT_CONFLICT: i32 = 5;
pub const EXIT_NETWORK: i32 = 6;
pub const EXIT_LOCAL_IO: i32 = 7;
pub const EXIT_SERVER: i32 = 8;
pub const EXIT_VERIFY: i32 = 9;

#[derive(Debug, Clone)]
pub struct CliError {
    pub message: String,
    pub exit_code: i32,
}

impl CliError {
    pub fn new(exit_code: i32, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            exit_code,
        }
    }

    pub fn general(message: impl Into<String>) -> Self {
        Self::new(EXIT_GENERAL, message)
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(EXIT_USAGE, message)
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(EXIT_AUTH, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(EXIT_NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(EXIT_CONFLICT, message)
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(EXIT_NETWORK, message)
    }

    pub fn local_io(message: impl Into<String>) -> Self {
        Self::new(EXIT_LOCAL_IO, message)
    }

    pub fn server(message: impl Into<String>) -> Self {
        Self::new(EXIT_SERVER, message)
    }

    pub fn verify(message: impl Into<String>) -> Self {
        Self::new(EXIT_VERIFY, message)
    }

    /// Build an error from a non-success HTTP response, parsing `{error:{code,message}}`.
    pub fn from_http(status: http::StatusCode, body: &[u8]) -> Self {
        let mut code: Option<String> = None;
        let mut message: Option<String> = None;
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(body)
            && let Some(error) = value.get("error")
        {
            code = error
                .get("code")
                .and_then(serde_json::Value::as_str)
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
                format!("HTTP {}", status.as_u16())
            } else {
                format!(
                    "HTTP {}: {}",
                    status.as_u16(),
                    text.chars().take(300).collect::<String>()
                )
            }
        });
        let exit_code = match status.as_u16() {
            401 | 403 => EXIT_AUTH,
            404 => EXIT_NOT_FOUND,
            409 | 410 | 412 | 413 | 416 => EXIT_CONFLICT,
            408 | 429 => EXIT_SERVER,
            500..=599 => EXIT_SERVER,
            _ => EXIT_GENERAL,
        };
        let mut full = format!("{message} (http {})", status.as_u16());
        if let Some(code) = code
            && !code.is_empty()
        {
            full = format!("{message} (http {}, code {code})", status.as_u16());
        }
        Self::new(exit_code, full)
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

impl From<std::io::Error> for CliError {
    fn from(error: std::io::Error) -> Self {
        Self::local_io(format!("local I/O error: {error}"))
    }
}

impl From<serde_json::Error> for CliError {
    fn from(error: serde_json::Error) -> Self {
        Self::general(format!("JSON error: {error}"))
    }
}

pub type CliResult<T> = Result<T, CliError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_http_statuses_and_parses_error_body() {
        let error = CliError::from_http(
            http::StatusCode::CONFLICT,
            br#"{"error":{"code":"quota_exceeded","message":"space quota exceeded"}}"#,
        );
        assert_eq!(error.exit_code, EXIT_CONFLICT);
        assert!(error.message.contains("space quota exceeded"));
        assert!(error.message.contains("http 409"));
        assert!(error.message.contains("quota_exceeded"));

        assert_eq!(
            CliError::from_http(http::StatusCode::UNAUTHORIZED, b"").exit_code,
            EXIT_AUTH
        );
        assert_eq!(
            CliError::from_http(http::StatusCode::NOT_FOUND, b"").exit_code,
            EXIT_NOT_FOUND
        );
        assert_eq!(
            CliError::from_http(http::StatusCode::BAD_GATEWAY, b"").exit_code,
            EXIT_SERVER
        );
        assert_eq!(
            CliError::from_http(http::StatusCode::GONE, b"").exit_code,
            EXIT_CONFLICT
        );
    }
}
