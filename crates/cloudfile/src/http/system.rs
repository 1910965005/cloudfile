use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use utoipa::ToSchema;

use crate::state::AppState;

/// Liveness response for the API process.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    /// `ok` when the process is able to serve requests.
    pub status: String,
    /// Service name.
    pub service: String,
    /// Build version of the running binary.
    pub version: String,
}

/// Readiness response including the PostgreSQL and object storage checks.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessResponse {
    /// `ready` or `not_ready`.
    pub status: String,
    /// `ok`, `unavailable` or `not_configured`.
    pub database: String,
    /// `ok`, `unavailable` or `not_configured`.
    pub storage: String,
}

/// Basic service metadata used by clients and diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfoResponse {
    /// Service name.
    pub name: String,
    /// Build version of the running binary.
    pub version: String,
    /// Public API major version.
    pub api_version: String,
    /// UUIDv7 identifier of this process instance.
    pub instance_id: String,
}

/// Health check endpoint.
#[utoipa::path(
    get,
    path = "/healthz",
    tag = "system",
    operation_id = "healthz",
    responses(
        (status = 200, description = "Service is healthy", body = HealthResponse)
    )
)]
pub async fn healthz() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_owned(),
        service: "cloudfile".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    })
}

/// Readiness check, including PostgreSQL and object storage probes.
#[utoipa::path(
    get,
    path = "/readyz",
    tag = "system",
    operation_id = "readyz",
    responses(
        (status = 200, description = "Service, PostgreSQL and object storage are ready", body = ReadinessResponse),
        (status = 503, description = "PostgreSQL or object storage is unavailable or not configured", body = ReadinessResponse)
    )
)]
pub async fn readiness(State(state): State<AppState>) -> impl IntoResponse {
    let database = match state.db() {
        None => "not_configured",
        Some(db) => match sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(db).await {
            Ok(_) => "ok",
            Err(error) => {
                tracing::warn!(error = %error, "database readiness check failed");
                "unavailable"
            }
        },
    };

    let storage = match state.storage() {
        None => "not_configured",
        Some(storage) => match storage.check_bucket().await {
            Ok(()) => "ok",
            Err(error) => {
                tracing::warn!(error = %error, "object storage readiness check failed");
                "unavailable"
            }
        },
    };

    let ready = database == "ok" && storage == "ok";
    let status = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };

    (
        status,
        Json(ReadinessResponse {
            status: if ready { "ready" } else { "not_ready" }.to_owned(),
            database: database.to_owned(),
            storage: storage.to_owned(),
        }),
    )
}

/// Return service metadata and the current process instance ID.
#[utoipa::path(
    get,
    path = "/api/v1/system/info",
    tag = "system",
    operation_id = "systemInfo",
    responses(
        (status = 200, description = "Service metadata", body = SystemInfoResponse)
    )
)]
pub async fn system_info(State(state): State<AppState>) -> Json<SystemInfoResponse> {
    Json(SystemInfoResponse {
        name: "cloudfile".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        api_version: "v1".to_owned(),
        instance_id: state.instance_id().to_string(),
    })
}

/// WebDAV endpoint paths advertised to the Web configuration guide.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebdavEndpoints {
    /// WebDAV endpoint for the authenticated user's personal space.
    pub me: String,
    /// WebDAV endpoint template for an explicit space ID.
    pub spaces: String,
}

/// Real WebDAV gateway availability and configuration hints.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebdavCapabilities {
    /// True only when the deployment enables the gateway and its internal
    /// readiness probe succeeds (or no probe URL is configured for the
    /// explicit opt-in deployment).
    pub enabled: bool,
    /// Public mount path behind the reverse proxy.
    pub mount_path: String,
    /// Endpoint templates relative to the current site origin.
    pub endpoints: WebdavEndpoints,
    /// Maximum single WebDAV request body accepted by the gateway.
    pub max_upload_bytes: i64,
    /// API token scopes required for WebDAV access.
    pub token_scopes: Vec<String>,
}

