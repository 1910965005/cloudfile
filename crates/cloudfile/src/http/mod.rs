pub mod auth;
pub mod error;
pub mod session;
pub mod system;

use axum::{
    Router,
    routing::{delete, get, post},
};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

/// Build the HTTP router for the API process.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(system::healthz))
        .route("/readyz", get(system::readiness))
        .route("/api/v1/system/info", get(system::system_info))
        .route("/api/v1/auth/config", get(auth::auth_config))
        .route("/api/v1/auth/local/login", post(auth::local_admin_login))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::auth_me))
        .route("/api/v1/auth/oidc/{slug}/login", get(auth::oidc_login))
        .route(
            "/api/v1/auth/oidc/{slug}/callback",
            get(auth::oidc_callback),
        )
        .route(
            "/api/v1/auth/api-tokens",
            get(auth::list_api_tokens).post(auth::create_api_token),
        )
        .route(
            "/api/v1/auth/api-tokens/{token_id}",
            delete(auth::revoke_api_token),
        )
        .route(
            "/api/v1/admin/emergency-mode",
            get(auth::get_emergency_mode)
                .post(auth::activate_emergency)
                .delete(auth::deactivate_emergency),
        )
        .route("/api/v1/openapi.json", get(crate::openapi::openapi_json))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
