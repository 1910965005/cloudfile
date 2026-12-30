//! Credential storage, token resolution and future token-source contracts.
//!
//! The CLI keeps its own 0600 profile-file implementation of `CredentialStore`
//! and environment parsing; this module owns the reusable priority rule:
//! `--token-stdin` > explicit `--token` > environment token > profile token.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::{error::KernelError, transport::ApiClient};

pub const DEFAULT_DEVICE_SCOPES: [&str; 2] = ["spaces:read", "spaces:write"];

pub trait CredentialStore {
    fn get_token(&self, profile: &str) -> Result<Option<String>, KernelError>;
    fn set_token(&mut self, profile: &str, token: &str) -> Result<(), KernelError>;
    fn clear_token(&mut self, profile: &str) -> Result<(), KernelError>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TokenCandidates<'a> {
    pub stdin: Option<&'a str>,
    pub explicit: Option<&'a str>,
    pub env: Option<&'a str>,
    pub profile: Option<&'a str>,
}

pub trait AuthResolver {
    fn resolve_token(&self, candidates: &TokenCandidates<'_>) -> Result<String, KernelError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultAuthResolver;

impl AuthResolver for DefaultAuthResolver {
    fn resolve_token(&self, candidates: &TokenCandidates<'_>) -> Result<String, KernelError> {
        if let Some(value) = candidates.stdin {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err(KernelError::usage(
                    "--token-stdin was set but no token was provided on stdin",
                ));
            }
            return Ok(trimmed.to_owned());
        }
        for candidate in [candidates.explicit, candidates.env, candidates.profile] {
            if let Some(value) = candidate.map(str::trim).filter(|value| !value.is_empty()) {
                return Ok(value.to_owned());
            }
        }
        Err(KernelError::usage(
            "API token is required: pass --token, set CLOUDFILE_API_TOKEN, use --token-stdin, or configure a profile with `cloudfile-cli config set`",
        ))
    }
}

/// Placeholder for future token refresh support; no fake refresh is implemented.
pub trait TokenSource {
    fn token(&self) -> Result<Option<String>, KernelError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceAuthorization {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: u64,
    pub interval: Duration,
}

impl DeviceAuthorization {
    pub fn from_value(value: &Value) -> Result<Self, KernelError> {
        let device_code = value
            .get("deviceCode")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                KernelError::server("device authorization response is missing deviceCode")
            })?
            .to_owned();
        let user_code = value
            .get("userCode")
            .and_then(Value::as_str)
            .unwrap_or("-")
            .to_owned();
        let verification_uri = value
            .get("verificationUri")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                KernelError::server("device authorization response is missing verificationUri")
            })?
            .to_owned();
        let verification_uri_complete = value
            .get("verificationUriComplete")
            .and_then(Value::as_str)
            .unwrap_or(&verification_uri)
            .to_owned();
        let expires_in = value
            .get("expiresIn")
            .and_then(Value::as_i64)
            .unwrap_or(600)
            .clamp(30, 3600) as u64;
        let interval_seconds = value
            .get("interval")
            .and_then(Value::as_i64)
            .unwrap_or(5)
            .clamp(1, 60) as u64;
        Ok(Self {
            device_code,
            user_code,
            verification_uri,
            verification_uri_complete,
            expires_in,
            interval: Duration::from_secs(interval_seconds),
        })
    }
}

pub async fn start_device_authorization(
    client: &ApiClient,
    client_name: &str,
    scopes: &[&str],
) -> Result<DeviceAuthorization, KernelError> {
    let response = client
        .post_public_json(
            "/api/v1/auth/device/authorize",
            &json!({
                "clientName": client_name,
                "scopes": scopes,
            }),
        )
        .await?;
    if !response.status.is_success() {
        return Err(KernelError::from_http_with_headers(
            response.status,
            &response.body,
            &response.headers,
        ));
    }
    let value: Value = serde_json::from_slice(&response.body)?;
    DeviceAuthorization::from_value(&value)
}

