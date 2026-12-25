//! Asynchronous recycle-bin batch operations (v0.8 M9).
//!
//! Batch creation validates that every requested root is currently visible to
//! the actor, persists per-item rows, and enqueues one durable cleanup task.
//! Workers purge metadata in short transactions, then delete unreferenced
//! objects in S3 DeleteObjects batches. Restore batches reuse existing
//! per-root restore logic and record per-item outcomes.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use cloudfile_storage::S3Storage;

use crate::{
    audit::{self, AuditEntry},
    task::{self, NewTask},
    trash::{self, TrashError, TrashSettings},
};

const MAX_BATCH_ITEMS: usize = 200;

#[derive(Debug)]
pub enum TrashBatchError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
}

impl From<sqlx::Error> for TrashBatchError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<TrashError> for TrashBatchError {
    fn from(error: TrashError) -> Self {
        match error {
            TrashError::Database(error) => Self::Database(error),
            TrashError::Validation(message) => Self::Validation(message),
            TrashError::NotFound => Self::NotFound,
            TrashError::Forbidden => Self::Forbidden,
            TrashError::Conflict(message) => Self::Conflict(message),
        }
    }
}

impl std::fmt::Display for TrashBatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for TrashBatchError {}

#[derive(Debug, Clone, FromRow)]
pub struct TrashBatch {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub actor_id: Uuid,
    pub kind: String,
    pub status: String,
    pub total: i32,
    pub processed: i32,
    pub succeeded: i32,
    pub failed: i32,
    pub released_bytes: i64,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct TrashBatchItem {
    pub batch_id: Uuid,
    pub tenant_id: Uuid,
    pub position: i32,
    pub node_type: String,
    pub node_id: Uuid,
    pub status: String,
    pub error: Option<String>,
    pub released_bytes: i64,
    pub updated_at: DateTime<Utc>,
}

const BATCH_COLUMNS: &str = "id, tenant_id, actor_id, kind, status, total, processed, succeeded, \
     failed, released_bytes, error, created_at, updated_at, started_at, finished_at";

const ITEM_COLUMNS: &str = "batch_id, tenant_id, position, node_type, node_id, status, error, \
     released_bytes, updated_at";

fn validate_node_type(value: &str) -> Result<(), TrashBatchError> {
    if matches!(value, "file" | "folder") {
        Ok(())
    } else {
        Err(TrashBatchError::Validation(format!(
            "node type must be file or folder, got {value}"
        )))
    }
}

/// Create a batch and enqueue its worker task. `clear` accepts all visible
/// roots (no fixed 200-item cap); explicit purge/restore batches are capped.
pub async fn create_batch(
    pool: &PgPool,
    actor_id: Uuid,
    kind: &str,
    entries: Vec<(String, Uuid)>,
) -> Result<(TrashBatch, Vec<TrashBatchItem>), TrashBatchError> {
    if !matches!(kind, "purge" | "restore" | "clear") {
        return Err(TrashBatchError::Validation(format!(
            "batch kind must be purge, restore or clear, got {kind}"
        )));
    }
    if kind != "clear" && entries.is_empty() {
        return Err(TrashBatchError::Validation(
            "at least one recycle-bin entry is required".to_owned(),
        ));
    }
    if entries.len() > MAX_BATCH_ITEMS && kind != "clear" {
        return Err(TrashBatchError::Validation(format!(
            "at most {MAX_BATCH_ITEMS} entries are allowed per batch"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut deduped = Vec::new();
    for (node_type, node_id) in entries {
        validate_node_type(&node_type)?;
        if seen.insert((node_type.clone(), node_id)) {
            deduped.push((node_type, node_id));
        }
    }

    let tenant_id: Option<Uuid> =
        sqlx::query_scalar("SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active'")
            .bind(actor_id)
            .fetch_optional(pool)
            .await?;
    let tenant_id = tenant_id.ok_or(TrashBatchError::Forbidden)?;

    // Every explicit item must currently be a visible recycle-bin root.
    let roots = trash::list_trash(pool, actor_id, TrashSettings::from_env().retention_days).await?;
    let visible: BTreeSet<(String, Uuid)> = roots
        .into_iter()
        .map(|entry| (entry.node_type, entry.node_id))
        .collect();
    for (node_type, node_id) in &deduped {
        if !visible.contains(&(node_type.clone(), *node_id)) {
            return Err(TrashBatchError::NotFound);
        }
    }

    let batch_id = Uuid::now_v7();
    let mut tx = pool.begin().await?;
    let empty_clear = kind == "clear" && deduped.is_empty();
    let status = if empty_clear { "succeeded" } else { "pending" };
    let batch = sqlx::query_as::<_, TrashBatch>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO trash_batch \
         (id, tenant_id, actor_id, kind, status, total, finished_at) \
         VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $5 = 'succeeded' THEN now() ELSE NULL END) \
         RETURNING {BATCH_COLUMNS}"
    )))
    .bind(batch_id)
    .bind(tenant_id)
    .bind(actor_id)
    .bind(kind)
    .bind(status)
    .bind(i32::try_from(deduped.len()).unwrap_or(i32::MAX))
    .fetch_one(&mut *tx)
    .await?;
    let mut items = Vec::with_capacity(deduped.len());
    for (position, (node_type, node_id)) in deduped.iter().enumerate() {
        let item = sqlx::query_as::<_, TrashBatchItem>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO trash_batch_item \
             (batch_id, tenant_id, position, node_type, node_id) \
             VALUES ($1, $2, $3, $4, $5) \
             RETURNING {ITEM_COLUMNS}"
        )))
        .bind(batch_id)
        .bind(tenant_id)
        .bind(i32::try_from(position).unwrap_or(i32::MAX))
        .bind(node_type)
        .bind(node_id)
        .fetch_one(&mut *tx)
        .await?;
        items.push(item);
    }
    if !empty_clear {
        let task_kind = if kind == "restore" {
            "trash.restore_batch"
        } else {
            "trash.purge_batch"
        };
        task::enqueue(
            &mut *tx,
            NewTask::new(task_kind, json!({ "batchId": batch_id }))
                .queue("cleanup")
                .reference("trash_batch", batch_id)
                .idempotency_key(format!("trash.batch.{batch_id}")),
        )
        .await?;
    }
    audit::record(
        &mut tx,
        &AuditEntry::new("trash.batch_created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("trash_batch", batch_id)
            .metadata(json!({ "kind": kind, "total": deduped.len() })),
    )
    .await?;
    tx.commit().await?;
    Ok((batch, items))
}

