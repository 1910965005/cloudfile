//! Public CLI login endpoints (RFC 8628 device authorization) and the
//! browser-authenticated approval endpoints used by the web `/device` page.

use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    device_auth::{self, DeviceAuthError},
    http::{
        error::ApiError,
        session::{authenticate, database, require_browser_session},
    },
    state::AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAuthorizeRequest {
    /// Human-readable device/client name shown on the approval page.
    #[serde(default)]
    pub client_name: Option<String>,
    /// Requested API token scopes; defaults to spaces:read + spaces:write.
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAuthorizeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: i64,
    pub interval: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceLookupQuery {
    pub user_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLookupResponse {
    pub user_code: String,
    pub client_name: String,
    pub scopes: Vec<String>,
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDecisionRequest {
    pub user_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDecisionResponse {
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTokenRequest {
    pub device_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTokenResponse {
    pub token: String,
    pub token_type: String,
    pub expires_at: DateTime<Utc>,
    pub scopes: Vec<String>,
    pub token_prefix: String,
    pub name: String,
}

fn web_base_url() -> Result<String, ApiError> {
    let raw = std::env::var("CLOUDFILE_WEB_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:5173".to_owned());
    let base = raw.trim().trim_end_matches('/').to_owned();
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        return Err(ApiError::internal(
            "CLOUDFILE_WEB_BASE_URL must be an http(s) URL",
        ));
    }
    Ok(base)
}

/// Start a CLI device authorization flow.
#[utoipa::path(
    post,
    path = "/api/v1/auth/device/authorize",
    tag = "auth",
    operation_id = "deviceAuthorize",
    request_body = DeviceAuthorizeRequest,
    responses(
        (status = 200, description = "Device authorization request created", body = DeviceAuthorizeResponse),
        (status = 400, description = "Invalid client name or scopes", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn device_authorize(
    State(state): State<AppState>,
    Json(request): Json<DeviceAuthorizeRequest>,
) -> Result<Json<DeviceAuthorizeResponse>, ApiError> {
    let db = database(&state)?;
    let client_name = request.client_name.as_deref().unwrap_or_default();
    let scopes = request.scopes.as_deref().unwrap_or(&[]);
    let issued = device_auth::authorize(db, client_name, scopes).await?;
    let base = web_base_url()?;
    let verification_uri = format!("{base}/device");
    let verification_uri_complete = format!("{base}/device?user_code={}", issued.user_code);
    Ok(Json(DeviceAuthorizeResponse {
        device_code: issued.device_code,
        user_code: issued.user_code,
        verification_uri,
        verification_uri_complete,
        expires_in: issued.expires_in,
        interval: issued.interval,
    }))
}

/// Look up a pending device request for the browser approval page.
#[utoipa::path(
    get,
    path = "/api/v1/auth/device",
    tag = "auth",
    operation_id = "deviceLookup",
    params(("user_code" = String, Query, description = "User code shown by the CLI")),
    responses(
        (status = 200, description = "Device authorization request", body = DeviceLookupResponse),
        (status = 401, description = "Browser session required", body = crate::http::error::ErrorResponse),
        (status = 404, description = "Unknown device code", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn device_lookup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<DeviceLookupQuery>,
) -> Result<Json<DeviceLookupResponse>, ApiError> {
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let db = database(&state)?;
    let lookup = device_auth::lookup(db, &query.user_code).await?;
    Ok(Json(DeviceLookupResponse {
        user_code: lookup.user_code,
        client_name: lookup.client_name,
        scopes: lookup.scopes,
        status: lookup.status,
        expires_at: lookup.expires_at,
        decided_at: lookup.decided_at,
    }))
}

async fn decide_device(
    state: &AppState,
    headers: &HeaderMap,
    user_code: &str,
    approve: bool,
) -> Result<Json<DeviceDecisionResponse>, ApiError> {
    let context = authenticate(state, headers).await?;
    require_browser_session(&context)?;
    let db = database(state)?;
    let decision = device_auth::decide(
        db,
        context.user.id,
        context.user.tenant_id,
        user_code,
        approve,
    )
    .await?;
    Ok(Json(DeviceDecisionResponse {
        status: decision.status,
    }))
}

/// Approve a pending CLI device login request.
#[utoipa::path(
    post,
    path = "/api/v1/auth/device/approve",
    tag = "auth",
    operation_id = "deviceApprove",
    request_body = DeviceDecisionRequest,
    responses(
        (status = 200, description = "Device login approved", body = DeviceDecisionResponse),
        (status = 400, description = "Device request expired", body = crate::http::error::ErrorResponse),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse),
        (status = 404, description = "Unknown device code", body = crate::http::error::ErrorResponse),
        (status = 409, description = "Device request already decided", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn device_approve(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<DeviceDecisionRequest>,
) -> Result<Json<DeviceDecisionResponse>, ApiError> {
    decide_device(&state, &headers, &request.user_code, true).await
}

/// Deny a pending CLI device login request.
#[utoipa::path(
    post,
    path = "/api/v1/auth/device/deny",
    tag = "auth",
    operation_id = "deviceDeny",
    request_body = DeviceDecisionRequest,
    responses(
        (status = 200, description = "Device login denied", body = DeviceDecisionResponse),
        (status = 400, description = "Device request expired", body = crate::http::error::ErrorResponse),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse),
        (status = 404, description = "Unknown device code", body = crate::http::error::ErrorResponse),
        (status = 409, description = "Device request already decided", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn device_deny(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<DeviceDecisionRequest>,
) -> Result<Json<DeviceDecisionResponse>, ApiError> {
    decide_device(&state, &headers, &request.user_code, false).await
}

/// Exchange a device code for an API token. The token is returned exactly
/// once; polling too quickly returns `slow_down` and approved requests are
/// consumed atomically.
#[utoipa::path(
    post,
    path = "/api/v1/auth/device/token",
    tag = "auth",
    operation_id = "deviceToken",
    request_body = DeviceTokenRequest,
    responses(
        (status = 200, description = "API token issued", body = DeviceTokenResponse),
        (status = 400, description = "authorization_pending / slow_down / access_denied / expired_token / invalid_grant", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn device_token(
    State(state): State<AppState>,
    Json(request): Json<DeviceTokenRequest>,
) -> Result<Json<DeviceTokenResponse>, ApiError> {
    let db = database(&state)?;
    let issued = device_auth::exchange(db, &request.device_code).await?;
    Ok(Json(DeviceTokenResponse {
        token: issued.token,
        token_type: "Bearer".to_owned(),
        expires_at: issued.expires_at,
        scopes: issued.scopes,
        token_prefix: issued.token_prefix,
        name: issued.name,
    }))
}

impl From<DeviceAuthError> for ApiError {
    fn from(error: DeviceAuthError) -> Self {
        match error {
            DeviceAuthError::Database(error) => {
                tracing::error!(error = %error, "device auth database operation failed");
                ApiError::internal("internal server error")
            }
            DeviceAuthError::Validation(message) => ApiError::bad_request(message),
            DeviceAuthError::NotFound => ApiError::new(
                http::StatusCode::NOT_FOUND,
                "device_request_not_found",
                error.to_string(),
            ),
            DeviceAuthError::Forbidden => ApiError::forbidden(error.to_string()),
            DeviceAuthError::Conflict(message) => ApiError::conflict(message),
            DeviceAuthError::Crypto(message) => {
                tracing::error!(error = %message, "device auth cryptography failed");
                ApiError::internal("internal server error")
            }
            DeviceAuthError::Expired => ApiError::new(
                http::StatusCode::BAD_REQUEST,
                "expired_token",
                error.to_string(),
            ),
            DeviceAuthError::Pending => ApiError::new(
                http::StatusCode::BAD_REQUEST,
                "authorization_pending",
                error.to_string(),
            ),
            DeviceAuthError::SlowDown => ApiError::new(
                http::StatusCode::BAD_REQUEST,
                "slow_down",
                error.to_string(),
            ),
            DeviceAuthError::AccessDenied => ApiError::new(
                http::StatusCode::BAD_REQUEST,
                "access_denied",
                error.to_string(),
            ),
            DeviceAuthError::InvalidGrant => ApiError::new(
                http::StatusCode::BAD_REQUEST,
                "invalid_grant",
                error.to_string(),
            ),
        }
    }
}
