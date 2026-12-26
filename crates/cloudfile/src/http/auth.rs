use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::ApiError,
        session::{
            authenticate, clear_session_cookie, extract_session_token, require_browser_session,
            require_platform_admin, session_cookie, session_ttl,
        },
    },
    identity::{
        self, ApiToken, AuthContext, EmergencyMode, User, activate_emergency_mode,
        active_emergency_mode,
    },
    oidc::list_enabled_providers,
    state::AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OidcProviderDto {
    pub slug: String,
    pub issuer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthConfigResponse {
    pub local_admin_enabled: bool,
    pub oidc_providers: Vec<OidcProviderDto>,
    pub emergency_mode_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub display_name: String,
    pub email: Option<String>,
    pub status: String,
    pub is_platform_admin: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<&User> for UserDto {
    fn from(user: &User) -> Self {
        Self {
            id: user.id,
            tenant_id: user.tenant_id,
            display_name: user.display_name.clone(),
            email: user.email.clone(),
            status: user.status.clone(),
            is_platform_admin: user.is_platform_admin,
            created_at: user.created_at,
            updated_at: user.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthMeResponse {
    pub user: UserDto,
    pub method: String,
    pub session_id: Option<Uuid>,
    pub emergency_mode_id: Option<Uuid>,
    /// Scopes of the presented API token (omitted for browser sessions).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_scopes: Option<Vec<String>>,
    /// Expiry of the presented API token, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_token_expires_at: Option<DateTime<Utc>>,
}

impl AuthMeResponse {
    pub fn from_context(context: &AuthContext) -> Self {
        Self {
            user: UserDto::from(&context.user),
            method: context.method.as_str().to_owned(),
            session_id: context.session_id,
            emergency_mode_id: context.emergency_mode_id,
            api_scopes: context.api_scopes.clone(),
            api_token_expires_at: context.api_token_expires_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionDto {
    pub id: Uuid,
    pub auth_method: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RevokeOthersResponse {
    pub revoked_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LocalLoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenDto {
    pub id: Uuid,
    pub name: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl From<ApiToken> for ApiTokenDto {
    fn from(token: ApiToken) -> Self {
        Self {
            id: token.id,
            name: token.name,
            token_prefix: token.token_prefix,
            scopes: token.scopes,
            expires_at: token.expires_at,
            revoked_at: token.revoked_at,
            last_used_at: token.last_used_at,
            created_at: token.created_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApiTokenCreateRequest {
    pub name: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenCreatedResponse {
    pub token: String,
    pub record: ApiTokenDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmergencyModeDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub activated_by: Uuid,
    pub reason: String,
    pub activated_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub deactivated_at: Option<DateTime<Utc>>,
    pub deactivated_by: Option<Uuid>,
}

impl From<EmergencyMode> for EmergencyModeDto {
    fn from(mode: EmergencyMode) -> Self {
        Self {
            id: mode.id,
            tenant_id: mode.tenant_id,
            activated_by: mode.activated_by,
            reason: mode.reason,
            activated_at: mode.activated_at,
            expires_at: mode.expires_at,
            deactivated_at: mode.deactivated_at,
            deactivated_by: mode.deactivated_by,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmergencyModeStatusResponse {
    pub active: bool,
    pub mode: Option<EmergencyModeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmergencyModeActivateRequest {
    pub reason: String,
    pub ttl_minutes: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OidcCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

fn database(state: &AppState) -> Result<&sqlx::PgPool, ApiError> {
    state
        .db()
        .ok_or_else(|| ApiError::service_unavailable("database is not configured"))
}

fn attach_cookie(mut response: Response, cookie: String) -> Result<Response, ApiError> {
    let value = HeaderValue::from_str(&cookie)
        .map_err(|_| ApiError::internal("failed to build session cookie"))?;
    response.headers_mut().insert(header::SET_COOKIE, value);
    Ok(response)
}

fn cookie_max_age(expires_at: DateTime<Utc>) -> i64 {
    (expires_at - Utc::now()).num_seconds().max(0)
}

/// Public auth configuration used to render the login screen.
#[utoipa::path(
    get,
    path = "/api/v1/auth/config",
    tag = "auth",
    operation_id = "authConfig",
    responses((status = 200, description = "Available login methods", body = AuthConfigResponse))
)]
pub async fn auth_config(
    State(state): State<AppState>,
) -> Result<Json<AuthConfigResponse>, ApiError> {
    let Some(db) = state.db() else {
        return Ok(Json(AuthConfigResponse {
            local_admin_enabled: true,
            oidc_providers: Vec::new(),
            emergency_mode_active: false,
        }));
    };
    let providers = list_enabled_providers(db).await?;
    let emergency_mode_active = active_emergency_mode(db).await?.is_some();
    Ok(Json(AuthConfigResponse {
        local_admin_enabled: true,
        oidc_providers: providers
            .into_iter()
            .map(|provider| OidcProviderDto {
                slug: provider.slug,
                issuer: provider.issuer,
            })
            .collect(),
        emergency_mode_active,
    }))
}

/// Local administrator login. Sets an HttpOnly, SameSite=Lax session cookie.
#[utoipa::path(
    post,
    path = "/api/v1/auth/local/login",
    tag = "auth",
    operation_id = "localAdminLogin",
    request_body = LocalLoginRequest,
    responses(
        (status = 200, description = "Logged in", body = AuthMeResponse),
        (status = 401, description = "Invalid credentials", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn local_admin_login(
    State(state): State<AppState>,
    Json(request): Json<LocalLoginRequest>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let issued =
        identity::login_local_admin(db, &request.username, &request.password, session_ttl())
            .await?;
    let context = identity::authenticate_session(db, &issued.token)
        .await?
        .ok_or_else(|| ApiError::internal("session could not be loaded"))?;
    let response = Json(AuthMeResponse::from_context(&context)).into_response();
    attach_cookie(
        response,
        session_cookie(&issued.token, cookie_max_age(issued.session.expires_at)),
    )
}

/// Revoke the current session and clear the session cookie.
#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "auth",
    operation_id = "logout",
    responses((status = 204, description = "Session revoked"))
)]
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let (Some(db), Some(token)) = (state.db(), extract_session_token(&headers)) {
        identity::revoke_session(db, &token).await?;
    }
    let response = StatusCode::NO_CONTENT.into_response();
    attach_cookie(response, clear_session_cookie())
}

/// Return the currently authenticated user and authentication method.
#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    tag = "auth",
    operation_id = "authMe",
    responses(
        (status = 200, description = "Current principal", body = AuthMeResponse),
        (status = 401, description = "Unauthenticated", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn auth_me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AuthMeResponse>, ApiError> {
    let context = authenticate(&state, &headers).await?;
    Ok(Json(AuthMeResponse::from_context(&context)))
}

/// List active browser sessions for the signed-in user.
#[utoipa::path(
    get,
    path = "/api/v1/auth/sessions",
    tag = "auth",
    operation_id = "listSessions",
    responses(
        (status = 200, description = "Active sessions", body = Vec<SessionDto>),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn list_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<SessionDto>>, ApiError> {
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let db = database(&state)?;
    let sessions = identity::list_active_sessions(db, context.user.id)
        .await?
        .into_iter()
        .map(|session| SessionDto {
            id: session.id,
            auth_method: session.auth_method,
            created_at: session.created_at,
            last_seen_at: session.last_seen_at,
            expires_at: session.expires_at,
            current: context.session_id == Some(session.id),
        })
        .collect();
    Ok(Json(sessions))
}

/// Revoke one of the signed-in user's browser sessions.
#[utoipa::path(
    delete,
    path = "/api/v1/auth/sessions/{session_id}",
    tag = "auth",
    operation_id = "revokeSession",
    params(("session_id" = Uuid, Path, description = "Session ID")),
    responses(
        (status = 204, description = "Session revoked"),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse),
        (status = 404, description = "Session not found", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn revoke_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let db = database(&state)?;
    let revoked = identity::revoke_session_by_id(
        db,
        context.user.id,
        session_id,
        context.user.id,
        context.user.tenant_id,
    )
    .await?;
    if !revoked {
        return Err(ApiError::not_found("session not found"));
    }
    if context.session_id == Some(session_id) {
        let mut response = StatusCode::NO_CONTENT.into_response();
        let cookie = HeaderValue::from_str(&clear_session_cookie())
            .map_err(|_| ApiError::internal("failed to build session cookie"))?;
        response.headers_mut().insert(header::SET_COOKIE, cookie);
        Ok(response)
    } else {
        Ok(StatusCode::NO_CONTENT.into_response())
    }
}

/// Revoke all other active browser sessions while keeping the current one.
#[utoipa::path(
    post,
    path = "/api/v1/auth/sessions/revoke-others",
    tag = "auth",
    operation_id = "revokeOtherSessions",
    responses(
        (status = 200, description = "Other sessions revoked", body = RevokeOthersResponse),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn revoke_other_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<RevokeOthersResponse>, ApiError> {
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let current_session = context
        .session_id
        .ok_or_else(|| ApiError::internal("browser session id is missing"))?;
    let db = database(&state)?;
    let revoked_count = identity::revoke_other_sessions(
        db,
        context.user.id,
        current_session,
        context.user.id,
        context.user.tenant_id,
    )
    .await?;
    Ok(Json(RevokeOthersResponse { revoked_count }))
}

/// Start an OIDC Authorization Code + PKCE flow.
#[utoipa::path(
    get,
    path = "/api/v1/auth/oidc/{slug}/login",
    tag = "auth",
    operation_id = "oidcLogin",
    params(("slug" = String, Path, description = "OIDC provider slug")),
    responses(
        (status = 302, description = "Redirect to OIDC provider"),
        (status = 404, description = "Provider not found", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn oidc_login(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let oidc = state
        .oidc()
        .ok_or_else(|| ApiError::service_unavailable("OIDC is not configured"))?;
    let url = oidc.start_login(db, &slug).await?;
    let mut response = StatusCode::FOUND.into_response();
    let location = HeaderValue::from_str(&url)
        .map_err(|_| ApiError::internal("provider returned an invalid authorization URL"))?;
    response.headers_mut().insert(header::LOCATION, location);
    Ok(response)
}

/// Complete an OIDC login callback, set a session cookie and redirect to SPA.
#[utoipa::path(
    get,
    path = "/api/v1/auth/oidc/{slug}/callback",
    tag = "auth",
    operation_id = "oidcCallback",
    params(
        ("slug" = String, Path, description = "OIDC provider slug"),
        ("code" = Option<String>, Query, description = "Authorization code"),
        ("state" = Option<String>, Query, description = "Opaque state value")
    ),
    responses(
        (status = 303, description = "Logged in and redirected to the SPA"),
        (status = 400, description = "Invalid callback or flow", body = crate::http::error::ErrorResponse),
        (status = 401, description = "ID token rejected", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn oidc_callback(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<OidcCallbackQuery>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let oidc = state
        .oidc()
        .ok_or_else(|| ApiError::service_unavailable("OIDC is not configured"))?;
    if let Some(error) = query.error {
        let message = query
            .error_description
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(error);
        return Err(ApiError::bad_request(format!(
            "OIDC provider denied login: {message}"
        )));
    }
    let code = query
        .code
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request("missing OIDC authorization code"))?;
    let state_value = query
        .state
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request("missing OIDC state"))?;
    let result = oidc.finish_login(db, &slug, &code, &state_value).await?;
    let body = AuthMeResponse {
        user: UserDto::from(&result.user),
        method: "oidc".to_owned(),
        session_id: Some(result.session.session.id),
        emergency_mode_id: None,
        api_scopes: None,
        api_token_expires_at: None,
    };
    let mut response = (StatusCode::SEE_OTHER, Json(body)).into_response();
    let location = HeaderValue::from_str(&result.redirect_to)
        .map_err(|_| ApiError::internal("invalid post-login redirect URL"))?;
    response.headers_mut().insert(header::LOCATION, location);
    attach_cookie(
        response,
        session_cookie(
            &result.session.token,
            cookie_max_age(result.session.session.expires_at),
        ),
    )
}

/// Create an API token. The plaintext token is returned only once.
#[utoipa::path(
    post,
    path = "/api/v1/auth/api-tokens",
    tag = "auth",
    operation_id = "createApiToken",
    request_body = ApiTokenCreateRequest,
    responses(
        (status = 201, description = "Token created", body = ApiTokenCreatedResponse),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn create_api_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ApiTokenCreateRequest>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let issued = identity::create_api_token(
        db,
        context.user.id,
        &request.name,
        &request.scopes,
        request.expires_at,
    )
    .await?;
    let body = ApiTokenCreatedResponse {
        token: issued.token,
        record: ApiTokenDto::from(issued.record),
    };
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

/// List API token metadata for the current user.
#[utoipa::path(
    get,
    path = "/api/v1/auth/api-tokens",
    tag = "auth",
    operation_id = "listApiTokens",
    responses((status = 200, description = "API tokens", body = Vec<ApiTokenDto>))
)]
pub async fn list_api_tokens(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<ApiTokenDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let tokens = identity::list_api_tokens(db, context.user.id).await?;
    Ok(Json(tokens.into_iter().map(ApiTokenDto::from).collect()))
}

/// Revoke an API token owned by the current user.
#[utoipa::path(
    delete,
    path = "/api/v1/auth/api-tokens/{token_id}",
    tag = "auth",
    operation_id = "revokeApiToken",
    params(("token_id" = Uuid, Path, description = "API token ID")),
    responses(
        (status = 204, description = "Token revoked"),
        (status = 404, description = "Token not found", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn revoke_api_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    if identity::revoke_api_token(db, context.user.id, token_id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("API token not found"))
    }
}

/// Return whether emergency mode is active. Platform administrators only.
#[utoipa::path(
    get,
    path = "/api/v1/admin/emergency-mode",
    tag = "admin",
    operation_id = "getEmergencyMode",
    responses((status = 200, description = "Emergency mode status", body = EmergencyModeStatusResponse))
)]
pub async fn get_emergency_mode(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<EmergencyModeStatusResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    require_platform_admin(&context)?;
    let mode = active_emergency_mode(db).await?;
    Ok(Json(EmergencyModeStatusResponse {
        active: mode.is_some(),
        mode: mode.map(EmergencyModeDto::from),
    }))
}

/// Activate a bounded emergency mode window. Platform administrators only.
#[utoipa::path(
    post,
    path = "/api/v1/admin/emergency-mode",
    tag = "admin",
    operation_id = "activateEmergencyMode",
    request_body = EmergencyModeActivateRequest,
    responses(
        (status = 201, description = "Emergency mode activated", body = EmergencyModeDto),
        (status = 403, description = "Local administrator required", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn activate_emergency(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<EmergencyModeActivateRequest>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    require_platform_admin(&context)?;
    if !(5..=1440).contains(&request.ttl_minutes) {
        return Err(ApiError::bad_request(
            "ttlMinutes must be between 5 and 1440",
        ));
    }
    let mode = activate_emergency_mode(
        db,
        context.user.id,
        &request.reason,
        Duration::minutes(request.ttl_minutes),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(EmergencyModeDto::from(mode))).into_response())
}

/// Deactivate emergency mode and revoke its sessions.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/emergency-mode",
    tag = "admin",
    operation_id = "deactivateEmergencyMode",
    responses(
        (status = 200, description = "Emergency mode deactivated", body = EmergencyModeDto),
        (status = 404, description = "No active emergency mode", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn deactivate_emergency(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<EmergencyModeDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    require_platform_admin(&context)?;
    let mode = identity::deactivate_emergency_mode(db, context.user.id).await?;
    Ok(Json(EmergencyModeDto::from(mode)))
}
