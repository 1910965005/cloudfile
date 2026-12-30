//! Sync event, conflict policy, reporting and reserved offline boundaries.

use cloudfile_sdk::error::KernelError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    Skip,
    Overwrite,
    Rename,
}

impl ConflictPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Overwrite => "overwrite",
            Self::Rename => "rename",
        }
    }
}

pub trait SyncReporter: Send + Sync {
    fn progress(&self, message: &str);
    fn note(&self, message: &str);
    fn info(&self, message: &str);
    fn debug(&self, message: &str);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopReporter;

impl SyncReporter for NoopReporter {
    fn progress(&self, _message: &str) {}
    fn note(&self, _message: &str) {}
    fn info(&self, _message: &str) {}
    fn debug(&self, _message: &str) {}
}

/// Reserved selective-sync scope interface; the CLI uses whole-space sync in
/// this batch, while future clients can request narrower scopes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncScope {
    Space {
        space_id: String,
    },
    Folder {
        space_id: String,
        folder_id: String,
    },
    Nodes {
        space_id: String,
        node_ids: Vec<String>,
    },
}

/// Reserved offline write-back operation model (not executed in this batch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingOperation {
    pub id: String,
    pub kind: String,
    pub space_id: Option<String>,
    pub node_id: Option<String>,
    pub relative_path: Option<String>,
    pub base_cursor: Option<String>,
    pub base_version_no: Option<i64>,
    pub state: String,
    pub attempts: u32,
}

pub trait OfflineQueue {
    fn enqueue(&mut self, operation: PendingOperation) -> Result<(), KernelError>;
    fn pending(&self) -> Vec<PendingOperation>;
}

/// Sync lifecycle events available to shells for output/notifications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    CycleCompleted {
        cycles: u64,
        downloaded: u64,
        skipped: u64,
        deleted: u64,
    },
    SseFallback {
        reason: String,
    },
    Stopped,
}

pub trait SyncEventSink {
    fn emit(&self, event: &SyncEvent);
}
