#![forbid(unsafe_code)]

//! Facade and high-level domain services for the shared cloudfile client kernel.
//!
//! This crate composes `cloudfile-sdk`, `cloudfile-transfer`, `cloudfile-store`
//! and `cloudfile-sync` into the single business-logic surface consumed by the
//! CLI shell and future desktop/mobile shells. It only re-exports types and
//! orchestrates domain services; it does not introduce a second network,
//! transfer, sync or state implementation.

pub mod services;

pub use cloudfile_sdk as sdk;
pub use cloudfile_store as store;
pub use cloudfile_sync as sync;
pub use cloudfile_transfer as transfer;
