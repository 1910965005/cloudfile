//! Background worker for durable lifecycle tasks (architecture D9/T4).
//!
//! The worker claims tasks through the lease-based task queue, executes
//! idempotent cleanup handlers, records exponential backoff with jitter on
//! failures, and logs a high-priority error when a task becomes dead.
//! Periodically it also sweeps expired upload sessions and reconciles quota
//! counters.

use std::{future::Future, time::Duration};

use cloudfile_storage::S3Storage;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    config::Config,
    copy_job::{self, CopyJobError},
    quota,
    sync::{self, SyncError, SyncMaintenanceSettings},
    task::{self, NewTask, Task, TaskQueue, TaskStatus},
    trash::{self, TrashError, TrashSettings},
    trash_batch::{self, TrashBatchError},
    upload::{self, UploadError, UploadSettings},
    version::{self, VersionError, VersionSettings},
    webhook,
};

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub worker_id: String,
    pub queues: Vec<String>,
    pub lease: Duration,
    pub retry_base_delay: Duration,
    pub retry_max_delay: Duration,
    pub sweep_batch: i64,
    pub webhook_allow_private_networks: bool,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            worker_id: format!("worker-{}", Uuid::now_v7()),
            queues: vec!["cleanup".to_owned()],
            lease: Duration::from_secs(60),
            retry_base_delay: Duration::from_secs(5),
            retry_max_delay: Duration::from_secs(300),
            sweep_batch: 100,
            webhook_allow_private_networks: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WorkerDomainConfig {
    pub sync: SyncMaintenanceSettings,
    pub trash: TrashSettings,
    pub versions: VersionSettings,
    pub upload: UploadSettings,
    pub task_retention_days: i32,
}

impl Default for WorkerDomainConfig {
    fn default() -> Self {
        Self {
            sync: SyncMaintenanceSettings::default(),
            trash: TrashSettings::default(),
            versions: VersionSettings::default(),
            upload: UploadSettings::default(),
            task_retention_days: 7,
        }
    }
}

impl WorkerDomainConfig {
    pub fn from_config(config: &Config) -> Self {
        Self {
            sync: config.sync.maintenance,
            trash: config.trash,
            versions: config.versions,
            upload: config.upload,
            task_retention_days: config.task_retention_days,
        }
    }
}

#[derive(Debug)]
pub enum WorkerError {
    Database(sqlx::Error),
    Upload(UploadError),
    Sync(SyncError),
    Trash(TrashError),
    Version(VersionError),
    CopyJob(CopyJobError),
    TrashBatch(TrashBatchError),
}

impl From<sqlx::Error> for WorkerError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<UploadError> for WorkerError {
    fn from(error: UploadError) -> Self {
        Self::Upload(error)
    }
}

impl From<SyncError> for WorkerError {
    fn from(error: SyncError) -> Self {
        Self::Sync(error)
    }
}

impl From<TrashError> for WorkerError {
    fn from(error: TrashError) -> Self {
        Self::Trash(error)
    }
}

impl From<VersionError> for WorkerError {
    fn from(error: VersionError) -> Self {
        Self::Version(error)
    }
}

impl From<CopyJobError> for WorkerError {
    fn from(error: CopyJobError) -> Self {
        Self::CopyJob(error)
    }
}

impl From<TrashBatchError> for WorkerError {
    fn from(error: TrashBatchError) -> Self {
        Self::TrashBatch(error)
    }
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "worker database error: {error}"),
            Self::Upload(error) => write!(f, "worker lifecycle error: {error}"),
            Self::Sync(error) => write!(f, "worker sync maintenance error: {error}"),
            Self::Trash(error) => write!(f, "worker trash maintenance error: {error}"),
            Self::Version(error) => write!(f, "worker version maintenance error: {error}"),
            Self::CopyJob(error) => write!(f, "worker copy job error: {error}"),
            Self::TrashBatch(error) => write!(f, "worker trash batch error: {error}"),
        }
    }
}

