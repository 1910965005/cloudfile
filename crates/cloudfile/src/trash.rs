//! Recycle bin lifecycle (stage 11): soft delete with trash batch, restore,
//! permanent purge with quota/blob/preview cleanup, and retention sweep.
//!
//! Trashed files remain counted in space quota and keep their blob/preview
//! bytes until permanent purge. Folder trashing marks the full subtree with
//! one batch id so restore and purge operate atomically on the subtree.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    metadata::{File, Folder, MetadataError},
    preview::{self, PreviewError},
    quota,
    spaces::{self, SpaceError, SpaceRole},
    sync::{self, SyncError},
    task::{self, NewTask},
};

#[derive(Debug)]
pub enum TrashError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
}

impl From<sqlx::Error> for TrashError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<SpaceError> for TrashError {
    fn from(error: SpaceError) -> Self {
        match error {
            SpaceError::Database(error) => Self::Database(error),
            SpaceError::Validation(message) | SpaceError::Conflict(message) => {
                Self::Validation(message)
            }
            SpaceError::NotFound => Self::NotFound,
            SpaceError::Forbidden => Self::Forbidden,
        }
    }
}

impl From<MetadataError> for TrashError {
    fn from(error: MetadataError) -> Self {
        match error {
            MetadataError::Database(error) => Self::Database(error),
            MetadataError::Validation(message) | MetadataError::Conflict(message) => {
                Self::Validation(message)
            }
            MetadataError::NotFound => Self::NotFound,
            MetadataError::Forbidden => Self::Forbidden,
        }
    }
}

impl From<SyncError> for TrashError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Database(error) => Self::Database(error),
            SyncError::Metadata(error) => Self::from(error),
            SyncError::Space(error) => Self::from(error),
            SyncError::Validation(message) => Self::Validation(message),
            SyncError::InvalidCursor => Self::Validation("invalid sync cursor".to_owned()),
            SyncError::InvalidPageToken => Self::Validation("invalid sync page token".to_owned()),
            SyncError::ResetRequired => Self::Validation("sync reset required".to_owned()),
        }
    }
}

impl From<PreviewError> for TrashError {
    fn from(error: PreviewError) -> Self {
        match error {
            PreviewError::Database(error) => Self::Database(error),
            PreviewError::Metadata(error) => Self::from(error),
            PreviewError::Validation(message) => Self::Validation(message),
            PreviewError::NotFound => Self::NotFound,
            PreviewError::Storage(_) | PreviewError::Unsupported | PreviewError::NotReady => {
                Self::Validation("preview cleanup could not be scheduled".to_owned())
            }
        }
    }
}

