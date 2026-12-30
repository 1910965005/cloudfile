#![forbid(unsafe_code)]

//! Local state, cache and platform traits for the shared cloudfile client kernel.
//!
//! K4a defines the `StateStore` trait and the clean JSON `version: 2` backend
//! (`.cloudfile-sync.json`), plus `LocalFs`/`Clock`, the read-only self-check
//! interface, the `ContentCache` trait and documented SQLite DDL for future
//! desktop/mobile clients. This crate must not pull in a SQLite driver,
//! content-cache implementation or network client in this batch.

pub mod cache;
pub mod platform;
pub mod sqlite;
pub mod state;
