use axum::http::{HeaderMap, header};
use chrono::Duration;

use crate::{
    http::error::ApiError,
    identity::{AuthContext, AuthMethod, authenticate_api_token, authenticate_session},
    state::AppState,
};

pub const SESSION_COOKIE: &str = "cloudfile_session";

pub fn session_ttl() -> Duration {
    let hours = std::env::var("CLOUDFILE_SESSION_HOURS")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|hours| (1..=720).contains(hours))
        .unwrap_or(12);
    Duration::hours(hours)
}

pub fn secure_cookies() -> bool {
    std::env::var("CLOUDFILE_COOKIE_SECURE")
        .map(|value| matches!(value.as_str(), "true" | "1" | "yes"))
        .unwrap_or(false)
}

pub fn session_cookie(token: &str, max_age_seconds: i64) -> String {
    let secure = if secure_cookies() { "; Secure" } else { "" };
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_seconds}{secure}"
    )
}

pub fn clear_session_cookie() -> String {
    let secure = if secure_cookies() { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}")
}

pub fn session_cookie_header(token: &str, max_age_seconds: i64) -> (header::HeaderName, String) {
    (header::SET_COOKIE, session_cookie(token, max_age_seconds))
}

pub fn extract_session_token(headers: &HeaderMap) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(value) = value.to_str() else {
            continue;
        };
        for pair in value.split(';') {
            let Some((name, raw)) = pair.trim().split_once('=') else {
                continue;
            };
            if name.trim() == SESSION_COOKIE {
                let token = raw.trim();
                if !token.is_empty() {
                    return Some(token.to_owned());
                }
            }
        }
    }
    None
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

fn cookie_origin_allowed(headers: &HeaderMap) -> bool {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        // Non-browser clients (curl, tests) may omit Origin entirely.
        return true;
    };
    if let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        && origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            == Some(host)
    {
        return true;
    }
    let web_base = std::env::var("CLOUDFILE_WEB_BASE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:5173".to_owned());
    origin.trim_end_matches('/') == web_base.trim_end_matches('/')
}

/// Return the configured PostgreSQL pool or a service-unavailable error.
pub fn database(state: &AppState) -> Result<&sqlx::PgPool, ApiError> {
    state
        .db()
        .ok_or_else(|| ApiError::service_unavailable("database is not configured"))
}

/// Authenticate either an API Bearer token or a browser session cookie.
pub async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<AuthContext, ApiError> {
    let db = state
        .db()
        .ok_or_else(|| ApiError::service_unavailable("database is not configured"))?;

    if let Some(token) = extract_bearer_token(headers) {
        return authenticate_api_token(db, &token, None)
            .await?
            .ok_or_else(ApiError::unauthenticated);
    }

    if let Some(token) = extract_session_token(headers) {
        if !cookie_origin_allowed(headers) {
            return Err(ApiError::forbidden("cross-origin cookie request rejected"));
        }
        return authenticate_session(db, &token)
            .await?
            .ok_or_else(ApiError::unauthenticated);
    }

    Err(ApiError::unauthenticated())
}

pub fn require_scope(context: &AuthContext, scope: &str) -> Result<(), ApiError> {
    if let Some(scopes) = &context.api_scopes
        && !scopes
            .iter()
            .any(|granted| granted == "*" || granted == scope)
    {
        return Err(ApiError::insufficient_scope(scope));
    }
    Ok(())
}

pub fn require_browser_session(context: &AuthContext) -> Result<(), ApiError> {
    if context.method == AuthMethod::ApiToken {
        return Err(ApiError::forbidden(
            "this operation requires a browser session, not an API token",
        ));
    }
    Ok(())
}

pub fn require_platform_admin(context: &AuthContext) -> Result<(), ApiError> {
    if !context.is_platform_admin() {
        return Err(ApiError::forbidden("platform administrator required"));
    }
    Ok(())
}