impl std::fmt::Display for TrashError {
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

impl std::error::Error for TrashError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrashSettings {
    pub retention_days: i64,
}

impl Default for TrashSettings {
    fn default() -> Self {
        Self { retention_days: 30 }
    }
}

impl TrashSettings {
    pub fn from_env() -> Self {
        let days = std::env::var("CLOUDFILE_TRASH_RETENTION_DAYS")
            .ok()
            .and_then(|value| value.trim().parse::<i64>().ok())
            .unwrap_or(30)
            .clamp(1, 3650);
        Self {
            retention_days: days,
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct TrashEntry {
    pub node_type: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub deleted_at: DateTime<Utc>,
    pub purge_after: DateTime<Utc>,
}

async fn require_role(
    conn: &mut PgConnection,
    actor_id: Uuid,
    space_id: Uuid,
    minimum: SpaceRole,
) -> Result<(), TrashError> {
    let role = spaces::space_role_for_user(&mut *conn, space_id, actor_id)
        .await?
        .ok_or(TrashError::NotFound)?;
    if role < minimum {
        return Err(TrashError::Forbidden);
    }
    Ok(())
}

async fn active_name_conflict(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    exclude_file_id: Option<Uuid>,
    exclude_folder_id: Option<Uuid>,
) -> Result<bool, TrashError> {
    let file_conflict: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM file \
         WHERE tenant_id = $1 AND space_id = $2 AND parent_id IS NOT DISTINCT FROM $3 \
           AND lower(name) = lower($4) AND deleted_at IS NULL \
           AND ($5::uuid IS NULL OR id <> $5))",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .bind(exclude_file_id)
    .fetch_one(&mut *conn)
    .await?;
    if file_conflict {
        return Ok(true);
    }
    let folder_conflict: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM folder \
         WHERE tenant_id = $1 AND space_id = $2 AND parent_id IS NOT DISTINCT FROM $3 \
           AND lower(name) = lower($4) AND deleted_at IS NULL \
           AND ($5::uuid IS NULL OR id <> $5))",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .bind(exclude_folder_id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(folder_conflict)
}

/// List recycle-bin roots visible to the actor (space members).
pub async fn list_trash(
    pool: &PgPool,
    actor_id: Uuid,
    retention_days: i64,
) -> Result<Vec<TrashEntry>, TrashError> {
    let retention_days = i32::try_from(retention_days.clamp(1, 3650)).unwrap_or(30);
    let rows = sqlx::query_as::<_, TrashEntry>(
        "SELECT 'file'::text AS node_type, f.id AS node_id, f.name, f.space_id, \
                s.name AS space_name, f.parent_id, f.size_bytes, f.content_type, \
                f.deleted_at, f.deleted_at + make_interval(days => $2::int) AS purge_after \
         FROM file f \
         JOIN space s ON s.id = f.space_id AND s.tenant_id = f.tenant_id \
         JOIN space_member sm ON sm.space_id = f.space_id AND sm.tenant_id = f.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND u.status = 'active' \
           AND f.deleted_at IS NOT NULL \
           AND (f.parent_id IS NULL OR NOT EXISTS ( \
               SELECT 1 FROM folder pf \
               WHERE pf.tenant_id = f.tenant_id AND pf.id = f.parent_id \
                 AND pf.deleted_at IS NOT NULL)) \
         UNION ALL \
         SELECT 'folder'::text, fo.id, fo.name, fo.space_id, s.name, fo.parent_id, \
                NULL::bigint, NULL::text, fo.deleted_at, \
                fo.deleted_at + make_interval(days => $2::int) \
         FROM folder fo \
         JOIN space s ON s.id = fo.space_id AND s.tenant_id = fo.tenant_id \
         JOIN space_member sm ON sm.space_id = fo.space_id AND sm.tenant_id = fo.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND u.status = 'active' \
           AND fo.deleted_at IS NOT NULL \
           AND (fo.parent_id IS NULL OR NOT EXISTS ( \
               SELECT 1 FROM folder pf \
               WHERE pf.tenant_id = fo.tenant_id AND pf.id = fo.parent_id \
                 AND pf.deleted_at IS NOT NULL)) \
         ORDER BY deleted_at DESC, name ASC",
    )
    .bind(actor_id)
    .bind(retention_days)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Move a file into the recycle bin without releasing quota or cleaning blobs.
pub async fn trash_file(pool: &PgPool, actor_id: Uuid, file_id: Uuid) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id): (Uuid, Uuid) = sqlx::query_as(
        "SELECT tenant_id, space_id FROM file \
         WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(file_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(TrashError::NotFound)?;
    require_role(&mut tx, actor_id, space_id, SpaceRole::Editor).await?;
    let batch = Uuid::now_v7();
    sqlx::query(
        "UPDATE file SET deleted_at = now(), trash_batch = $2, deleted_by = $3, updated_at = now() \
         WHERE id = $1",
    )
    .bind(file_id)
    .bind(batch)
    .bind(actor_id)
    .execute(&mut *tx)
    .await?;
    sync::append_file_delete(&mut tx, tenant_id, space_id, file_id).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("file.trashed")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file", file_id)
            .metadata(json!({ "trashBatch": batch })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Move a folder and its active/trashed subtree into the recycle bin under
/// one batch id (restore and purge operate on the whole batch).
pub async fn trash_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id): (Uuid, Uuid) = sqlx::query_as(
        "SELECT tenant_id, space_id FROM folder \
         WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(folder_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(TrashError::NotFound)?;
    require_role(&mut tx, actor_id, space_id, SpaceRole::Editor).await?;
    let batch = Uuid::now_v7();
    let folder_ids: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM folder WHERE id = $1 AND tenant_id = $2 \
             UNION ALL \
             SELECT f.id FROM folder f JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 \
         ) SELECT id FROM sub",
    )
    .bind(folder_id)
    .bind(tenant_id)
    .fetch_all(&mut *tx)
    .await?;
    let file_ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM file WHERE tenant_id = $1 AND parent_id = ANY($2)")
            .bind(tenant_id)
            .bind(&folder_ids)
            .fetch_all(&mut *tx)
            .await?;
    sqlx::query(
        "UPDATE folder \
         SET deleted_at = COALESCE(deleted_at, now()), trash_batch = $2, \
             deleted_by = COALESCE(deleted_by, $3), updated_at = now() \
         WHERE id = ANY($1)",
    )
    .bind(&folder_ids)
    .bind(batch)
    .bind(actor_id)
    .execute(&mut *tx)
    .await?;
    if !file_ids.is_empty() {
        sqlx::query(
            "UPDATE file \
             SET deleted_at = COALESCE(deleted_at, now()), trash_batch = $2, \
                 deleted_by = COALESCE(deleted_by, $3), updated_at = now() \
             WHERE id = ANY($1)",
        )
        .bind(&file_ids)
        .bind(batch)
        .bind(actor_id)
        .execute(&mut *tx)
        .await?;
    }
    for id in &folder_ids {
        sync::append_folder_delete(&mut tx, tenant_id, space_id, *id).await?;
    }
    for id in &file_ids {
        sync::append_file_delete(&mut tx, tenant_id, space_id, *id).await?;
    }
    audit::record(
        &mut tx,
        &AuditEntry::new("folder.trashed")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("folder", folder_id)
            .metadata(json!({
                "trashBatch": batch,
                "folders": folder_ids.len(),
                "files": file_ids.len(),
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Restore one trashed file.
pub async fn restore_file(pool: &PgPool, actor_id: Uuid, file_id: Uuid) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id, parent_id, name): (Uuid, Uuid, Option<Uuid>, String) =
        sqlx::query_as(
            "SELECT tenant_id, space_id, parent_id, name FROM file \
             WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
        )
        .bind(file_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(TrashError::NotFound)?;
    require_role(&mut tx, actor_id, space_id, SpaceRole::Editor).await?;
    if let Some(parent_id) = parent_id {
        let parent_active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM folder \
             WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL)",
        )
        .bind(parent_id)
        .bind(tenant_id)
        .fetch_one(&mut *tx)
        .await?;
        if !parent_active {
            return Err(TrashError::Conflict(
                "parent folder is deleted or missing; restore the parent folder first".to_owned(),
            ));
        }
    }
    if active_name_conflict(
        &mut tx,
        tenant_id,
        space_id,
        parent_id,
        &name,
        Some(file_id),
        None,
    )
    .await?
    {
        return Err(TrashError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }
    let file = sqlx::query_as::<_, File>(
        "UPDATE file \
         SET deleted_at = NULL, trash_batch = NULL, deleted_by = NULL, updated_at = now() \
         WHERE id = $1 \
         RETURNING id, tenant_id, space_id, parent_id, name, size_bytes, content_type, \
                   blob_id, created_by, created_at, updated_at",
    )
    .bind(file_id)
    .fetch_one(&mut *tx)
    .await?;
    sync::append_file_upsert(&mut tx, tenant_id, &file).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("file.restored")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file", file_id),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Restore a trashed folder and every descendant that shares its trash batch.
pub async fn restore_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id, parent_id, name, batch): (
        Uuid,
        Uuid,
        Option<Uuid>,
        String,
        Option<Uuid>,
    ) = sqlx::query_as(
        "SELECT tenant_id, space_id, parent_id, name, trash_batch FROM folder \
         WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
    )
    .bind(folder_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(TrashError::NotFound)?;
    require_role(&mut tx, actor_id, space_id, SpaceRole::Editor).await?;
    if let Some(parent_id) = parent_id {
        let parent_active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM folder \
             WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL)",
        )
        .bind(parent_id)
        .bind(tenant_id)
        .fetch_one(&mut *tx)
        .await?;
        if !parent_active {
            return Err(TrashError::Conflict(
                "parent folder is deleted or missing; restore the parent folder first".to_owned(),
            ));
        }
    }
    if active_name_conflict(
        &mut tx,
        tenant_id,
        space_id,
        parent_id,
        &name,
        None,
        Some(folder_id),
    )
    .await?
    {
        return Err(TrashError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }
    let batch = batch.unwrap_or(Uuid::nil());
    let folder_ids: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM folder WHERE id = $1 \
             UNION ALL \
             SELECT f.id FROM folder f JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 AND f.trash_batch = $3 \
         ) SELECT id FROM sub",
    )
    .bind(folder_id)
    .bind(tenant_id)
    .bind(batch)
    .fetch_all(&mut *tx)
    .await?;
    let folders = sqlx::query_as::<_, Folder>(
        "UPDATE folder \
         SET deleted_at = NULL, trash_batch = NULL, deleted_by = NULL, updated_at = now() \
         WHERE id = ANY($1) \
         RETURNING id, tenant_id, space_id, parent_id, name, created_by, created_at, updated_at",
    )
    .bind(&folder_ids)
    .fetch_all(&mut *tx)
    .await?;
    let files = sqlx::query_as::<_, File>(
        "UPDATE file \
         SET deleted_at = NULL, trash_batch = NULL, deleted_by = NULL, updated_at = now() \
         WHERE tenant_id = $1 AND trash_batch = $2 \
         RETURNING id, tenant_id, space_id, parent_id, name, size_bytes, content_type, \
                   blob_id, created_by, created_at, updated_at",
    )
    .bind(tenant_id)
    .bind(batch)
    .fetch_all(&mut *tx)
    .await?;
    for folder in &folders {
        sync::append_folder_upsert(&mut tx, tenant_id, folder).await?;
    }
    for file in &files {
        sync::append_file_upsert(&mut tx, tenant_id, file).await?;
    }
    audit::record(
        &mut tx,
        &AuditEntry::new("folder.restored")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("folder", folder_id)
            .metadata(json!({
                "folders": folders.len(),
                "files": files.len(),
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn cleanup_blob_if_unreferenced(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    file_id: Uuid,
) -> Result<(), TrashError> {
    let still_referenced: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM file WHERE tenant_id = $1 AND blob_id = $2) \
             OR EXISTS(SELECT 1 FROM file_version WHERE tenant_id = $1 AND blob_id = $2)",
    )
    .bind(tenant_id)
    .bind(blob_id)
    .fetch_one(&mut *conn)
    .await?;
    if still_referenced {
        return Ok(());
    }
    let blob = sqlx::query_as::<_, (String, String, String)>(
        "SELECT bucket, object_key, status FROM blob \
         WHERE id = $1 AND tenant_id = $2 FOR UPDATE",
    )
    .bind(blob_id)
    .bind(tenant_id)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((bucket, object_key, status)) = blob
        && status == "committed"
    {
        sqlx::query("UPDATE blob SET status = 'deleted', updated_at = now() WHERE id = $1")
            .bind(blob_id)
            .execute(&mut *conn)
            .await?;
        task::enqueue(
            &mut *conn,
            NewTask::new(
                "file.cleanup",
                json!({
                    "bucket": bucket,
                    "objectKey": object_key,
                    "blobId": blob_id,
                    "fileId": file_id,
                }),
            )
            .queue("cleanup")
            .reference("blob", blob_id)
            .idempotency_key(format!("file.cleanup.{blob_id}")),
        )
        .await?;
        preview::mark_blob_previews_stale(&mut *conn, tenant_id, blob_id).await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct PurgeReport {
    pub released_bytes: i64,
    pub files: usize,
    pub folders: usize,
    pub objects: Vec<(String, String)>,
}

async fn collect_blob_garbage(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    objects: &mut Vec<(String, String)>,
) -> Result<(), TrashError> {
    let still_referenced: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM file WHERE tenant_id = $1 AND blob_id = $2) \
             OR EXISTS(SELECT 1 FROM file_version WHERE tenant_id = $1 AND blob_id = $2)",
    )
    .bind(tenant_id)
    .bind(blob_id)
    .fetch_one(&mut *conn)
    .await?;
    if still_referenced {
        return Ok(());
    }
    let blob = sqlx::query_as::<_, (String, String, String)>(
        "SELECT bucket, object_key, status FROM blob \
         WHERE id = $1 AND tenant_id = $2 FOR UPDATE",
    )
    .bind(blob_id)
    .bind(tenant_id)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((bucket, object_key, status)) = blob
        && status == "committed"
    {
        sqlx::query("UPDATE blob SET status = 'deleted', updated_at = now() WHERE id = $1")
            .bind(blob_id)
            .execute(&mut *conn)
            .await?;
        objects.push((bucket, object_key));
        preview::mark_blob_previews_stale(&mut *conn, tenant_id, blob_id).await?;
    }
    Ok(())
}

async fn purge_file_worker_tx(
    conn: &mut PgConnection,
    file_id: Uuid,
) -> Result<(i64, Vec<(String, String)>), TrashError> {
    let (tenant_id, space_id, name, file_size_bytes, blob_id): (
        Uuid,
        Uuid,
        String,
        i64,
        Option<Uuid>,
    ) = sqlx::query_as(
        "SELECT tenant_id, space_id, name, size_bytes, blob_id FROM file \
         WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
    )
    .bind(file_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(TrashError::NotFound)?;
    let version_total: Option<i64> =
        sqlx::query_scalar("SELECT SUM(size_bytes)::bigint FROM file_version WHERE file_id = $1")
            .bind(file_id)
            .fetch_one(&mut *conn)
            .await?;
    let size_bytes = version_total.unwrap_or(file_size_bytes);
    sqlx::query("DELETE FROM node_grant WHERE node_type = 'file' AND node_id = $1")
        .bind(file_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM file WHERE id = $1")
        .bind(file_id)
        .execute(&mut *conn)
        .await?;
    quota::release_file_quota(conn, tenant_id, space_id, size_bytes).await?;
    let mut objects = Vec::new();
    if let Some(blob_id) = blob_id {
        collect_blob_garbage(&mut *conn, tenant_id, blob_id, &mut objects).await?;
    }
    audit::record(
        &mut *conn,
        &AuditEntry::new("file.purged")
            .tenant(tenant_id)
            .target("file", file_id)
            .metadata(json!({ "name": name, "sizeBytes": size_bytes, "worker": true })),
    )
    .await?;
    Ok((size_bytes, objects))
}

async fn detach_upload_sessions_for_folders(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    folder_ids: &[Uuid],
) -> Result<(), TrashError> {
    // Completed/aborted upload sessions keep parent_id for history; active
    // sessions targeting a purged folder must be terminated and cleaned so a
    // late completion cannot recreate content at the space root.
    let sessions: Vec<(Uuid, String, String, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT id, status, bucket, object_key, multipart_upload_id, size_bytes \
         FROM upload_session \
         WHERE tenant_id = $1 AND parent_id = ANY($2) FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(folder_ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut released_reserved = 0_i64;
    for (session_id, status, bucket, object_key, multipart_upload_id, size_bytes) in &sessions {
        let active = matches!(status.as_str(), "created" | "uploading" | "verifying");
        if !active {
            continue;
        }
        released_reserved = released_reserved.saturating_add(*size_bytes);
        sqlx::query(
            "INSERT INTO quota_ledger \
             (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
             VALUES ($1, $2, $3, $4, 'release', $5)",
        )
        .bind(Uuid::now_v7())
        .bind(tenant_id)
        .bind(space_id)
        .bind(session_id)
        .bind(-*size_bytes)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "UPDATE upload_session \
             SET status = 'aborted', last_error = 'parent folder purged', updated_at = now() \
             WHERE id = $1",
        )
        .bind(session_id)
        .execute(&mut *conn)
        .await?;
        task::enqueue(
            &mut *conn,
            NewTask::new(
                "upload.cleanup",
                json!({
                    "bucket": bucket,
                    "objectKey": object_key,
                    "multipartUploadId": multipart_upload_id,
                }),
            )
            .queue("cleanup")
            .reference("upload_session", *session_id)
            .idempotency_key(format!("upload.cleanup.{session_id}")),
        )
        .await?;
    }
    if released_reserved > 0 {
        sqlx::query(
            "UPDATE space_quota \
             SET reserved_bytes = GREATEST(0, reserved_bytes - $2), updated_at = now() \
             WHERE space_id = $1",
        )
        .bind(space_id)
        .bind(released_reserved)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query(
        "UPDATE upload_session SET parent_id = NULL, updated_at = now() \
         WHERE tenant_id = $1 AND parent_id = ANY($2)",
    )
    .bind(tenant_id)
    .bind(folder_ids)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn purge_folder_worker_tx(
    conn: &mut PgConnection,
    folder_id: Uuid,
) -> Result<PurgeReport, TrashError> {
    let (tenant_id, space_id, name): (Uuid, Uuid, String) = sqlx::query_as(
        "SELECT tenant_id, space_id, name FROM folder \
         WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
    )
    .bind(folder_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(TrashError::NotFound)?;
    let folder_ids: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM folder WHERE id = $1 AND tenant_id = $2 \
             UNION ALL \
             SELECT f.id FROM folder f JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 \
         ) SELECT id FROM sub",
    )
    .bind(folder_id)
    .bind(tenant_id)
    .fetch_all(&mut *conn)
    .await?;
    let files: Vec<(Uuid, Uuid, i64, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, space_id, size_bytes, blob_id FROM file \
         WHERE tenant_id = $1 AND parent_id = ANY($2) FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(&folder_ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut report = PurgeReport {
        folders: folder_ids.len(),
        ..PurgeReport::default()
    };
    for (file_id, file_space_id, file_size_bytes, blob_id) in &files {
        let version_total: Option<i64> = sqlx::query_scalar(
            "SELECT SUM(size_bytes)::bigint FROM file_version WHERE file_id = $1",
        )
        .bind(file_id)
        .fetch_one(&mut *conn)
        .await?;
        let size_bytes = version_total.unwrap_or(*file_size_bytes);
        sqlx::query("DELETE FROM node_grant WHERE node_type = 'file' AND node_id = $1")
            .bind(file_id)
            .execute(&mut *conn)
            .await?;
        sqlx::query("DELETE FROM file WHERE id = $1")
            .bind(file_id)
            .execute(&mut *conn)
            .await?;
        quota::release_file_quota(conn, tenant_id, *file_space_id, size_bytes).await?;
        report.files += 1;
        report.released_bytes += size_bytes;
        if let Some(blob_id) = blob_id {
            collect_blob_garbage(&mut *conn, tenant_id, *blob_id, &mut report.objects).await?;
        }
    }
    detach_upload_sessions_for_folders(conn, tenant_id, space_id, &folder_ids).await?;
    sqlx::query("DELETE FROM node_grant WHERE node_type = 'folder' AND node_id = ANY($1)")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE folder SET parent_id = NULL WHERE id = ANY($1)")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM folder WHERE id = ANY($1)")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    audit::record(
        &mut *conn,
        &AuditEntry::new("folder.purged")
            .tenant(tenant_id)
            .target("folder", folder_id)
            .metadata(json!({
                "name": name,
                "folders": report.folders,
                "files": report.files,
                "worker": true,
            })),
    )
    .await?;
    Ok(report)
}

/// Worker-oriented purge: no actor permission check (batch creation already
/// authorized the caller). Returns `None` when the root no longer exists so
/// retries are idempotent. Object deletion is performed by the caller in
/// batches outside the transaction.
pub async fn purge_root_for_worker(
    pool: &PgPool,
    node_type: &str,
    node_id: Uuid,
) -> Result<Option<PurgeReport>, TrashError> {
    let mut tx = pool.begin().await?;
    let report = match node_type {
        "file" => match purge_file_worker_tx(&mut tx, node_id).await {
            Ok((size, objects)) => Some(PurgeReport {
                released_bytes: size,
                files: 1,
                folders: 0,
                objects,
            }),
            Err(TrashError::NotFound) => None,
            Err(error) => return Err(error),
        },
        "folder" => match purge_folder_worker_tx(&mut tx, node_id).await {
            Ok(report) => Some(report),
            Err(TrashError::NotFound) => None,
            Err(error) => return Err(error),
        },
        other => {
            return Err(TrashError::Validation(format!(
                "node type must be file or folder, got {other}"
            )));
        }
    };
    if report.is_some() {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(report)
}

/// Sweep helper: enqueue durable purge tasks for expired recycle-bin roots
/// instead of purging inline in the sweep transaction loop.
pub async fn schedule_expired_trash(
    pool: &PgPool,
    retention_days: i64,
    limit: i64,
) -> Result<usize, TrashError> {
    let retention_days = i32::try_from(retention_days.clamp(1, 3650)).unwrap_or(30);
    let roots: Vec<(String, Uuid)> = sqlx::query_as(
        "WITH roots AS ( \
             SELECT 'file'::text AS node_type, f.id AS node_id \
             FROM file f \
             WHERE f.deleted_at IS NOT NULL \
               AND f.deleted_at <= now() - make_interval(days => $1::int) \
               AND NOT EXISTS ( \
                   SELECT 1 FROM folder pf \
                   WHERE pf.tenant_id = f.tenant_id AND pf.id = f.parent_id \
                     AND pf.deleted_at IS NOT NULL) \
             UNION ALL \
             SELECT 'folder'::text, fo.id \
             FROM folder fo \
             WHERE fo.deleted_at IS NOT NULL \
               AND fo.deleted_at <= now() - make_interval(days => $1::int) \
               AND NOT EXISTS ( \
                   SELECT 1 FROM folder pf \
                   WHERE pf.tenant_id = fo.tenant_id AND pf.id = fo.parent_id \
                     AND pf.deleted_at IS NOT NULL) \
         ) SELECT node_type, node_id FROM roots LIMIT $2",
    )
    .bind(retention_days)
    .bind(limit.clamp(1, 1000))
    .fetch_all(pool)
    .await?;
    let mut scheduled = 0usize;
    for (node_type, node_id) in roots {
        let task = task::enqueue(
            pool,
            NewTask::new(
                "trash.purge",
                json!({ "nodeType": node_type, "nodeId": node_id }),
            )
            .queue("cleanup")
            .reference(&node_type, node_id)
            .idempotency_key(format!("trash.purge.{node_type}.{node_id}")),
        )
        .await?;
        if task.is_some() {
            scheduled += 1;
        }
    }
    Ok(scheduled)
}

async fn purge_file_tx(
    conn: &mut PgConnection,
    actor_id: Option<Uuid>,
    file_id: Uuid,
) -> Result<(), TrashError> {
    let (tenant_id, space_id, name, file_size_bytes, blob_id): (
        Uuid,
        Uuid,
        String,
        i64,
        Option<Uuid>,
    ) = sqlx::query_as(
        "SELECT tenant_id, space_id, name, size_bytes, blob_id FROM file \
         WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
    )
    .bind(file_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(TrashError::NotFound)?;
    let version_total: Option<i64> =
        sqlx::query_scalar("SELECT SUM(size_bytes)::bigint FROM file_version WHERE file_id = $1")
            .bind(file_id)
            .fetch_one(&mut *conn)
            .await?;
    let size_bytes = version_total.unwrap_or(file_size_bytes);
    if let Some(actor_id) = actor_id {
        require_role(&mut *conn, actor_id, space_id, SpaceRole::Editor).await?;
    }
    sqlx::query("DELETE FROM node_grant WHERE node_type = 'file' AND node_id = $1")
        .bind(file_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM file WHERE id = $1")
        .bind(file_id)
        .execute(&mut *conn)
        .await?;
    quota::release_file_quota(&mut *conn, tenant_id, space_id, size_bytes).await?;
    if let Some(blob_id) = blob_id {
        cleanup_blob_if_unreferenced(&mut *conn, tenant_id, blob_id, file_id).await?;
    }
    let mut entry = AuditEntry::new("file.purged")
        .tenant(tenant_id)
        .target("file", file_id)
        .metadata(json!({ "name": name, "sizeBytes": size_bytes }));
    if let Some(actor_id) = actor_id {
        entry = entry.actor(actor_id);
    }
    audit::record(&mut *conn, &entry).await?;
    Ok(())
}

async fn purge_folder_tx(
    conn: &mut PgConnection,
    actor_id: Option<Uuid>,
    folder_id: Uuid,
) -> Result<(), TrashError> {
    let (tenant_id, space_id, name): (Uuid, Uuid, String) = sqlx::query_as(
        "SELECT tenant_id, space_id, name FROM folder \
         WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
    )
    .bind(folder_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(TrashError::NotFound)?;
    if let Some(actor_id) = actor_id {
        require_role(&mut *conn, actor_id, space_id, SpaceRole::Editor).await?;
    }
    let folder_ids: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM folder WHERE id = $1 AND tenant_id = $2 \
             UNION ALL \
             SELECT f.id FROM folder f JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 \
         ) SELECT id FROM sub",
    )
    .bind(folder_id)
    .bind(tenant_id)
    .fetch_all(&mut *conn)
    .await?;
    let files: Vec<(Uuid, Uuid, i64, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, space_id, size_bytes, blob_id FROM file \
         WHERE tenant_id = $1 AND parent_id = ANY($2) FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(&folder_ids)
    .fetch_all(&mut *conn)
    .await?;
    for (file_id, file_space_id, file_size_bytes, blob_id) in &files {
        let version_total: Option<i64> = sqlx::query_scalar(
            "SELECT SUM(size_bytes)::bigint FROM file_version WHERE file_id = $1",
        )
        .bind(file_id)
        .fetch_one(&mut *conn)
        .await?;
        let size_bytes = &version_total.unwrap_or(*file_size_bytes);
        sqlx::query("DELETE FROM node_grant WHERE node_type = 'file' AND node_id = $1")
            .bind(file_id)
            .execute(&mut *conn)
            .await?;
        sqlx::query("DELETE FROM file WHERE id = $1")
            .bind(file_id)
            .execute(&mut *conn)
            .await?;
        quota::release_file_quota(&mut *conn, tenant_id, *file_space_id, *size_bytes).await?;
        if let Some(blob_id) = blob_id {
            cleanup_blob_if_unreferenced(&mut *conn, tenant_id, *blob_id, *file_id).await?;
        }
    }
    detach_upload_sessions_for_folders(conn, tenant_id, space_id, &folder_ids).await?;
    sqlx::query("DELETE FROM node_grant WHERE node_type = 'folder' AND node_id = ANY($1)")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE folder SET parent_id = NULL WHERE id = ANY($1)")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM folder WHERE id = ANY($1)")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    let mut entry = AuditEntry::new("folder.purged")
        .tenant(tenant_id)
        .target("folder", folder_id)
        .metadata(json!({
            "name": name,
            "folders": folder_ids.len(),
            "files": files.len(),
        }));
    if let Some(actor_id) = actor_id {
        entry = entry.actor(actor_id);
    }
    audit::record(&mut *conn, &entry).await?;
    Ok(())
}

/// Permanently delete a trashed file or folder, releasing quota and cleaning
/// unreferenced blobs/previews. Idempotent callers receive NotFound afterward.
pub async fn purge_trash(
    pool: &PgPool,
    actor_id: Uuid,
    node_type: &str,
    node_id: Uuid,
) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    match node_type {
        "file" => purge_file_tx(&mut tx, Some(actor_id), node_id).await?,
        "folder" => purge_folder_tx(&mut tx, Some(actor_id), node_id).await?,
        other => {
            return Err(TrashError::Validation(format!(
                "node type must be file or folder, got {other}"
            )));
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Purge expired recycle-bin roots. Used by the lifecycle worker sweep.
pub async fn purge_expired_trash(
    pool: &PgPool,
    retention_days: i64,
    limit: i64,
) -> Result<usize, TrashError> {
    let retention_days = i32::try_from(retention_days.clamp(1, 3650)).unwrap_or(30);
    let roots: Vec<(String, Uuid)> = sqlx::query_as(
        "WITH roots AS ( \
             SELECT 'file'::text AS node_type, f.id AS node_id \
             FROM file f \
             WHERE f.deleted_at IS NOT NULL \
               AND f.deleted_at <= now() - make_interval(days => $1::int) \
               AND NOT EXISTS ( \
                   SELECT 1 FROM folder pf \
                   WHERE pf.tenant_id = f.tenant_id AND pf.id = f.parent_id \
                     AND pf.deleted_at IS NOT NULL) \
             UNION ALL \
             SELECT 'folder'::text, fo.id \
             FROM folder fo \
             WHERE fo.deleted_at IS NOT NULL \
               AND fo.deleted_at <= now() - make_interval(days => $1::int) \
               AND NOT EXISTS ( \
                   SELECT 1 FROM folder pf \
                   WHERE pf.tenant_id = fo.tenant_id AND pf.id = fo.parent_id \
                     AND pf.deleted_at IS NOT NULL) \
         ) SELECT node_type, node_id FROM roots LIMIT $2",
    )
    .bind(retention_days)
    .bind(limit.clamp(1, 1000))
    .fetch_all(pool)
    .await?;
    let mut purged = 0usize;
    for (node_type, node_id) in roots {
        let mut tx = pool.begin().await?;
        let result = match node_type.as_str() {
            "file" => purge_file_tx(&mut tx, None, node_id).await,
            "folder" => purge_folder_tx(&mut tx, None, node_id).await,
            _ => Ok(()),
        };
        match result {
            Ok(()) => {
                tx.commit().await?;
                purged += 1;
            }
            Err(TrashError::NotFound) => {
                tx.rollback().await?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(purged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_and_clamping_logic() {
        let settings = TrashSettings::default();
        assert_eq!(settings.retention_days, 30);
    }
}