/// Configured shared rate-limit backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum RateLimitBackend {
    Memory,
    Redis,
}

/// Feature capabilities for the current deployment.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitiesResponse {
    /// WebDAV gateway capabilities.
    pub webdav: WebdavCapabilities,
    /// Configured shared rate-limit backend (not a live health probe).
    pub rate_limit_backend: RateLimitBackend,
    /// Whether multi-instance mode was explicitly configured at startup.
    pub multi_instance: bool,
    /// Whether a valid Redis URL selected the shared limiter backend.
    pub redis_configured: bool,
    /// Whether TOTP 2FA is globally enabled.
    pub totp_enabled: bool,
    /// Whether the TOTP encryption key is configured and valid.
    pub totp_configured: bool,
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name)
        .ok()
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

fn webdav_max_upload_bytes() -> i64 {
    std::env::var("CLOUDFILE_DAV_MAX_UPLOAD_BYTES")
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(5 * 1024 * 1024 * 1024)
        .clamp(1, 5 * 1024 * 1024 * 1024)
}

async fn probe_dav_ready(base_url: &str) -> bool {
    let Ok(url) = url::Url::parse(base_url) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let port = url.port_or_known_default().unwrap_or(80);
    let address = format!("{host}:{port}");
    let connect = tokio::time::timeout(
        Duration::from_millis(600),
        tokio::net::TcpStream::connect(address),
    );
    let Ok(Ok(mut stream)) = connect.await else {
        return false;
    };
    if url.scheme() != "http" {
        return true;
    }
    let request =
        format!("GET /readyz HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    if tokio::time::timeout(
        Duration::from_millis(600),
        stream.write_all(request.as_bytes()),
    )
    .await
    .is_err()
    {
        return false;
    }
    let mut buffer = [0_u8; 128];
    match tokio::time::timeout(Duration::from_millis(600), stream.read(&mut buffer)).await {
        Ok(Ok(read)) if read > 0 => {
            let status_line = String::from_utf8_lossy(&buffer[..read]);
            status_line.starts_with("HTTP/1.1 200") || status_line.starts_with("HTTP/1.0 200")
        }
        _ => false,
    }
}

/// Return true capabilities for optional deployment features. The WebDAV
/// flag never fakes success: it requires explicit opt-in and, when an internal
/// probe URL is configured, a successful `/readyz` response from cloudfile-dav.
#[utoipa::path(
    get,
    path = "/api/v1/system/capabilities",
    tag = "system",
    operation_id = "systemCapabilities",
    responses(
        (status = 200, description = "Deployment feature capabilities", body = CapabilitiesResponse)
    )
)]
pub async fn capabilities(State(state): State<AppState>) -> Json<CapabilitiesResponse> {
    let opted_in = env_bool("CLOUDFILE_DAV_ENABLED", false);
    let probe_url = std::env::var("CLOUDFILE_DAV_INTERNAL_URL")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let enabled = if !opted_in {
        false
    } else if let Some(probe_url) = probe_url.as_deref() {
        probe_dav_ready(probe_url).await
    } else {
        true
    };
    let rate_limit_backend = if state.rate_limiter().backend_name() == "redis" {
        RateLimitBackend::Redis
    } else {
        RateLimitBackend::Memory
    };
    Json(CapabilitiesResponse {
        webdav: WebdavCapabilities {
            enabled,
            mount_path: "/dav".to_owned(),
            endpoints: WebdavEndpoints {
                me: "/dav/me".to_owned(),
                spaces: "/dav/spaces/{spaceId}".to_owned(),
            },
            max_upload_bytes: webdav_max_upload_bytes(),
            token_scopes: vec!["spaces:read".to_owned(), "spaces:write".to_owned()],
        },
        rate_limit_backend,
        multi_instance: state.rate_limiter().multi_instance(),
        redis_configured: state.rate_limiter().redis_configured(),
        totp_enabled: crate::totp::feature_enabled(),
        totp_configured: crate::totp::configured(),
    })
}
