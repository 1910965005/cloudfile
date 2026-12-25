#![forbid(unsafe_code)]

//! Independent WebDAV gateway process (v0.8 / 7.5).
//!
//! Protocol handling lives in this crate while authentication, quota, upload
//! sessions, versioning, recycle bin, sync/audit and object storage are reused
//! from the `cloudfile` domain library. The gateway only accepts API tokens
//! (Basic password or Bearer), never browser cookies.

pub mod error;
pub mod handlers;
pub mod lock;
pub mod path;
pub mod settings;
pub mod xml;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{any, get},
};
use tower_http::trace::TraceLayer;

use handlers::DavState;

pub fn router(state: DavState) -> Router {
    Router::new()
        .route("/healthz", get(handlers::healthz))
        .route("/readyz", get(handlers::readyz))
        .route("/dav", any(handlers::dispatch))
        .route("/dav/", any(handlers::dispatch))
        .route("/dav/{*path}", any(handlers::dispatch))
        .layer(DefaultBodyLimit::disable())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
