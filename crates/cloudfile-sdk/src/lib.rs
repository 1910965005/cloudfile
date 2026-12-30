#![forbid(unsafe_code)]

//! Shared Rust client SDK for the public cloudfile REST API.
//!
//! This crate is the API/authentication/error/SSE/config layer of the shared
//! client kernel used by `cloudfile-cli` and future desktop/mobile clients.
//! It must only talk to the public REST API: it never depends on server
//! crates, database drivers, object-storage SDKs, or CLI UI crates.
//!
//! Planned boundaries (implemented in K2a–K2c):
//!
//! - transport: HTTP/1 + rustls client, retry/cancellation, verbose hooks;
//! - error: classified kernel errors and API error payloads;
//! - config: server/profile models shared with the CLI;
//! - auth: device flow, credential store and token resolution traits;
//! - sse: sync event stream client with reconnect and cancellation;
//! - typed DTOs for core domains and generic JSON support for outer domains.

pub mod auth;
pub mod config;
pub mod dto;
pub mod error;
pub mod sse;
pub mod transport;
