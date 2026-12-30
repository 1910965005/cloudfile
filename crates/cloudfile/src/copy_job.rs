//! Asynchronous folder copy jobs (v0.8 M9).
//!
//! A job reserves target-space quota up front, builds the copied tree under a
//! hidden staging folder (`folder.staging_job_id`), then atomically renames
//! the staging root to the final target name and emits sync/audit events.
//! Failures/cancellations hard-delete the staging tree, release quota and
//! delete copied objects in batches.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use cloudfile_storage::{S3Storage, StorageError};

use crate::{
    audit::{self, AuditEntry},
    metadata::{self, MetadataError, NodeRef},
    spaces::{self, SpaceError, SpaceRole},
    sync::{self, SyncError},
    tags,
    task::{self, NewTask},
};

#[derive(Debug)]
pub enum CopyJobError {
    Database(sqlx::Error),
    Storage(StorageError),
    Metadata(MetadataError),
    Space(SpaceError),
    Sync(SyncError),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
    QuotaExceeded(String),
    Cancelled,
}

impl From<sqlx::Error> for CopyJobError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<StorageError> for CopyJobError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<MetadataError> for CopyJobError {
    fn from(error: MetadataError) -> Self {
        match error {
            MetadataError::Database(error) => Self::Database(error),
            MetadataError::Validation(message) => Self::Validation(message),
            MetadataError::NotFound => Self::NotFound,
            MetadataError::Forbidden => Self::Forbidden,
            MetadataError::Conflict(message) => Self::Conflict(message),
        }
    }
}

impl From<SpaceError> for CopyJobError {
    fn from(error: SpaceError) -> Self {
        match error {
            SpaceError::Database(error) => Self::Database(error),
            SpaceError::Validation(message) => Self::Validation(message),
            SpaceError::NotFound => Self::NotFound,
            SpaceError::Forbidden => Self::Forbidden,
            SpaceError::Conflict(message) => Self::Conflict(message),
        }
    }
}

impl From<SyncError> for CopyJobError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Database(error) => Self::Database(error),
            SyncError::Metadata(error) => Self::from(error),
            SyncError::Space(error) => Self::from(error),
            SyncError::Validation(message) => Self::Validation(message),
            SyncError::InvalidCursor | SyncError::InvalidPageToken | SyncError::ResetRequired => {
                Self::Validation("sync protocol error during copy".to_owned())
            }
        }
    }
}

impl std::fmt::Display for CopyJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Storage(error) => write!(f, "storage error: {error}"),
            Self::Metadata(error) => write!(f, "metadata error: {error}"),
            Self::Space(error) => write!(f, "space error: {error}"),
            Self::Sync(error) => write!(f, "sync error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
            Self::QuotaExceeded(message) => f.write_str(message),
            Self::Cancelled => f.write_str("copy job was cancelled"),
        }
    }
}

impl std::error::Error for CopyJobError {}

#[derive(Debug, Clone, FromRow)]
pub struct CopyJob {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub target_space_id: Uuid,
    pub source_node_id: Uuid,
    pub target_parent_id: Option<Uuid>,
    pub target_name: String,
    pub conflict_policy: String,
    pub staging_node_id: Option<Uuid>,
    pub target_node_id: Option<Uuid>,
    pub status: String,
    pub total_files: i64,
    pub total_bytes: i64,
    pub copied_files: i64,
    pub copied_bytes: i64,
    pub quota_reserved_bytes: i64,
    pub error: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

const JOB_COLUMNS: &str = "id, tenant_id, space_id, target_space_id, source_node_id, \
    target_parent_id, target_name, conflict_policy, staging_node_id, target_node_id, status, \
    total_files, total_bytes, copied_files, copied_bytes, quota_reserved_bytes, error, \
    created_by, created_at, updated_at, started_at, finished_at";

#[derive(Debug, Clone)]
pub struct CreateCopyJobInput {
    pub target_space_id: Option<Uuid>,
    pub target_parent_id: Option<Uuid>,
    pub name: Option<String>,
    pub conflict_policy: Option<String>,
}

async fn name_exists(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    exclude_id: Option<Uuid>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE tenant_id = $1 AND space_id = $2 AND parent_id IS NOT DISTINCT FROM $3::uuid \
           AND lower(name) = lower($4) AND deleted_at IS NULL \
           AND ($5::uuid IS NULL OR id <> $5))",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .bind(exclude_id)
    .fetch_one(&mut *conn)
    .await
}

async fn unique_rename_name(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    base: &str,
) -> Result<String, CopyJobError> {
    for index in 1..=10_000_i64 {
        let suffix = format!(" ({index})");
        let max_base = 255usize.saturating_sub(suffix.chars().count());
        let truncated: String = base.chars().take(max_base).collect();
        let candidate = format!("{}{suffix}", truncated.trim_end());
        if !name_exists(conn, tenant_id, space_id, parent_id, &candidate, None).await? {
            return Ok(candidate);
        }
    }
    Err(CopyJobError::Conflict(
        "could not generate a unique target name".to_owned(),
    ))
}