pub async fn get_batch_detail(
    pool: &PgPool,
    actor_id: Uuid,
    batch_id: Uuid,
) -> Result<(TrashBatch, Vec<TrashBatchItem>), TrashBatchError> {
    let batch = sqlx::query_as::<_, TrashBatch>(sqlx::AssertSqlSafe(format!(
        "SELECT {BATCH_COLUMNS} FROM trash_batch WHERE id = $1"
    )))
    .bind(batch_id)
    .fetch_optional(pool)
    .await?
    .ok_or(TrashBatchError::NotFound)?;
    if batch.actor_id != actor_id {
        let is_admin: Option<bool> = sqlx::query_scalar(
            "SELECT is_platform_admin FROM app_user WHERE id = $1 AND status = 'active'",
        )
        .bind(actor_id)
        .fetch_optional(pool)
        .await?;
        if is_admin != Some(true) {
            return Err(TrashBatchError::NotFound);
        }
    }
    let items = sqlx::query_as::<_, TrashBatchItem>(sqlx::AssertSqlSafe(format!(
        "SELECT {ITEM_COLUMNS} FROM trash_batch_item WHERE batch_id = $1 ORDER BY position"
    )))
    .bind(batch_id)
    .fetch_all(pool)
    .await?;
    Ok((batch, items))
}

