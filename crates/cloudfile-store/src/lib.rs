#![forbid(unsafe_code)]

//! Local state, cache and platform traits for the shared cloudfile client kernel.
//!
//! Provides the clean JSON `version: 2` sync state backend
//! (`.cloudfile-sync.json`), `LocalFs`/`Clock` platform traits, the
//! read-only self-check boundary, the `ContentCache` trait and documented
//! SQLite DDL for future desktop/mobile clients. This batch intentionally
//! pulls in no SQLite driver and implements no content-cache storage or LRU.

pub mod cache;
pub mod platform;
pub mod sqlite;
pub mod state;

pub use cache::{CacheKey, ContentCache, ContentCacheEntry, ContentCacheStats};
pub use platform::{
    Clock, FixedClock, LocalFs, SelfCheckIssue, SelfCheckReport, StateSelfCheck, StdLocalFs,
    SystemClock,
};
pub use state::{
    JsonStateStore, LocalFileStampV2, STATE_FILE_NAME, STATE_VERSION, SpaceSyncStateV2, StateStore,
    StoreError, StoreErrorKind, SyncNodeRecordV2, SyncStateV2,
};
