#![forbid(unsafe_code)]

//! Synchronization engine for the shared cloudfile client kernel.
//!
//! Owns snapshot/cursor pull, push/conflict handling, 410 reset, status and
//! `watch` (SSE wakeups with polling fallback), state transitions, events and
//! reserved selective-sync/offline-queue interfaces. It depends on
//! `cloudfile-sdk`, `cloudfile-transfer` and `cloudfile-store`.

pub mod engine;
pub mod events;

pub use engine::{
    LocalFileState, SpaceSyncState, SyncStateFile, SyncedNode, pull, push, raw_changes,
    raw_snapshot, status, watch,
};
pub use events::{
    ConflictPolicy, NoopReporter, OfflineQueue, PendingOperation, SyncEvent, SyncEventSink,
    SyncReporter, SyncScope,
};