impl std::error::Error for WorkerError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskOutcome {
    Idle,
    Completed {
        task_id: Uuid,
        kind: String,
    },
    Failed {
        task_id: Uuid,
        kind: String,
        attempts: i32,
        dead: bool,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SweepSummary {
    pub expired_uploads: usize,
    pub quota_drifts: usize,
    pub sync_compacted_spaces: usize,
    pub sync_pruned_changes: usize,
    pub trash_purge_scheduled: usize,
    pub versions_pruned: usize,
    pub tasks_archived: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CleanupPayload {
    bucket: String,
    object_key: String,
    #[serde(default)]
    multipart_upload_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Worker {
    pool: PgPool,
    storage: S3Storage,
    queue: TaskQueue,
    config: WorkerConfig,
    domain: WorkerDomainConfig,
}

impl Worker {
    pub fn new(pool: PgPool, storage: S3Storage, config: WorkerConfig) -> Self {
        let queue = TaskQueue::new(pool.clone());
        Self {
            pool,
            storage,
            queue,
            config,
            domain: WorkerDomainConfig::default(),
        }
    }

    pub fn with_domain_config(mut self, domain: WorkerDomainConfig) -> Self {
        self.domain = domain;
        self
    }

    pub fn config(&self) -> &WorkerConfig {
        &self.config
    }

    pub fn queue(&self) -> &TaskQueue {
        &self.queue
    }

    /// Expire stale upload sessions and repair any quota counter drift.
    pub async fn sweep(&self) -> Result<SweepSummary, WorkerError> {
        let expired_uploads =
            upload::expire_stale_uploads(&self.pool, self.config.sweep_batch).await?;
        let drifts = quota::reconcile_quotas(&self.pool).await?;
        for drift in &drifts {
            tracing::warn!(
                tenant_id = %drift.tenant_id,
                space_id = %drift.space_id,
                previous_used = drift.previous_used_bytes,
                actual_used = drift.actual_used_bytes,
                previous_reserved = drift.previous_reserved_bytes,
                actual_reserved = drift.actual_reserved_bytes,
                "space quota counters were reconciled"
            );
        }
        let sync_summary = sync::run_maintenance(&self.pool, self.domain.sync).await?;
        if sync_summary.compacted_spaces > 0 || sync_summary.pruned_changes > 0 {
            tracing::info!(
                compacted_spaces = sync_summary.compacted_spaces,
                pruned_changes = sync_summary.pruned_changes,
                "space sync change log maintenance completed"
            );
        }
        let trash_purge_scheduled = trash::schedule_expired_trash(
            &self.pool,
            self.domain.trash.retention_days,
            self.config.sweep_batch,
        )
        .await?;
        if trash_purge_scheduled > 0 {
            tracing::info!(
                trash_purge_scheduled,
                "expired recycle-bin purge tasks scheduled"
            );
        }
        let versions_pruned = version::prune_versions(
            &self.pool,
            self.domain.versions,
            self.domain.upload.default_space_quota_bytes,
            self.config.sweep_batch,
        )
        .await?;
        if versions_pruned > 0 {
            tracing::info!(versions_pruned, "historical file versions pruned");
        }
        let dav_locks_expired = sqlx::query("DELETE FROM dav_lock WHERE expires_at <= now()")
            .execute(&self.pool)
            .await?
            .rows_affected() as usize;
        if dav_locks_expired > 0 {
            tracing::info!(dav_locks_expired, "expired WebDAV locks removed");
        }
        let task_retention_days = self.domain.task_retention_days;
        let tasks_archived = sqlx::query(
            "DELETE FROM task WHERE id IN (                  SELECT id FROM task                  WHERE status IN ('completed', 'cancelled')                    AND COALESCE(completed_at, updated_at) < now() - make_interval(days => $1)                  ORDER BY COALESCE(completed_at, updated_at) LIMIT $2              )",
        )
        .bind(task_retention_days)
        .bind(self.config.sweep_batch)
        .execute(&self.pool)
        .await?
        .rows_affected() as usize;
        if tasks_archived > 0 {
            tracing::info!(tasks_archived, "completed/cancelled tasks archived");
        }
        Ok(SweepSummary {
            expired_uploads,
            quota_drifts: drifts.len(),
            sync_compacted_spaces: sync_summary.compacted_spaces,
            sync_pruned_changes: sync_summary.pruned_changes,
            trash_purge_scheduled,
            versions_pruned,
            tasks_archived,
        })
    }

    /// Claim and execute at most one available task.
    pub async fn process_one(&self) -> Result<TaskOutcome, WorkerError> {
        let queues = if self.config.queues.is_empty() {
            None
        } else {
            Some(self.config.queues.as_slice())
        };
        let Some(task) = self
            .queue
            .claim_for_queues(&self.config.worker_id, self.config.lease, queues)
            .await?
        else {
            return Ok(TaskOutcome::Idle);
        };
        match execute_task(
            &self.pool,
            &self.storage,
            &task,
            self.config.webhook_allow_private_networks,
        )
        .await
        {
            Ok(()) => {
                let completed = self.queue.complete(task.id, &self.config.worker_id).await?;
                if !completed {
                    tracing::warn!(
                        task_id = %task.id,
                        kind = %task.kind,
                        "task lease was lost before completion was recorded"
                    );
                } else {
                    tracing::info!(
                        task_id = %task.id,
                        kind = %task.kind,
                        attempts = task.attempts,
                        "task completed"
                    );
                }
                Ok(TaskOutcome::Completed {
                    task_id: task.id,
                    kind: task.kind,
                })
            }
            Err(message) => {
                let delay = self.retry_delay(task.attempts);
                let failed = self
                    .queue
                    .fail(task.id, &self.config.worker_id, &message, delay)
                    .await?;
                match failed {
                    Some(failed) => {
                        let dead = failed.status == TaskStatus::Dead;
                        if dead {
                            tracing::error!(
                                task_id = %task.id,
                                kind = %task.kind,
                                attempts = failed.attempts,
                                error = %message,
                                "task dead-lettered"
                            );
                        } else {
                            tracing::warn!(
                                task_id = %task.id,
                                kind = %task.kind,
                                attempts = failed.attempts,
                                retry_delay_ms = failed_delay_ms(delay),
                                error = %message,
                                "task failed; retry scheduled"
                            );
                        }
                        Ok(TaskOutcome::Failed {
                            task_id: task.id,
                            kind: task.kind,
                            attempts: failed.attempts,
                            dead,
                        })
                    }
                    None => {
                        tracing::warn!(
                            task_id = %task.id,
                            kind = %task.kind,
                            "task lease was lost before failure was recorded"
                        );
                        Ok(TaskOutcome::Failed {
                            task_id: task.id,
                            kind: task.kind,
                            attempts: task.attempts,
                            dead: false,
                        })
                    }
                }
            }
        }
    }

    /// Process tasks until the configured queues are empty.
    pub async fn run_until_idle(&self) -> Result<usize, WorkerError> {
        let mut processed = 0;
        loop {
            match self.process_one().await? {
                TaskOutcome::Idle => break,
                TaskOutcome::Completed { .. } | TaskOutcome::Failed { .. } => {
                    processed += 1;
                }
            }
        }
        Ok(processed)
    }

    /// Long-running worker loop used by the `worker` subcommand.
    pub async fn run_forever<F>(
        &self,
        poll_interval: Duration,
        sweep_interval: Duration,
        shutdown: F,
    ) -> Result<(), WorkerError>
    where
        F: Future<Output = ()>,
    {
        tokio::pin!(shutdown);
        let mut next_sweep = tokio::time::Instant::now();
        loop {
            if tokio::time::Instant::now() >= next_sweep {
                match self.sweep().await {
                    Ok(summary) => {
                        tracing::info!(
                            expired_uploads = summary.expired_uploads,
                            quota_drifts = summary.quota_drifts,
                            trash_purge_scheduled = summary.trash_purge_scheduled,
                            versions_pruned = summary.versions_pruned,
                            tasks_archived = summary.tasks_archived,
                            "lifecycle sweep completed"
                        );
                    }
                    Err(error) => {
                        tracing::error!(error = %error, "lifecycle sweep failed");
                    }
                }
                next_sweep = tokio::time::Instant::now() + sweep_interval;
            }
            tokio::select! {
                _ = &mut shutdown => break,
                outcome = self.process_one() => {
                    let should_sleep = match outcome {
                        Ok(TaskOutcome::Idle) => true,
                        Ok(_) => false,
                        Err(error) => {
                            tracing::error!(error = %error, "worker task claim failed");
                            true
                        }
                    };
                    if should_sleep {
                        tokio::select! {
                            _ = &mut shutdown => break,
                            _ = tokio::time::sleep(poll_interval) => {}
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn retry_delay(&self, attempts: i32) -> Duration {
        let base_ms = u64::try_from(self.config.retry_base_delay.as_millis()).unwrap_or(u64::MAX);
        if base_ms == 0 {
            return Duration::ZERO;
        }
        let max_ms = u64::try_from(self.config.retry_max_delay.as_millis()).unwrap_or(u64::MAX);
        let exponent = (attempts.saturating_sub(1)).clamp(0, 20) as u32;
        let exponential = base_ms.saturating_mul(1u64 << exponent).min(max_ms);
        let jitter_window = (exponential / 4).max(1);
        let jitter = (Uuid::now_v7().as_u128() as u64) % jitter_window;
        Duration::from_millis(exponential.saturating_add(jitter).min(max_ms))
    }
}

fn failed_delay_ms(delay: Duration) -> u64 {
    u64::try_from(delay.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CopyTreePayload {
    job_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrashPurgePayload {
    node_type: String,
    node_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrashBatchPayload {
    batch_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebhookDeliveryPayload {
    delivery_id: Uuid,
}

async fn execute_task(
    pool: &PgPool,
    storage: &S3Storage,
    task: &Task,
    webhook_allow_private_networks: bool,
) -> Result<(), String> {
    match task.kind.as_str() {
        "upload.cleanup" | "file.cleanup" => {
            let payload: CleanupPayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid cleanup payload: {error}"))?;
            upload::cleanup_storage_objects(
                storage,
                &payload.bucket,
                &payload.object_key,
                payload.multipart_upload_id.as_deref(),
            )
            .await
            .map_err(|error| error.to_string())
        }
        "copy.tree" => {
            let payload: CopyTreePayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid copy payload: {error}"))?;
            copy_job::execute_copy_job(pool, storage, payload.job_id)
                .await
                .map_err(|error| error.to_string())
        }
        "trash.purge" => {
            let payload: TrashPurgePayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid trash purge payload: {error}"))?;
            execute_single_trash_purge(pool, storage, &payload.node_type, payload.node_id).await
        }
        "trash.purge_batch" | "trash.restore_batch" => {
            let payload: TrashBatchPayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid trash batch payload: {error}"))?;
            trash_batch::execute_batch(pool, storage, payload.batch_id)
                .await
                .map_err(|error| error.to_string())
        }
        "webhook.deliver" => {
            let payload: WebhookDeliveryPayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid webhook payload: {error}"))?;
            webhook::deliver(pool, payload.delivery_id, webhook_allow_private_networks)
                .await
                .map_err(|error| error.to_string())
        }
        other => Err(format!("unsupported task kind: {other}")),
    }
}

async fn execute_single_trash_purge(
    pool: &PgPool,
    storage: &S3Storage,
    node_type: &str,
    node_id: Uuid,
) -> Result<(), String> {
    let report = trash::purge_root_for_worker(pool, node_type, node_id)
        .await
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    let keys: Vec<String> = report
        .objects
        .into_iter()
        .filter(|(bucket, _)| bucket == storage.bucket())
        .map(|(_, key)| key)
        .collect();
    if !keys.is_empty() {
        let deleted = storage
            .delete_objects(&keys)
            .await
            .map_err(|error| error.to_string())?;
        for (key, _message) in deleted.failed {
            let _ = task::enqueue(
                pool,
                NewTask::new(
                    "file.cleanup",
                    json!({ "bucket": storage.bucket(), "objectKey": key }),
                )
                .queue("cleanup")
                .idempotency_key(format!("file.cleanup.obj.{key}")),
            )
            .await;
        }
    }
    Ok(())
}