async fn source_stats(
    pool: &PgPool,
    tenant_id: Uuid,
    source_node_id: Uuid,
) -> Result<(i64, i64), CopyJobError> {
    let (files, bytes): (i64, i64) = sqlx::query_as(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM node \
             WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL \
             UNION ALL \
             SELECT f.id FROM node f JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 AND f.kind = 'folder' AND f.deleted_at IS NULL \
         ) \
         SELECT (SELECT count(*) FROM node f \
                 WHERE f.tenant_id = $2 AND f.kind = 'file' AND f.deleted_at IS NULL \
                   AND f.parent_id IN (SELECT id FROM sub))::bigint, \
                COALESCE((SELECT SUM(COALESCE(f.size_bytes, 0)) FROM node f \
                 WHERE f.tenant_id = $2 AND f.kind = 'file' AND f.deleted_at IS NULL \
                   AND f.parent_id IN (SELECT id FROM sub)), 0)::bigint",
    )
    .bind(source_node_id)
    .bind(tenant_id)
    .fetch_one(pool)
    .await?;
    Ok((files, bytes))
}

pub async fn create_copy_job(
    pool: &PgPool,
    actor_id: Uuid,
    source_node_id: Uuid,
    input: CreateCopyJobInput,
    max_files: i64,
    default_space_quota_bytes: i64,
) -> Result<CopyJob, CopyJobError> {
    let policy = input
        .conflict_policy
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("fail");
    if !matches!(policy, "fail" | "rename") {
        return Err(CopyJobError::Validation(
            "conflictPolicy must be fail or rename".to_owned(),
        ));
    }
    let source = metadata::get_folder(pool, actor_id, source_node_id).await?;
    let source_role = metadata::effective_role(pool, actor_id, NodeRef::Folder(source.id)).await?;
    if source_role < SpaceRole::Viewer {
        return Err(CopyJobError::Forbidden);
    }
    let target_space_id = input.target_space_id.unwrap_or(source.space_id);
    let (target_space, target_space_role) =
        spaces::get_space(pool, actor_id, target_space_id).await?;
    if target_space.tenant_id != source.tenant_id {
        return Err(CopyJobError::NotFound);
    }
    if let Some(parent_id) = input.target_parent_id {
        let parent_role =
            metadata::effective_role(pool, actor_id, NodeRef::Folder(parent_id)).await?;
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM node \
             WHERE id = $1 AND tenant_id = $2 AND space_id = $3 AND kind = 'folder' \
               AND deleted_at IS NULL AND staging_job_id IS NULL)",
        )
        .bind(parent_id)
        .bind(source.tenant_id)
        .bind(target_space_id)
        .fetch_one(pool)
        .await?;
        if !valid {
            return Err(CopyJobError::NotFound);
        }
        if parent_role < SpaceRole::Editor {
            return Err(CopyJobError::Forbidden);
        }
    } else if target_space_role < SpaceRole::Editor {
        return Err(CopyJobError::Forbidden);
    }

    let requested_name = match input.name {
        Some(name) if !name.trim().is_empty() => name,
        _ => source.name.clone(),
    };
    let base_name = metadata::validate_name(&requested_name)?;
    let target_name = {
        let mut conn = pool.acquire().await?;
        if name_exists(
            &mut conn,
            source.tenant_id,
            target_space_id,
            input.target_parent_id,
            &base_name,
            None,
        )
        .await?
        {
            if policy == "fail" {
                return Err(CopyJobError::Conflict(
                    "a folder or file with that name already exists in the target location"
                        .to_owned(),
                ));
            }
            unique_rename_name(
                &mut conn,
                source.tenant_id,
                target_space_id,
                input.target_parent_id,
                &base_name,
            )
            .await?
        } else {
            base_name
        }
    };

    let (total_files, total_bytes) = source_stats(pool, source.tenant_id, source.id).await?;
    if total_files > max_files {
        return Err(CopyJobError::Validation(format!(
            "folder contains {total_files} files, exceeding the copy limit of {max_files}"
        )));
    }
    let default_quota = default_space_quota_bytes.max(1);
    let job_id = Uuid::now_v7();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes) \
         VALUES ($1, $2, $3) ON CONFLICT (space_id) DO NOTHING",
    )
    .bind(target_space_id)
    .bind(source.tenant_id)
    .bind(default_quota)
    .execute(&mut *tx)
    .await?;
    let (quota_bytes, used_bytes, reserved_bytes): (i64, i64, i64) = sqlx::query_as(
        "SELECT quota_bytes, used_bytes, reserved_bytes FROM space_quota \
         WHERE space_id = $1 FOR UPDATE",
    )
    .bind(target_space_id)
    .fetch_one(&mut *tx)
    .await?;
    let projected = i128::from(used_bytes) + i128::from(reserved_bytes) + i128::from(total_bytes);
    if projected > i128::from(quota_bytes) {
        return Err(CopyJobError::QuotaExceeded(format!(
            "space quota exceeded: {total_bytes} bytes requested, {} bytes available",
            (i128::from(quota_bytes) - i128::from(used_bytes) - i128::from(reserved_bytes)).max(0)
        )));
    }
    sqlx::query(
        "UPDATE space_quota SET reserved_bytes = reserved_bytes + $2, updated_at = now() \
         WHERE space_id = $1",
    )
    .bind(target_space_id)
    .bind(total_bytes)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO quota_ledger \
         (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
         VALUES ($1, $2, $3, NULL, 'reserve', $4)",
    )
    .bind(Uuid::now_v7())
    .bind(source.tenant_id)
    .bind(target_space_id)
    .bind(total_bytes)
    .execute(&mut *tx)
    .await?;
    let job = sqlx::query_as::<_, CopyJob>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO copy_job \
         (id, tenant_id, space_id, target_space_id, source_node_id, target_parent_id, \
          target_name, conflict_policy, status, total_files, total_bytes, \
          quota_reserved_bytes, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'pending', $9, $10, $10, $11) \
         RETURNING {JOB_COLUMNS}"
    )))
    .bind(job_id)
    .bind(source.tenant_id)
    .bind(source.space_id)
    .bind(target_space_id)
    .bind(source.id)
    .bind(input.target_parent_id)
    .bind(&target_name)
    .bind(policy)
    .bind(total_files)
    .bind(total_bytes)
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await?;
    task::enqueue(
        &mut *tx,
        NewTask::new("copy.tree", json!({ "jobId": job_id }))
            .queue("copy")
            .reference("copy_job", job_id)
            .idempotency_key(format!("copy.job.{job_id}")),
    )
    .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("folder.copy_requested")
            .tenant(source.tenant_id)
            .actor(actor_id)
            .target("folder", source.id)
            .metadata(json!({
                "jobId": job_id,
                "targetSpaceId": target_space_id,
                "targetParentId": input.target_parent_id,
                "targetName": target_name,
                "totalFiles": total_files,
                "totalBytes": total_bytes,
                "conflictPolicy": policy,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(job)
}

pub async fn get_copy_job(
    pool: &PgPool,
    actor_id: Uuid,
    job_id: Uuid,
) -> Result<CopyJob, CopyJobError> {
    let job = sqlx::query_as::<_, CopyJob>(sqlx::AssertSqlSafe(format!(
        "SELECT {JOB_COLUMNS} FROM copy_job WHERE id = $1"
    )))
    .bind(job_id)
    .fetch_optional(pool)
    .await?
    .ok_or(CopyJobError::NotFound)?;
    if job.created_by == Some(actor_id) {
        return Ok(job);
    }
    let is_admin: Option<bool> = sqlx::query_scalar(
        "SELECT is_platform_admin FROM app_user WHERE id = $1 AND status = 'active'",
    )
    .bind(actor_id)
    .fetch_optional(pool)
    .await?;
    if is_admin == Some(true) {
        Ok(job)
    } else {
        Err(CopyJobError::NotFound)
    }
}

pub async fn cancel_copy_job(
    pool: &PgPool,
    actor_id: Uuid,
    job_id: Uuid,
) -> Result<CopyJob, CopyJobError> {
    let job = get_copy_job(pool, actor_id, job_id).await?;
    if matches!(job.status.as_str(), "succeeded" | "failed") {
        return Err(CopyJobError::Conflict(format!(
            "copy job is already {}",
            job.status
        )));
    }
    if job.status == "cancelled" {
        return Ok(job);
    }
    let updated = sqlx::query_as::<_, CopyJob>(sqlx::AssertSqlSafe(format!(
        "UPDATE copy_job SET status = 'cancelled', updated_at = now() \
         WHERE id = $1 AND status IN ('pending', 'running', 'cleaning') \
         RETURNING {JOB_COLUMNS}"
    )))
    .bind(job_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CopyJobError::Conflict("copy job can no longer be cancelled".to_owned()))?;
    let mut audit_conn = pool.acquire().await?;
    audit::record(
        &mut audit_conn,
        &AuditEntry::new("folder.copy_cancelled")
            .tenant(job.tenant_id)
            .actor(actor_id)
            .target("copy_job", job_id),
    )
    .await?;
    Ok(updated)
}

type SourceBlobRow = (
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
);

#[derive(FromRow)]
struct SourceFileRow {
    id: Uuid,
    name: String,
    size_bytes: i64,
    content_type: Option<String>,
    blob_id: Option<Uuid>,
}

async fn insert_folder(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    parent_id: Uuid,
    name: &str,
    created_by: Option<Uuid>,
) -> Result<Uuid, CopyJobError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, created_by) \
         VALUES ($1, $2, $3, $4, 'folder', $5, $6)",
    )
    .bind(id)
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .bind(created_by)
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

