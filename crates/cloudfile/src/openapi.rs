use axum::Json;
use utoipa::OpenApi;

use crate::http::{
    auth::{
        ApiTokenCreateRequest, ApiTokenCreatedResponse, ApiTokenDto, AuthConfigResponse,
        AuthMeResponse, EmergencyModeActivateRequest, EmergencyModeDto,
        EmergencyModeStatusResponse, LocalLoginRequest, OidcProviderDto, UserDto,
    },
    error::{ErrorDetail, ErrorResponse},
    system::{HealthResponse, ReadinessResponse, SystemInfoResponse},
};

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
        crate::http::auth::auth_config,
        crate::http::auth::local_admin_login,
        crate::http::auth::logout,
        crate::http::auth::auth_me,
        crate::http::auth::oidc_login,
        crate::http::auth::oidc_callback,
        crate::http::auth::create_api_token,
        crate::http::auth::list_api_tokens,
        crate::http::auth::revoke_api_token,
        crate::http::auth::get_emergency_mode,
        crate::http::auth::activate_emergency,
        crate::http::auth::deactivate_emergency,
    ),
    components(schemas(
        HealthResponse,
        ReadinessResponse,
        SystemInfoResponse,
        ErrorDetail,
        ErrorResponse,
        OidcProviderDto,
        AuthConfigResponse,
        UserDto,
        AuthMeResponse,
        LocalLoginRequest,
        ApiTokenDto,
        ApiTokenCreateRequest,
        ApiTokenCreatedResponse,
        EmergencyModeDto,
        EmergencyModeStatusResponse,
        EmergencyModeActivateRequest,
    ))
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
