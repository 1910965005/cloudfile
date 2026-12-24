pub mod system;

use axum::{Router, routing::get};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

/// Build the HTTP router for the API process.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(system::healthz))
        .route("/readyz", get(system::readiness))
        .route("/api/v1/system/info", get(system::system_info))
        .route("/api/v1/openapi.json", get(crate::openapi::openapi_json))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