async fn copy_one_file(
    pool: &PgPool,
    storage: &S3Storage,
    job: &CopyJob,
    source_file: &SourceFileRow,
    dest_parent_id: Uuid,
) -> Result<(), CopyJobError> {
    let blob = match source_file.blob_id {
        Some(blob_id) => {
            let row: Option<SourceBlobRow> = sqlx::query_as(
                "SELECT bucket, object_key, size_bytes, checksum_algorithm, checksum_value, \
                            content_type, status FROM blob \
                     WHERE id = $1 AND tenant_id = $2",
            )
            .bind(blob_id)
            .bind(job.tenant_id)
            .fetch_optional(pool)
            .await?;
            let Some((
                bucket,
                object_key,
                size_bytes,
                checksum_algorithm,
                checksum_value,
                content_type,
                status,
            )) = row
            else {
                return Err(CopyJobError::NotFound);
            };
            if status != "committed" || size_bytes != source_file.size_bytes {
                return Err(CopyJobError::Conflict(
                    "source file content is not committed or size mismatch".to_owned(),
                ));
            }
            if bucket != storage.bucket() {
                return Err(CopyJobError::Validation(
                    "source blob is stored in a different bucket".to_owned(),
                ));
            }
            Some((object_key, checksum_algorithm, checksum_value, content_type))
        }
        None => {
            if source_file.size_bytes != 0 {
                return Err(CopyJobError::Conflict(
                    "source file has no stored content".to_owned(),
                ));
            }
            None
        }
    };

    let mut new_blob_id: Option<Uuid> = None;
    let mut new_key: Option<String> = None;
    if let Some((source_key, ..)) = &blob {
        let blob_id = Uuid::now_v7();
        let key = format!("blobs/{blob_id}");
        let expected_size = u64::try_from(source_file.size_bytes).ok();
        storage
            .copy_object_with_fallback(source_key, &key, expected_size)
            .await
            .map_err(|error| match error {
                StorageError::InvalidResponse(message)
                    if message.contains("source object length") =>
                {
                    CopyJobError::Conflict(
                        "source object size does not match file metadata".to_owned(),
                    )
                }
                other => CopyJobError::Storage(other),
            })?;
        new_blob_id = Some(blob_id);
        new_key = Some(key);
    }

    let result: Result<(), CopyJobError> = async {
        let mut tx = pool.begin().await?;
        if let Some(blob_id) = new_blob_id {
            let (_, checksum_algorithm, checksum_value, blob_content_type) =
                blob.as_ref().expect("blob metadata");
            sqlx::query(
                "INSERT INTO blob \
                 (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
                  checksum_value, content_type, status, created_by) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'committed', $9)",
            )
            .bind(blob_id)
            .bind(job.tenant_id)
            .bind(storage.bucket())
            .bind(new_key.as_deref().unwrap_or_default())
            .bind(source_file.size_bytes)
            .bind(checksum_algorithm.as_deref())
            .bind(checksum_value.as_deref())
            .bind(blob_content_type.as_deref())
            .bind(job.created_by)
            .execute(&mut *tx)
            .await?;
        }
        let file_id = Uuid::now_v7();
        let version_id = Uuid::now_v7();
        let (checksum_algorithm, checksum_value) = match &blob {
            Some((_, algorithm, value, _)) => (algorithm.clone(), value.clone()),
            None => (None, None),
        };
        let file = sqlx::query_as::<_, metadata::File>(
            "INSERT INTO node \
             (id, tenant_id, space_id, parent_id, kind, name, size_bytes, content_type, blob_id, created_by) \
             VALUES ($1, $2, $3, $4, 'file', $5, $6, $7, $8, $9) \
             RETURNING id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                       content_type, blob_id, created_by, created_at, updated_at",
        )
        .bind(file_id)
        .bind(job.tenant_id)
        .bind(job.target_space_id)
        .bind(dest_parent_id)
        .bind(&source_file.name)
        .bind(source_file.size_bytes)
        .bind(source_file.content_type.as_deref())
        .bind(new_blob_id)
        .bind(job.created_by)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO file_version \
             (id, tenant_id, node_id, version_no, blob_id, size_bytes, content_type, \
              checksum_algorithm, checksum_value, created_by, created_at, source) \
             VALUES ($1, $2, $3, 1, $4, $5, $6, $7, $8, $9, $10, 'import')",
        )
        .bind(version_id)
        .bind(job.tenant_id)
        .bind(file_id)
        .bind(new_blob_id)
        .bind(source_file.size_bytes)
        .bind(source_file.content_type.as_deref())
        .bind(checksum_algorithm.as_deref())
        .bind(checksum_value.as_deref())
        .bind(job.created_by)
        .bind(file.created_at)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE node SET current_version_id = $2, current_version_no = 1 \
             WHERE id = $1 AND kind = 'file'",
        )
        .bind(file_id)
        .bind(version_id)
        .execute(&mut *tx)
        .await?;
        if source_file.size_bytes > 0 {
            sqlx::query(
                "UPDATE space_quota \
                 SET reserved_bytes = GREATEST(0, reserved_bytes - $2), \
                     used_bytes = used_bytes + $2, updated_at = now() \
                 WHERE space_id = $1",
            )
            .bind(job.target_space_id)
            .bind(source_file.size_bytes)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO quota_ledger \
                 (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
                 VALUES ($1, $2, $3, NULL, 'settle', $4)",
            )
            .bind(Uuid::now_v7())
            .bind(job.tenant_id)
            .bind(job.target_space_id)
            .bind(source_file.size_bytes)
            .execute(&mut *tx)
            .await?;
        }
        tags::copy_node_tags_conn(
            &mut tx,
            job.created_by,
            source_file.id,
            file.id,
            job.target_space_id,
        )
        .await?;
        sqlx::query(
            "UPDATE copy_job \
             SET quota_reserved_bytes = GREATEST(0, quota_reserved_bytes - $2), \
                 copied_files = copied_files + 1, copied_bytes = copied_bytes + $2, \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(job.id)
        .bind(source_file.size_bytes)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
    .await;
    if let Err(error) = result {
        if let Some(key) = &new_key {
            let _ = storage.delete_object(key).await;
        }
        return Err(error);
    }
    Ok(())
}