/// Worker entry point for both purge/clear and restore batches. Re-entrant:
/// terminal batches are a no-op and already-succeeded items are skipped.
pub async fn execute_batch(
    pool: &PgPool,
    storage: &S3Storage,
    batch_id: Uuid,
) -> Result<(), TrashBatchError> {
    let Some(batch) = sqlx::query_as::<_, TrashBatch>(sqlx::AssertSqlSafe(format!(
        "SELECT {BATCH_COLUMNS} FROM trash_batch WHERE id = $1"
    )))
    .bind(batch_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    if matches!(
        batch.status.as_str(),
        "succeeded" | "failed" | "partial" | "cancelled"
    ) {
        return Ok(());
    }
    sqlx::query(
        "UPDATE trash_batch SET status = 'running', started_at = COALESCE(started_at, now()), \
         updated_at = now() WHERE id = $1",
    )
    .bind(batch_id)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE trash_batch_item SET status = 'running', updated_at = now() \
         WHERE batch_id = $1 AND status IN ('pending', 'running')",
    )
    .bind(batch_id)
    .execute(pool)
    .await?;

    let items = sqlx::query_as::<_, TrashBatchItem>(sqlx::AssertSqlSafe(format!(
        "SELECT {ITEM_COLUMNS} FROM trash_batch_item \
         WHERE batch_id = $1 AND status NOT IN ('succeeded', 'failed', 'skipped') \
         ORDER BY position"
    )))
    .bind(batch_id)
    .fetch_all(pool)
    .await?;

    let mut objects: Vec<(String, String)> = Vec::new();
    let mut object_cleanup_error: Option<String> = None;
    for item in items {
        let result: Result<i64, String> = match batch.kind.as_str() {
            "restore" => {
                let outcome = match item.node_type.as_str() {
                    "file" => trash::restore_file(pool, batch.actor_id, item.node_id).await,
                    "folder" => trash::restore_folder(pool, batch.actor_id, item.node_id).await,
                    other => Err(TrashError::Validation(format!(
                        "unsupported node type: {other}"
                    ))),
                };
                outcome.map(|()| 0_i64).map_err(|error| error.to_string())
            }
            "purge" | "clear" => {
                match trash::purge_root_for_worker(pool, &item.node_type, item.node_id).await {
                    Ok(Some(report)) => {
                        objects.extend(report.objects);
                        Ok(report.released_bytes)
                    }
                    Ok(None) => Ok(0_i64),
                    Err(error) => Err(error.to_string()),
                }
            }
            other => Err(format!("unsupported batch kind: {other}")),
        };
        match result {
            Ok(released_bytes) => {
                let mut tx = pool.begin().await?;
                sqlx::query(
                    "UPDATE trash_batch_item \
                     SET status = 'succeeded', error = NULL, released_bytes = $3, updated_at = now() \
                     WHERE batch_id = $1 AND position = $2",
                )
                .bind(batch_id)
                .bind(item.position)
                .bind(released_bytes)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE trash_batch \
                     SET processed = processed + 1, succeeded = succeeded + 1, \
                         released_bytes = released_bytes + $2, updated_at = now() \
                     WHERE id = $1",
                )
                .bind(batch_id)
                .bind(released_bytes)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
            }
            Err(message) => {
                let mut tx = pool.begin().await?;
                sqlx::query(
                    "UPDATE trash_batch_item \
                     SET status = 'failed', error = $3, updated_at = now() \
                     WHERE batch_id = $1 AND position = $2",
                )
                .bind(batch_id)
                .bind(item.position)
                .bind(message.chars().take(1000).collect::<String>())
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE trash_batch \
                     SET processed = processed + 1, failed = failed + 1, updated_at = now() \
                     WHERE id = $1",
                )
                .bind(batch_id)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
            }
        }
    }

    // Delete unreferenced objects in S3 batches outside any DB transaction.
    if !objects.is_empty() {
        let mut keys = Vec::new();
        for (bucket, key) in objects {
            if bucket == storage.bucket() {
                keys.push(key);
            } else {
                tracing::warn!(bucket = %bucket, key = %key, "skipping object in a different bucket");
            }
        }
        if !keys.is_empty() {
            match storage.delete_objects(&keys).await {
                Ok(result) => {
                    if !result.failed.is_empty() {
                        let mut messages = Vec::new();
                        for (key, message) in result.failed {
                            messages.push(format!("{key}: {message}"));
                            let _ = task::enqueue(
                                pool,
                                NewTask::new(
                                    "file.cleanup",
                                    json!({
                                        "bucket": storage.bucket(),
                                        "objectKey": key,
                                    }),
                                )
                                .queue("cleanup")
                                .idempotency_key(format!("file.cleanup.obj.{key}")),
                            )
                            .await;
                        }
                        object_cleanup_error = Some(messages.join("; "));
                    }
                }
                Err(error) => {
                    for key in &keys {
                        let _ = task::enqueue(
                            pool,
                            NewTask::new(
                                "file.cleanup",
                                json!({
                                    "bucket": storage.bucket(),
                                    "objectKey": key,
                                }),
                            )
                            .queue("cleanup")
                            .idempotency_key(format!("file.cleanup.obj.{key}")),
                        )
                        .await;
                    }
                    object_cleanup_error = Some(format!("batch object deletion failed: {error}"));
                }
            }
        }
    }

    let final_batch = sqlx::query_as::<_, TrashBatch>(sqlx::AssertSqlSafe(format!(
        "SELECT {BATCH_COLUMNS} FROM trash_batch WHERE id = $1"
    )))
    .bind(batch_id)
    .fetch_one(pool)
    .await?;
    let status = if final_batch.failed == 0 && object_cleanup_error.is_none() {
        "succeeded"
    } else if final_batch.succeeded == 0 && final_batch.failed > 0 {
        "failed"
    } else {
        "partial"
    };
    sqlx::query(
        "UPDATE trash_batch \
         SET status = $2, error = $3, updated_at = now(), finished_at = now() \
         WHERE id = $1",
    )
    .bind(batch_id)
    .bind(status)
    .bind(object_cleanup_error)
    .execute(pool)
    .await?;
    let mut audit_conn = pool.acquire().await?;
    audit::record(
        &mut audit_conn,
        &AuditEntry::new("trash.batch_completed")
            .tenant(final_batch.tenant_id)
            .actor(final_batch.actor_id)
            .target("trash_batch", batch_id)
            .metadata(json!({
                "kind": final_batch.kind,
                "status": status,
                "total": final_batch.total,
                "succeeded": final_batch.succeeded,
                "failed": final_batch.failed,
                "releasedBytes": final_batch.released_bytes,
            })),
    )
    .await?;
    Ok(())
}
