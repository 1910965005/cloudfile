use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    config::WebConfig,
    http::{
        error::ApiError,
        session::{
            authenticate, clear_session_cookie, extract_session_token, require_browser_session,
            require_platform_admin, require_scope, session_cookie, session_ttl,
        },
        spaces::SCOPE_SPACES_READ,
    },
    identity::{
        self, ApiToken, AuthContext, EmergencyMode, User, activate_emergency_mode,
        active_emergency_mode,
    },
    oidc::list_enabled_providers,
    state::AppState,
    totp,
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
    pub avatar_url: Option<String>,
    pub avatar_updated_at: Option<DateTime<Utc>>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
}

impl From<&User> for UserDto {
    fn from(user: &User) -> Self {
        let avatar_url = identity::avatar_url(
            user.id,
            user.avatar_object_key.is_some(),
            user.avatar_updated_at,
        );
        Self {
            id: user.id,
            tenant_id: user.tenant_id,
            display_name: user.display_name.clone(),
            email: user.email.clone(),
            status: user.status.clone(),
            is_platform_admin: user.is_platform_admin,
            created_at: user.created_at,
            updated_at: user.updated_at,
            avatar_url,
            avatar_updated_at: user.avatar_updated_at,
            status_emoji: user.status_emoji.clone(),
            status_text: user.status_text.clone(),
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
        Self::from_context_user(context, &context.user)
    }

    pub fn from_context_user(context: &AuthContext, user: &User) -> Self {
        Self {
            user: UserDto::from(user),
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
pub struct ApiTokenUpdateRequest {
    pub name: String,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProfileUpdateRequest {
    pub display_name: String,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AvatarUploadRequest {
    pub content_type: String,
    pub data_base64: String,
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

pub const MFA_COOKIE: &str = "cloudfile_mfa";

fn mfa_cookie(token: &str, max_age_seconds: i64, web: &WebConfig) -> String {
    let secure = if crate::http::session::secure_cookies(web) {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{MFA_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_seconds}{secure}"
    )
}

fn clear_mfa_cookie(web: &WebConfig) -> String {
    let secure = if crate::http::session::secure_cookies(web) {
        "; Secure"
    } else {
        ""
    };
    format!("{MFA_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}")
}

fn extract_named_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(value) = value.to_str() else { continue };
        for pair in value.split(';') {
            let Some((key, raw)) = pair.trim().split_once('=') else {
                continue;
            };
            if key.trim() == name {
                let token = raw.trim();
                if !token.is_empty() {
                    return Some(token.to_owned());
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MfaRequiredResponse {
    pub mfa_required: bool,
    pub expires_at: DateTime<Utc>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum LocalLoginResponse {
    Authenticated(AuthMeResponse),
    MfaRequired(MfaRequiredResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TotpStatusResponse {
    pub enabled: bool,
    pub enabled_at: Option<DateTime<Utc>>,
    pub recovery_codes_remaining: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TotpSetupResponse {
    pub secret: String,
    pub otpauth_uri: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TotpCodeRequest {
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TotpEnableResponse {
    pub enabled: bool,
    pub recovery_codes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AdminTotpResetRequest {
    pub reason: String,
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
        (status = 200, description = "Logged in or MFA challenge required", body = LocalLoginResponse),
        (status = 401, description = "Invalid credentials", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn local_admin_login(
    State(state): State<AppState>,
    Json(request): Json<LocalLoginRequest>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let web = state.config().web.clone();
    let totp_settings = state.config().auth.totp.clone();
    let user =
        identity::verify_local_admin_credentials(db, &request.username, &request.password).await?;
    if totp::is_enabled(db, user.id, &totp_settings).await? {
        let (challenge, expires_at) =
            totp::create_challenge(db, user.id, user.tenant_id, "local_admin").await?;
        let mut response = Json(MfaRequiredResponse {
            mfa_required: true,
            expires_at,
        })
        .into_response();
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
        return attach_cookie(
            response,
            mfa_cookie(&challenge, cookie_max_age(expires_at), &web),
        );
    }
    let issued = identity::create_local_admin_session(db, user.id, session_ttl(&web)).await?;
    let context = identity::authenticate_session(db, &issued.token)
        .await?
        .ok_or_else(|| ApiError::internal("session could not be loaded"))?;
    let response = Json(AuthMeResponse::from_context(&context)).into_response();
    attach_cookie(
        response,
        session_cookie(
            &issued.token,
            cookie_max_age(issued.session.expires_at),
            &web,
        ),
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
    attach_cookie(response, clear_session_cookie(&state.config().web))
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
        let web = state.config().web.clone();
        let cookie = HeaderValue::from_str(&clear_session_cookie(&web))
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
    let web = state.config().web.clone();
    let totp_settings = state.config().auth.totp.clone();
    if totp::is_enabled(db, result.user.id, &totp_settings).await? {
        // Do not keep a full session before the second factor is verified.
        identity::revoke_session(db, &result.session.token).await?;
        let (challenge, expires_at) =
            totp::create_challenge(db, result.user.id, result.user.tenant_id, "oidc").await?;
        let location = HeaderValue::from_str(&format!("{}/mfa", web.web_base_url))
            .map_err(|_| ApiError::internal("invalid post-login redirect URL"))?;
        let mut response = StatusCode::SEE_OTHER.into_response();
        response.headers_mut().insert(header::LOCATION, location);
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
        return attach_cookie(
            response,
            mfa_cookie(&challenge, cookie_max_age(expires_at), &web),
        );
    }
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
            &web,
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

/// Update editable metadata of an API token owned by the current user.
#[utoipa::path(
    patch,
    path = "/api/v1/auth/api-tokens/{token_id}",
    tag = "auth",
    operation_id = "updateApiToken",
    params(("token_id" = Uuid, Path, description = "API token ID")),
    request_body = ApiTokenUpdateRequest,
    responses(
        (status = 200, description = "Token updated", body = ApiTokenDto),
        (status = 400, description = "Invalid request", body = crate::http::error::ErrorResponse),
        (status = 404, description = "Token not found", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn update_api_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token_id): Path<Uuid>,
    Json(request): Json<ApiTokenUpdateRequest>,
) -> Result<Json<ApiTokenDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let token = identity::update_api_token(
        db,
        context.user.id,
        token_id,
        &request.name,
        request.expires_at,
    )
    .await?;
    Ok(Json(ApiTokenDto::from(token)))
}

/// Permanently delete a revoked or expired API token owned by the current user.
#[utoipa::path(
    delete,
    path = "/api/v1/auth/api-tokens/{token_id}/purge",
    tag = "auth",
    operation_id = "purgeApiToken",
    params(("token_id" = Uuid, Path, description = "API token ID")),
    responses(
        (status = 204, description = "Token deleted"),
        (status = 409, description = "Token is still active", body = crate::http::error::ErrorResponse),
        (status = 404, description = "Token not found", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn purge_api_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    identity::purge_api_token(db, context.user.id, token_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_avatar_bytes(content_type: &str, data: &[u8]) -> Result<(), ApiError> {
    let valid = match content_type {
        "image/png" => data.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "image/jpeg" => data.starts_with(&[0xff, 0xd8, 0xff]),
        "image/webp" => data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP",
        _ => return Err(ApiError::bad_request("unsupported avatar content type")),
    };
    if !valid {
        return Err(ApiError::bad_request(
            "avatar bytes do not match content type",
        ));
    }
    Ok(())
}

fn avatar_content_type(value: &str) -> Result<(&'static str, &'static str), ApiError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "image/png" => Ok(("image/png", "png")),
        "image/jpeg" => Ok(("image/jpeg", "jpg")),
        "image/webp" => Ok(("image/webp", "webp")),
        _ => Err(ApiError::bad_request("unsupported avatar content type")),
    }
}

/// Update editable profile fields for the current user.
#[utoipa::path(
    put,
    path = "/api/v1/auth/me/profile",
    tag = "auth",
    operation_id = "updateProfile",
    request_body = ProfileUpdateRequest,
    responses(
        (status = 200, description = "Profile updated", body = AuthMeResponse),
        (status = 400, description = "Invalid request", body = crate::http::error::ErrorResponse),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn update_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ProfileUpdateRequest>,
) -> Result<Json<AuthMeResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let user = identity::update_user_profile(
        db,
        context.user.id,
        &request.display_name,
        request.status_emoji.as_deref(),
        request.status_text.as_deref(),
    )
    .await?;
    Ok(Json(AuthMeResponse::from_context_user(&context, &user)))
}

/// Upload a cropped square avatar for the current user.
#[utoipa::path(
    put,
    path = "/api/v1/auth/me/avatar",
    tag = "auth",
    operation_id = "uploadAvatar",
    request_body = AvatarUploadRequest,
    responses(
        (status = 200, description = "Avatar updated", body = AuthMeResponse),
        (status = 400, description = "Invalid image", body = crate::http::error::ErrorResponse),
        (status = 413, description = "Image too large", body = crate::http::error::ErrorResponse),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn upload_avatar(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<AvatarUploadRequest>,
) -> Result<Json<AuthMeResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let (content_type, extension) = avatar_content_type(&request.content_type)?;
    let data = STANDARD
        .decode(request.data_base64.trim())
        .map_err(|_| ApiError::bad_request("invalid base64 image data"))?;
    if data.is_empty() {
        return Err(ApiError::bad_request("avatar image is empty"));
    }
    if data.len() > 1024 * 1024 {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "avatar image must be at most 1 MiB",
        ));
    }
    validate_avatar_bytes(content_type, &data)?;
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let key = format!(
        "avatars/{}/{}/{}.{}",
        context.user.tenant_id,
        context.user.id,
        Uuid::now_v7(),
        extension
    );
    storage
        .put_object(&key, Bytes::from(data))
        .await
        .map_err(|_| ApiError::bad_gateway("object storage request failed"))?;
    let (user, old_key) =
        match identity::set_user_avatar(db, context.user.id, &key, content_type).await {
            Ok(result) => result,
            Err(error) => {
                let _ = storage.delete_object(&key).await;
                return Err(error.into());
            }
        };
    if let Some(old_key) = old_key {
        let _ = storage.delete_object(&old_key).await;
    }
    Ok(Json(AuthMeResponse::from_context_user(&context, &user)))
}

/// Remove the current user's avatar and fall back to the built-in avatar.
#[utoipa::path(
    delete,
    path = "/api/v1/auth/me/avatar",
    tag = "auth",
    operation_id = "deleteAvatar",
    responses(
        (status = 200, description = "Avatar removed", body = AuthMeResponse),
        (status = 403, description = "Browser session required", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn delete_avatar(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AuthMeResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let (user, old_key) = identity::clear_user_avatar(db, context.user.id).await?;
    if let (Some(storage), Some(old_key)) = (state.storage(), old_key) {
        let _ = storage.delete_object(&old_key).await;
    }
    Ok(Json(AuthMeResponse::from_context_user(&context, &user)))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserProfileDto {
    pub id: Uuid,
    pub username: Option<String>,
    pub display_name: String,
    pub email: Option<String>,
    pub status: String,
    pub avatar_url: Option<String>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Fetch a tenant-scoped public profile for an active user.
#[utoipa::path(
    get,
    path = "/api/v1/users/{user_id}/profile",
    tag = "users",
    operation_id = "getUserProfile",
    params(("user_id" = Uuid, Path, description = "Target user ID")),
    responses(
        (status = 200, description = "User public profile", body = UserProfileDto),
        (status = 404, description = "User not found", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn get_user_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<Uuid>,
) -> Result<Json<UserProfileDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let profile = identity::get_public_user_profile(db, context.user.tenant_id, user_id)
        .await?
        .ok_or_else(|| ApiError::not_found("user not found"))?;
    Ok(Json(UserProfileDto {
        id: profile.id,
        username: profile.username,
        display_name: profile.display_name,
        email: profile.email,
        status: profile.status,
        avatar_url: identity::avatar_url(
            profile.id,
            profile.avatar_object_key.is_some(),
            profile.avatar_updated_at,
        ),
        status_emoji: profile.status_emoji,
        status_text: profile.status_text,
        created_at: profile.created_at,
    }))
}

/// Fetch a user's avatar bytes within the current tenant.
#[utoipa::path(
    get,
    path = "/api/v1/users/{user_id}/avatar",
    tag = "auth",
    operation_id = "getUserAvatar",
    params(("user_id" = Uuid, Path, description = "Target user ID")),
    responses(
        (status = 200, description = "Avatar image bytes"),
        (status = 404, description = "Avatar not found", body = crate::http::error::ErrorResponse)
    )
)]
pub async fn get_user_avatar(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    let Some((key, content_type)) =
        identity::get_user_avatar(db, context.user.tenant_id, user_id).await?
    else {
        return Err(ApiError::not_found("avatar not found"));
    };
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let data = storage
        .get_object(&key)
        .await
        .map_err(|error| match error {
            cloudfile_storage::StorageError::NotFound(_) => ApiError::not_found("avatar not found"),
            _ => ApiError::bad_gateway("object storage request failed"),
        })?;
    let response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "private, max-age=300")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(data))
        .map_err(|_| ApiError::internal("failed to build avatar response"))?;
    Ok(response)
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

#[utoipa::path(get, path = "/api/v1/auth/totp", tag = "auth", operation_id = "getTotpStatus", responses((status = 200, description = "TOTP status", body = TotpStatusResponse)))]
pub async fn get_totp_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<TotpStatusResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let totp_settings = state.config().auth.totp.clone();
    let status = totp::status(db, context.user.id, &totp_settings).await?;
    Ok(Json(TotpStatusResponse {
        enabled: status.enabled,
        enabled_at: status.enabled_at,
        recovery_codes_remaining: status.recovery_codes_remaining,
    }))
}

#[utoipa::path(post, path = "/api/v1/auth/totp/setup", tag = "auth", operation_id = "setupTotp", responses((status = 200, description = "TOTP setup", body = TotpSetupResponse)))]
pub async fn setup_totp(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<TotpSetupResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let totp_settings = state.config().auth.totp.clone();
    let (secret, otpauth_uri, expires_at) = totp::setup(
        db,
        context.user.id,
        context.user.tenant_id,
        context
            .user
            .email
            .as_deref()
            .unwrap_or(&context.user.display_name),
        &totp_settings,
    )
    .await?;
    Ok(Json(TotpSetupResponse {
        secret,
        otpauth_uri,
        expires_at,
    }))
}

#[utoipa::path(post, path = "/api/v1/auth/totp/enable", tag = "auth", operation_id = "enableTotp", request_body = TotpCodeRequest, responses((status = 200, description = "TOTP enabled", body = TotpEnableResponse)))]
pub async fn enable_totp(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<TotpCodeRequest>,
) -> Result<Json<TotpEnableResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let totp_settings = state.config().auth.totp.clone();
    let codes = totp::enable(db, context.user.id, &request.code, &totp_settings).await?;
    Ok(Json(TotpEnableResponse {
        enabled: true,
        recovery_codes: codes,
    }))
}

#[utoipa::path(post, path = "/api/v1/auth/totp/disable", tag = "auth", operation_id = "disableTotp", request_body = TotpCodeRequest, responses((status = 204, description = "TOTP disabled")))]
pub async fn disable_totp(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<TotpCodeRequest>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    let totp_settings = state.config().auth.totp.clone();
    totp::disable(db, context.user.id, &request.code, &totp_settings).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(post, path = "/api/v1/auth/mfa/verify", tag = "auth", operation_id = "verifyMfa", request_body = TotpCodeRequest, responses((status = 200, description = "MFA verified", body = AuthMeResponse)))]
pub async fn verify_mfa(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<TotpCodeRequest>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let token = extract_named_cookie(&headers, MFA_COOKIE).ok_or_else(|| {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "mfa_challenge_expired",
            "MFA challenge is missing or expired; sign in again",
        )
    })?;
    let code = request.code.trim();
    if code.is_empty() {
        return Err(ApiError::bad_request("code is required"));
    }
    let web = state.config().web.clone();
    let totp_settings = state.config().auth.totp.clone();
    let (user_id, _tenant_id, method) =
        match totp::complete_challenge(db, &token, code, &totp_settings).await {
            Ok(value) => value,
            Err(error) => {
                if matches!(error, totp::TotpError::InvalidCode) {
                    state.metrics().record_totp_verify_failure();
                }
                return Err(error.into());
            }
        };
    let recovery_used = code.len() != 6 || !code.chars().all(|ch| ch.is_ascii_digit());
    if recovery_used {
        state.metrics().record_totp_recovery_used();
    }
    let ttl = session_ttl(&web);
    let issued = match method.as_str() {
        "local_admin" => identity::create_local_admin_session(db, user_id, ttl).await?,
        _ => identity::create_oidc_session(db, user_id, ttl).await?,
    };
    let context = identity::authenticate_session(db, &issued.token)
        .await?
        .ok_or_else(|| ApiError::internal("session could not be loaded"))?;
    let mut response = Json(AuthMeResponse::from_context(&context)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    let response = attach_cookie(
        response,
        session_cookie(
            &issued.token,
            cookie_max_age(issued.session.expires_at),
            &web,
        ),
    )?;
    let mut response = response;
    let cookie = HeaderValue::from_str(&clear_mfa_cookie(&web))
        .map_err(|_| ApiError::internal("failed to clear MFA cookie"))?;
    response.headers_mut().append(header::SET_COOKIE, cookie);
    Ok(response)
}

#[utoipa::path(post, path = "/api/v1/admin/users/{user_id}/totp/reset", tag = "auth", operation_id = "adminResetTotp", params(("user_id" = Uuid, Path, description = "Target user")), request_body = AdminTotpResetRequest, responses((status = 204, description = "TOTP reset")))]
pub async fn admin_reset_totp(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<Uuid>,
    Json(request): Json<AdminTotpResetRequest>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_browser_session(&context)?;
    require_platform_admin(&context)?;
    totp::admin_reset(
        db,
        context.user.id,
        context.user.tenant_id,
        user_id,
        &request.reason,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
