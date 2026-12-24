use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde::{Deserialize, Serialize};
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
