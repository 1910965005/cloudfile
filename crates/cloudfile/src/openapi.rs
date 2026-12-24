use axum::Json;
use utoipa::OpenApi;

use crate::http::system::{HealthResponse, ReadinessResponse, SystemInfoResponse};

/// OpenAPI document generated from Rust DTOs and route annotations.
///
/// The generated document is committed to `openapi/openapi.json` and is the
/// contract consumed by TypeScript and external clients.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "cloudfile API",
        description = "API-first cloud drive built on PostgreSQL and S3-compatible object storage.",
        version = env!("CARGO_PKG_VERSION")
    ),
    paths(
        crate::http::system::healthz,
        crate::http::system::readiness,
        crate::http::system::system_info,
    ),
    components(schemas(HealthResponse, ReadinessResponse, SystemInfoResponse))
)]
pub struct ApiDoc;

/// Build the OpenAPI document in memory.
pub fn openapi_spec() -> utoipa::openapi::OpenApi {
    <ApiDoc as OpenApi>::openapi()
}

/// Serve the generated OpenAPI document.
pub async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(openapi_spec())
}