struct CopyTreeState<'a> {
    pool: &'a PgPool,
    storage: &'a S3Storage,
    job: &'a CopyJob,
}

async fn job_status(pool: &PgPool, job_id: Uuid) -> Result<String, CopyJobError> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM copy_job WHERE id = $1")
        .bind(job_id)
        .fetch_optional(pool)
        .await?;
    status.ok_or(CopyJobError::NotFound)
}

async fn copy_tree_recursive(
    state: &CopyTreeState<'_>,
    source_node_id: Uuid,
    dest_folder_id: Uuid,
) -> Result<(), CopyJobError> {
    if job_status(state.pool, state.job.id).await? != "running" {
        return Err(CopyJobError::Cancelled);
    }
    {
        let mut tx = state.pool.begin().await?;
        tags::copy_node_tags_conn(
            &mut tx,
            state.job.created_by,
            source_node_id,
            dest_folder_id,
            state.job.target_space_id,
        )
        .await?;
        tx.commit().await?;
    }
    let folders: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM node \
         WHERE tenant_id = $1 AND space_id = $2 AND parent_id = $3 AND kind = 'folder' \
           AND deleted_at IS NULL ORDER BY lower(name), id",
    )
    .bind(state.job.tenant_id)
    .bind(state.job.space_id)
    .bind(source_node_id)
    .fetch_all(state.pool)
    .await?;
    let files = sqlx::query_as::<_, SourceFileRow>(
        "SELECT id, name, COALESCE(size_bytes, 0) AS size_bytes, content_type, blob_id FROM node \
         WHERE tenant_id = $1 AND space_id = $2 AND parent_id = $3 AND kind = 'file' \
           AND deleted_at IS NULL ORDER BY lower(name), id",
    )
    .bind(state.job.tenant_id)
    .bind(state.job.space_id)
    .bind(source_node_id)
    .fetch_all(state.pool)
    .await?;
    for file in files {
        if job_status(state.pool, state.job.id).await? != "running" {
            return Err(CopyJobError::Cancelled);
        }
        copy_one_file(state.pool, state.storage, state.job, &file, dest_folder_id).await?;
    }
    for (source_child_id, name) in folders {
        if job_status(state.pool, state.job.id).await? != "running" {
            return Err(CopyJobError::Cancelled);
        }
        let dest_child_id = {
            let mut tx = state.pool.begin().await?;
            let id = insert_folder(
                &mut tx,
                state.job.tenant_id,
                state.job.target_space_id,
                dest_folder_id,
                &name,
                state.job.created_by,
            )
            .await?;
            tx.commit().await?;
            id
        };
        Box::pin(copy_tree_recursive(state, source_child_id, dest_child_id)).await?;
    }
    Ok(())
}

