#![forbid(unsafe_code)]

//! cloudfile backend library.
//!
//! The crate starts as a modular monolith. HTTP routes, domain policies and
//! storage adapters will be added as separate modules while keeping the
//! binary layout (`api`, `worker`, `cli`) stable.

pub mod audit;
pub mod authz;
pub mod comments;
pub mod config;
pub mod copy;
pub mod copy_job;
pub mod db;
pub mod device_auth;
pub mod download;
pub mod favorites;
pub mod file_request;
pub mod http;
pub mod identity;
pub mod integrity;
pub mod metadata;
pub mod metrics;
pub mod oidc;
pub mod openapi;
pub mod preview;
pub mod quota;
pub mod rate_limit;
pub mod share;
pub mod spaces;
pub mod state;
pub mod sync;
pub mod tags;
pub mod task;
pub mod totp;
pub mod trash;
pub mod trash_batch;
pub mod upload;
pub mod version;
pub mod webhook;
pub mod worker;

pub use http::router;