pub async fn poll_device_authorization(
    client: &ApiClient,
    authorization: &DeviceAuthorization,
    cancel: Option<&CancellationToken>,
) -> Result<String, KernelError> {
    let mut interval = authorization.interval.max(Duration::from_secs(1));
    let deadline = Instant::now() + Duration::from_secs(authorization.expires_in.max(1));
    loop {
        if Instant::now() >= deadline {
            return Err(KernelError::auth("device authorization expired")
                .with_hint("run `cloudfile-cli login` again to request a new code"));
        }
        if let Some(token) = cancel {
            tokio::select! {
                _ = token.cancelled() => {
                    return Err(KernelError::general("device login cancelled"));
                }
                _ = tokio::time::sleep(interval) => {}
            }
        } else {
            tokio::time::sleep(interval).await;
        }
        let response = client
            .post_public_json(
                "/api/v1/auth/device/token",
                &json!({ "deviceCode": authorization.device_code }),
            )
            .await?;
        if response.status.is_success() {
            let issued: Value = serde_json::from_slice(&response.body)?;
            let token = issued
                .get("token")
                .and_then(Value::as_str)
                .ok_or_else(|| KernelError::server("device token response is missing token"))?;
            return Ok(token.to_owned());
        }
        let code = serde_json::from_slice::<Value>(&response.body)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .and_then(|error| error.get("code"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        match code.as_deref() {
            Some("authorization_pending") => continue,
            Some("slow_down") => {
                interval += Duration::from_secs(5);
                if interval > Duration::from_secs(60) {
                    interval = Duration::from_secs(60);
                }
                continue;
            }
            Some("access_denied") => {
                return Err(KernelError::auth("device authorization was denied")
                    .with_hint("approve the request in the browser and run login again"));
            }
            Some("expired_token") => {
                return Err(KernelError::auth("device authorization expired")
                    .with_hint("run `cloudfile-cli login` again to request a new code"));
            }
            Some("invalid_grant") => {
                return Err(KernelError::auth("device code is invalid or already used")
                    .with_hint("run `cloudfile-cli login` again"));
            }
            _ => {
                return Err(KernelError::from_http_with_headers(
                    response.status,
                    &response.body,
                    &response.headers,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_device_authorization_with_defaults_and_clamps() {
        let parsed = DeviceAuthorization::from_value(&json!({
            "deviceCode": "dc_1",
            "verificationUri": "https://drive.example.test/device",
            "expiresIn": 5,
            "interval": 999
        }))
        .unwrap();
        assert_eq!(parsed.device_code, "dc_1");
        assert_eq!(parsed.user_code, "-");
        assert_eq!(
            parsed.verification_uri_complete,
            "https://drive.example.test/device"
        );
        assert_eq!(parsed.expires_in, 30);
        assert_eq!(parsed.interval, Duration::from_secs(60));

        assert_eq!(
            DeviceAuthorization::from_value(&json!({}))
                .unwrap_err()
                .kind,
            crate::error::ErrorKind::Server
        );
    }

    #[test]
    fn resolver_priority_matches_cli_contract() {
        let resolver = DefaultAuthResolver;
        let candidates = TokenCandidates {
            stdin: Some(" stdin-token "),
            explicit: Some("explicit-token"),
            env: Some("env-token"),
            profile: Some("profile-token"),
        };
        assert_eq!(resolver.resolve_token(&candidates).unwrap(), "stdin-token");

        let candidates = TokenCandidates {
            stdin: None,
            ..candidates
        };
        assert_eq!(
            resolver.resolve_token(&candidates).unwrap(),
            "explicit-token"
        );

        let candidates = TokenCandidates {
            explicit: None,
            ..candidates
        };
        assert_eq!(resolver.resolve_token(&candidates).unwrap(), "env-token");

        let candidates = TokenCandidates {
            env: None,
            ..candidates
        };
        assert_eq!(
            resolver.resolve_token(&candidates).unwrap(),
            "profile-token"
        );

        let empty = TokenCandidates::default();
        assert_eq!(
            resolver.resolve_token(&empty).unwrap_err().kind,
            crate::error::ErrorKind::Usage
        );
    }
}
