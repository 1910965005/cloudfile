//! CLI compatibility wrapper over `cloudfile-sync` and the JSON v2 store.
//!
//! The sync engine, state persistence and SSE watch loop live in the shared
//! kernel; this module only adapts CLI options/output and error mapping.

use std::path::Path;

use cloudfile_client::sync::{
    ConflictPolicy as KernelConflictPolicy, SyncReporter, pull as kernel_pull, push as kernel_push,
    raw_changes as kernel_raw_changes, raw_snapshot as kernel_raw_snapshot,
    status as kernel_status, watch as kernel_watch,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    args::SyncConflictArg,
    client::ApiClient,
    config::ResolvedConfig,
    error::{CliError, CliResult},
    output::Output,
};

impl SyncReporter for Output {
    fn progress(&self, message: &str) {
        Output::progress(self, message);
    }

    fn note(&self, message: &str) {
        Output::note(self, message);
    }

    fn info(&self, message: &str) {
        Output::info(self, message);
    }

    fn debug(&self, message: &str) {
        Output::debug(self, message);
    }
}

fn conflict_policy(conflict: SyncConflictArg) -> KernelConflictPolicy {
    match conflict {
        SyncConflictArg::Skip => KernelConflictPolicy::Skip,
        SyncConflictArg::Overwrite => KernelConflictPolicy::Overwrite,
        SyncConflictArg::Rename => KernelConflictPolicy::Rename,
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn pull(
    client: &ApiClient,
    output: &Output,
    config: &ResolvedConfig,
    space_ref: &str,
    local_dir: &Path,
    explicit_state: Option<&Path>,
    delete: bool,
    dry_run: bool,
    reset: bool,
) -> CliResult<Value> {
    kernel_pull(
        client.sdk(),
        output,
        config.default_space.as_deref(),
        space_ref,
        local_dir,
        explicit_state,
        delete,
        dry_run,
        reset,
    )
    .await
    .map_err(CliError::from)
}

#[allow(clippy::too_many_arguments)]
pub async fn push(
    client: &ApiClient,
    output: &Output,
    config: &ResolvedConfig,
    space_ref: &str,
    local_dir: &Path,
    dest: Option<&str>,
    explicit_state: Option<&Path>,
    conflict: SyncConflictArg,
    delete: bool,
    transfers: usize,
    dry_run: bool,
) -> CliResult<Value> {
    kernel_push(
        client.sdk(),
        output,
        config.default_space.as_deref(),
        space_ref,
        local_dir,
        dest,
        explicit_state,
        conflict_policy(conflict),
        delete,
        transfers,
        dry_run,
    )
    .await
    .map_err(CliError::from)
}

pub async fn status(
    space_id: Uuid,
    local_dir: &Path,
    explicit_state: Option<&Path>,
) -> CliResult<Value> {
    kernel_status(space_id, local_dir, explicit_state)
        .await
        .map_err(CliError::from)
}

#[allow(clippy::too_many_arguments)]
pub async fn watch(
    client: &ApiClient,
    output: &Output,
    config: &ResolvedConfig,
    space_ref: &str,
    local_dir: &Path,
    explicit_state: Option<&Path>,
    interval_seconds: u64,
    once: bool,
    delete: bool,
) -> CliResult<Value> {
    kernel_watch(
        client.sdk(),
        output,
        config.default_space.as_deref(),
        space_ref,
        local_dir,
        explicit_state,
        interval_seconds,
        once,
        delete,
    )
    .await
    .map_err(CliError::from)
}

pub async fn raw_snapshot(
    client: &ApiClient,
    space_id: Uuid,
    limit: Option<i64>,
    page_token: Option<&str>,
) -> CliResult<Value> {
    kernel_raw_snapshot(client.sdk(), space_id, limit, page_token)
        .await
        .map_err(CliError::from)
}

pub async fn raw_changes(
    client: &ApiClient,
    space_id: Uuid,
    cursor: Option<&str>,
    limit: Option<i64>,
) -> CliResult<Value> {
    kernel_raw_changes(client.sdk(), space_id, cursor, limit)
        .await
        .map_err(CliError::from)
}