async fn enqueue_object_cleanup(pool: &PgPool, bucket: &str, key: &str) {
    let _ = task::enqueue(
        pool,
        NewTask::new(
            "file.cleanup",
            json!({ "bucket": bucket, "objectKey": key }),
        )
        .queue("cleanup")
        .idempotency_key(format!("file.cleanup.obj.{key}")),
    )
    .await;
}

/// Hard-delete staging nodes, release any remaining reserved/settled quota
/// and delete copied objects. Safe to call when no staging folder exists.
async fn cleanup_job(
    pool: &PgPool,
    storage: &S3Storage,
    job: &CopyJob,
) -> Result<(), CopyJobError> {
    let mut keys: Vec<String> = Vec::new();
    let mut tx = pool.begin().await?;
    // Re-lock the job row and use the latest counters. A copy worker mutates
    // copied_bytes/quota_reserved_bytes per file, so the in-memory job snapshot
    // taken before execution can be stale and must never drive quota release.
    let latest: Option<(Option<Uuid>, i64, i64)> = sqlx::query_as(
        "SELECT staging_node_id, copied_bytes, quota_reserved_bytes \
         FROM copy_job WHERE id = $1 FOR UPDATE",
    )
    .bind(job.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((staging_node_id, copied_bytes, reserved_bytes)) = latest else {
        tx.rollback().await?;
        return Ok(());
    };
    if let Some(staging_id) = staging_node_id {
        let folder_ids: Vec<Uuid> = sqlx::query_scalar(
            "WITH RECURSIVE sub AS ( \
                 SELECT id FROM node WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' \
                 UNION ALL \
                 SELECT f.id FROM node f JOIN sub ON f.parent_id = sub.id \
                 WHERE f.tenant_id = $2 AND f.kind = 'folder' \
             ) SELECT id FROM sub",
        )
        .bind(staging_id)
        .bind(job.tenant_id)
        .fetch_all(&mut *tx)
        .await?;
        if !folder_ids.is_empty() {
            let files: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
                "SELECT id, blob_id FROM node \
                 WHERE tenant_id = $1 AND kind = 'file' AND parent_id = ANY($2) FOR UPDATE",
            )
            .bind(job.tenant_id)
            .bind(&folder_ids)
            .fetch_all(&mut *tx)
            .await?;
            for (file_id, blob_id) in &files {
                sqlx::query("DELETE FROM node_grant WHERE node_id = $1")
                    .bind(file_id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM node WHERE id = $1 AND kind = 'file'")
                    .bind(file_id)
                    .execute(&mut *tx)
                    .await?;
                if let Some(blob_id) = blob_id {
                    let blob: Option<(String, String, String)> = sqlx::query_as(
                        "SELECT bucket, object_key, status FROM blob \
                         WHERE id = $1 AND tenant_id = $2 FOR UPDATE",
                    )
                    .bind(blob_id)
                    .bind(job.tenant_id)
                    .fetch_optional(&mut *tx)
                    .await?;
                    if let Some((bucket, key, status)) = blob
                        && status == "committed"
                    {
                        sqlx::query(
                            "UPDATE blob SET status = 'deleted', updated_at = now() WHERE id = $1",
                        )
                        .bind(blob_id)
                        .execute(&mut *tx)
                        .await?;
                        if bucket == storage.bucket() {
                            keys.push(key);
                        }
                    }
                }
            }
            sqlx::query("DELETE FROM node_grant WHERE node_id = ANY($1)")
                .bind(&folder_ids)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE node SET parent_id = NULL WHERE id = ANY($1) AND kind = 'folder'")
                .bind(&folder_ids)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM node WHERE id = ANY($1) AND kind = 'folder'")
                .bind(&folder_ids)
                .execute(&mut *tx)
                .await?;
        }
    }
    if copied_bytes > 0 || reserved_bytes > 0 {
        sqlx::query(
            "UPDATE space_quota \
             SET used_bytes = GREATEST(0, used_bytes - $2), \
                 reserved_bytes = GREATEST(0, reserved_bytes - $3), \
                 updated_at = now() \
             WHERE space_id = $1",
        )
        .bind(job.target_space_id)
        .bind(copied_bytes)
        .bind(reserved_bytes)
        .execute(&mut *tx)
        .await?;
        if copied_bytes > 0 {
            sqlx::query(
                "INSERT INTO quota_ledger \
                 (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
                 VALUES ($1, $2, $3, NULL, 'release', $4)",
            )
            .bind(Uuid::now_v7())
            .bind(job.tenant_id)
            .bind(job.target_space_id)
            .bind(-copied_bytes)
            .execute(&mut *tx)
            .await?;
        }
        if reserved_bytes > 0 {
            sqlx::query(
                "INSERT INTO quota_ledger \
                 (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
                 VALUES ($1, $2, $3, NULL, 'release', $4)",
            )
            .bind(Uuid::now_v7())
            .bind(job.tenant_id)
            .bind(job.target_space_id)
            .bind(-reserved_bytes)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query(
        "UPDATE copy_job \
         SET quota_reserved_bytes = 0, copied_files = 0, copied_bytes = 0, \
             staging_node_id = NULL, updated_at = now() \
         WHERE id = $1",
    )
    .bind(job.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if !keys.is_empty() {
        match storage.delete_objects(&keys).await {
            Ok(result) => {
                for (key, _message) in result.failed {
                    enqueue_object_cleanup(pool, storage.bucket(), &key).await;
                }
            }
            Err(error) => {
                tracing::warn!(job_id = %job.id, error = %error, "staged object batch delete failed");
                for key in &keys {
                    enqueue_object_cleanup(pool, storage.bucket(), key).await;
                }
            }
        }
    }
    Ok(())
}

async fn finalize_success(
    pool: &PgPool,
    job: &CopyJob,
    staging_id: Uuid,
) -> Result<CopyJob, CopyJobError> {
    let mut tx = pool.begin().await?;
    let mut target_name = job.target_name.clone();
    if name_exists(
        &mut tx,
        job.tenant_id,
        job.target_space_id,
        job.target_parent_id,
        &target_name,
        Some(staging_id),
    )
    .await?
    {
        if job.conflict_policy == "rename" {
            target_name = unique_rename_name(
                &mut tx,
                job.tenant_id,
                job.target_space_id,
                job.target_parent_id,
                &job.target_name,
            )
            .await?;
        } else {
            return Err(CopyJobError::Conflict(
                "target name became occupied while copy was running".to_owned(),
            ));
        }
    }
    let updated = sqlx::query(
        "UPDATE node SET name = $2, staging_job_id = NULL, updated_at = now() \
         WHERE id = $1 AND tenant_id = $3 AND kind = 'folder' AND staging_job_id = $4",
    )
    .bind(staging_id)
    .bind(&target_name)
    .bind(job.tenant_id)
    .bind(job.id)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(CopyJobError::Conflict(
            "staging folder is no longer available".to_owned(),
        ));
    }
    let folders = sqlx::query_as::<_, metadata::Folder>(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM node WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' \
             UNION ALL \
             SELECT f.id FROM node f JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 AND f.kind = 'folder' \
         ) \
         SELECT id, tenant_id, space_id, parent_id, name, created_by, created_at, updated_at \
         FROM node WHERE kind = 'folder' AND id IN (SELECT id FROM sub)",
    )
    .bind(staging_id)
    .bind(job.tenant_id)
    .fetch_all(&mut *tx)
    .await?;
    let files = sqlx::query_as::<_, metadata::File>(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM node WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' \
             UNION ALL \
             SELECT f.id FROM node f JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 AND f.kind = 'folder' \
         ) \
         SELECT f.id, f.tenant_id, f.space_id, f.parent_id, f.name, COALESCE(f.size_bytes, 0) AS size_bytes, \
                f.content_type, f.blob_id, f.created_by, f.created_at, f.updated_at \
         FROM node f WHERE f.tenant_id = $2 AND f.kind = 'file' \
           AND f.parent_id IN (SELECT id FROM sub)",
    )
    .bind(staging_id)
    .bind(job.tenant_id)
    .fetch_all(&mut *tx)
    .await?;
    for folder in &folders {
        sync::append_folder_upsert(&mut tx, job.tenant_id, folder).await?;
    }
    for file in &files {
        sync::append_file_upsert(&mut tx, job.tenant_id, file).await?;
    }
    let finished = sqlx::query_as::<_, CopyJob>(sqlx::AssertSqlSafe(format!(
        "UPDATE copy_job \
         SET status = 'succeeded', target_node_id = $2, target_name = $3, \
             quota_reserved_bytes = 0, error = NULL, updated_at = now(), finished_at = now() \
         WHERE id = $1 RETURNING {JOB_COLUMNS}"
    )))
    .bind(job.id)
    .bind(staging_id)
    .bind(&target_name)
    .fetch_one(&mut *tx)
    .await?;
    let mut entry = AuditEntry::new("folder.copied")
        .tenant(job.tenant_id)
        .target("folder", staging_id)
        .metadata(json!({
            "jobId": job.id,
            "sourceFolderId": job.source_node_id,
            "targetSpaceId": job.target_space_id,
            "targetParentId": job.target_parent_id,
            "targetName": target_name,
            "files": finished.copied_files,
            "bytes": finished.copied_bytes,
        }));
    if let Some(actor_id) = job.created_by {
        entry = entry.actor(actor_id);
    }
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(finished)
}

/// Execute a copy job from the durable `copy.tree` task. Work errors are
/// converted into a failed job with cleanup; only cleanup/database failures
/// bubble up for retry.
pub async fn execute_copy_job(
    pool: &PgPool,
    storage: &S3Storage,
    job_id: Uuid,
) -> Result<(), CopyJobError> {
    let Some(mut job) = sqlx::query_as::<_, CopyJob>(sqlx::AssertSqlSafe(format!(
        "SELECT {JOB_COLUMNS} FROM copy_job WHERE id = $1"
    )))
    .bind(job_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    if matches!(job.status.as_str(), "succeeded" | "failed") && job.finished_at.is_some() {
        return Ok(());
    }
    if job.status == "cancelled" {
        if job.finished_at.is_some() {
            return Ok(());
        }
        cleanup_job(pool, storage, &job).await?;
        sqlx::query(
            "UPDATE copy_job SET status = 'cancelled', updated_at = now(), finished_at = now() \
             WHERE id = $1",
        )
        .bind(job.id)
        .execute(pool)
        .await?;
        return Ok(());
    }
    if matches!(job.status.as_str(), "running" | "cleaning") {
        // Interrupted previous attempt: clean partial staging and fail terminally.
        cleanup_job(pool, storage, &job).await?;
        sqlx::query(
            "UPDATE copy_job SET status = 'failed', error = 'copy job interrupted and cleaned', \
             updated_at = now(), finished_at = now() WHERE id = $1",
        )
        .bind(job.id)
        .execute(pool)
        .await?;
        return Ok(());
    }

    job = sqlx::query_as::<_, CopyJob>(sqlx::AssertSqlSafe(format!(
        "UPDATE copy_job SET status = 'running', started_at = COALESCE(started_at, now()), \
         updated_at = now() WHERE id = $1 RETURNING {JOB_COLUMNS}"
    )))
    .bind(job.id)
    .fetch_one(pool)
    .await?;

    let staging_id = match job.staging_node_id {
        Some(id) => id,
        None => {
            let id = Uuid::now_v7();
            let staging_name = format!(".__copy_{}", job.id);
            let staging_id = {
                let mut tx = pool.begin().await?;
                sqlx::query(
                    "INSERT INTO node \
                     (id, tenant_id, space_id, parent_id, kind, name, created_by, staging_job_id) \
                     VALUES ($1, $2, $3, $4, 'folder', $5, $6, $7)",
                )
                .bind(id)
                .bind(job.tenant_id)
                .bind(job.target_space_id)
                .bind(job.target_parent_id)
                .bind(&staging_name)
                .bind(job.created_by)
                .bind(job.id)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE copy_job SET staging_node_id = $2, updated_at = now() WHERE id = $1",
                )
                .bind(job.id)
                .bind(id)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
                id
            };
            job.staging_node_id = Some(staging_id);
            staging_id
        }
    };

    let work_result: Result<CopyJob, CopyJobError> = async {
        // Validate source and target parent are still active.
        let source_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM node \
             WHERE id = $1 AND tenant_id = $2 AND space_id = $3 AND kind = 'folder' \
               AND deleted_at IS NULL AND staging_job_id IS NULL)",
        )
        .bind(job.source_node_id)
        .bind(job.tenant_id)
        .bind(job.space_id)
        .fetch_one(pool)
        .await?;
        if !source_ok {
            return Err(CopyJobError::NotFound);
        }
        if let Some(parent_id) = job.target_parent_id {
            let parent_ok: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM node \
                 WHERE id = $1 AND tenant_id = $2 AND space_id = $3 AND kind = 'folder' \
                   AND deleted_at IS NULL AND staging_job_id IS NULL)",
            )
            .bind(parent_id)
            .bind(job.tenant_id)
            .bind(job.target_space_id)
            .fetch_one(pool)
            .await?;
            if !parent_ok {
                return Err(CopyJobError::NotFound);
            }
        }
        let state = CopyTreeState {
            pool,
            storage,
            job: &job,
        };
        copy_tree_recursive(&state, job.source_node_id, staging_id).await?;
        finalize_success(pool, &job, staging_id).await
    }
    .await;

    match work_result {
        Ok(_) => Ok(()),
        Err(error) => {
            let current_status = job_status(pool, job.id)
                .await
                .unwrap_or_else(|_| "running".to_owned());
            let cancelled =
                current_status == "cancelled" || matches!(error, CopyJobError::Cancelled);
            if !cancelled {
                sqlx::query(
                    "UPDATE copy_job SET status = 'cleaning', error = $2, updated_at = now() \
                     WHERE id = $1",
                )
                .bind(job.id)
                .bind(error.to_string().chars().take(1000).collect::<String>())
                .execute(pool)
                .await?;
            }
            cleanup_job(pool, storage, &job).await?;
            let final_status = if cancelled { "cancelled" } else { "failed" };
            let error_text = if cancelled {
                None
            } else {
                Some(error.to_string().chars().take(1000).collect::<String>())
            };
            sqlx::query(
                "UPDATE copy_job SET status = $2, error = $3, updated_at = now(), \
                 finished_at = now() WHERE id = $1",
            )
            .bind(job.id)
            .bind(final_status)
            .bind(error_text)
            .execute(pool)
            .await?;
            let mut entry = AuditEntry::new(if cancelled {
                "folder.copy_cancelled"
            } else {
                "folder.copy_failed"
            })
            .tenant(job.tenant_id)
            .target("copy_job", job.id)
            .metadata(json!({
                "jobId": job.id,
                "status": final_status,
                "error": error.to_string(),
            }));
            if let Some(actor_id) = job.created_by {
                entry = entry.actor(actor_id);
            }
            let mut audit_conn = pool.acquire().await?;
            audit::record(&mut audit_conn, &entry).await?;
            Ok(())
        }
    }
}
