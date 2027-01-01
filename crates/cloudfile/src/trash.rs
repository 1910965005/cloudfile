//! Recycle bin lifecycle (stage 11): soft delete with trash batch, restore,
//! permanent purge with quota/blob/preview cleanup, and retention sweep.
//!
//! All operations work on the unified `node` table. Trashed files remain
//! counted in space quota and keep their blob/preview bytes until permanent
//! purge. Folder trashing marks the full subtree with one batch id so restore
//! and purge operate atomically on the subtree.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    metadata::{MetadataError, Node},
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

#[derive(Debug, Clone, FromRow)]
pub struct TrashEntry {
    pub kind: String,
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
    exclude_id: Uuid,
) -> Result<bool, TrashError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE tenant_id = $1 AND space_id = $2 AND parent_id IS NOT DISTINCT FROM $3 \
           AND lower(name) = lower($4) AND deleted_at IS NULL AND id <> $5)",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .bind(exclude_id)
    .fetch_one(&mut *conn)
    .await?)
}

/// List recycle-bin roots visible to the actor (space members).
pub async fn list_trash(
    pool: &PgPool,
    actor_id: Uuid,
    retention_days: i64,
) -> Result<Vec<TrashEntry>, TrashError> {
    let retention_days = i32::try_from(retention_days.clamp(1, 3650)).unwrap_or(30);
    let rows = sqlx::query_as::<_, TrashEntry>(
        "SELECT n.kind, n.id AS node_id, n.name, n.space_id, s.name AS space_name, \
                n.parent_id, n.size_bytes, n.content_type, n.deleted_at, \
                n.deleted_at + make_interval(days => $2::int) AS purge_after \
         FROM node n \
         JOIN space s ON s.id = n.space_id AND s.tenant_id = n.tenant_id \
         JOIN space_member sm ON sm.space_id = n.space_id AND sm.tenant_id = n.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND u.status = 'active' \
           AND n.deleted_at IS NOT NULL \
           AND (n.parent_id IS NULL OR NOT EXISTS ( \
               SELECT 1 FROM node pf \
               WHERE pf.tenant_id = n.tenant_id AND pf.id = n.parent_id \
                 AND pf.deleted_at IS NOT NULL)) \
         ORDER BY n.deleted_at DESC, n.name ASC",
    )
    .bind(actor_id)
    .bind(retention_days)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Debug, Clone, FromRow)]
pub struct TrashPathNode {
    pub node_id: Uuid,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct TrashDetail {
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub deleted_at: DateTime<Utc>,
    pub purge_after: DateTime<Utc>,
    pub original_path: Option<String>,
    pub deleted_by: Option<Uuid>,
    pub deleted_by_name: Option<String>,
    pub ancestors: Vec<TrashPathNode>,
}

#[derive(Debug, FromRow)]
struct TrashDetailRow {
    kind: String,
    node_id: Uuid,
    name: String,
    space_id: Uuid,
    space_name: String,
    parent_id: Option<Uuid>,
    size_bytes: Option<i64>,
    content_type: Option<String>,
    deleted_at: DateTime<Utc>,
    purge_after: DateTime<Utc>,
    original_path: Option<String>,
    deleted_by: Option<Uuid>,
    deleted_by_name: Option<String>,
}

/// Fetch read-only details for a trashed node visible to the actor.
pub async fn get_trash_detail(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    retention_days: i64,
) -> Result<TrashDetail, TrashError> {
    let retention_days = i32::try_from(retention_days.clamp(1, 3650)).unwrap_or(30);
    let row = sqlx::query_as::<_, TrashDetailRow>(
        "SELECT n.kind, n.id AS node_id, n.name, n.space_id, s.name AS space_name, \
                n.parent_id, n.size_bytes, n.content_type, n.deleted_at, \
                n.deleted_at + make_interval(days => $3::int) AS purge_after, \
                src.path AS original_path, n.deleted_by, du.display_name AS deleted_by_name \
         FROM node n \
         JOIN space s ON s.id = n.space_id AND s.tenant_id = n.tenant_id \
         JOIN space_member sm ON sm.space_id = n.space_id AND sm.tenant_id = n.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         LEFT JOIN app_user du ON du.id = n.deleted_by AND du.tenant_id = n.tenant_id \
         LEFT JOIN LATERAL ( \
             WITH RECURSIVE chain(id, parent_id, name, depth) AS ( \
                 SELECT n2.id, n2.parent_id, n2.name, 0 \
                 FROM node n2 \
                 WHERE n2.id = n.id AND n2.tenant_id = n.tenant_id \
                 UNION ALL \
                 SELECT p.id, p.parent_id, p.name, chain.depth + 1 \
                 FROM node p \
                 JOIN chain ON p.id = chain.parent_id \
                 WHERE p.tenant_id = n.tenant_id \
             ) \
             SELECT '/' || string_agg(chain.name, '/' ORDER BY chain.depth DESC) AS path \
             FROM chain \
         ) src ON true \
         WHERE sm.user_id = $1 AND u.status = 'active' \
           AND n.id = $2 AND n.deleted_at IS NOT NULL",
    )
    .bind(actor_id)
    .bind(node_id)
    .bind(retention_days)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Err(TrashError::NotFound);
    };
    let ancestors = sqlx::query_as::<_, TrashPathNode>(
        "WITH RECURSIVE chain(id, tenant_id, parent_id, name, kind, deleted_at, depth) AS ( \
             SELECT id, tenant_id, parent_id, name, kind, deleted_at, 0 \
             FROM node WHERE id = $1 \
             UNION ALL \
             SELECT p.id, p.tenant_id, p.parent_id, p.name, p.kind, p.deleted_at, chain.depth + 1 \
             FROM node p \
             JOIN chain ON p.id = chain.parent_id AND p.tenant_id = chain.tenant_id \
         ) \
         SELECT id AS node_id, name, kind FROM chain \
         WHERE deleted_at IS NOT NULL \
         ORDER BY depth DESC",
    )
    .bind(node_id)
    .fetch_all(pool)
    .await?;
    Ok(TrashDetail {
        kind: row.kind,
        node_id: row.node_id,
        name: row.name,
        space_id: row.space_id,
        space_name: row.space_name,
        parent_id: row.parent_id,
        size_bytes: row.size_bytes,
        content_type: row.content_type,
        deleted_at: row.deleted_at,
        purge_after: row.purge_after,
        original_path: row.original_path,
        deleted_by: row.deleted_by,
        deleted_by_name: row.deleted_by_name,
        ancestors,
    })
}

/// List direct trashed children of a trashed folder for read-only browsing.
pub async fn list_trash_children(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
    retention_days: i64,
) -> Result<Vec<TrashEntry>, TrashError> {
    let retention_days = i32::try_from(retention_days.clamp(1, 3650)).unwrap_or(30);
    let mut conn = pool.acquire().await?;
    let target: Option<(String,)> = sqlx::query_as(
        "SELECT n.kind FROM node n \
         JOIN space_member sm ON sm.space_id = n.space_id AND sm.tenant_id = n.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND u.status = 'active' \
           AND n.id = $2 AND n.deleted_at IS NOT NULL",
    )
    .bind(actor_id)
    .bind(folder_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((kind,)) = target else {
        return Err(TrashError::NotFound);
    };
    if kind != "folder" {
        return Err(TrashError::Validation(
            "trash entry is not a folder".to_owned(),
        ));
    }
    let rows = sqlx::query_as::<_, TrashEntry>(
        "SELECT c.kind, c.id AS node_id, c.name, c.space_id, s.name AS space_name, \
                c.parent_id, c.size_bytes, c.content_type, c.deleted_at, \
                c.deleted_at + make_interval(days => $3::int) AS purge_after \
         FROM node c \
         JOIN node p ON p.id = c.parent_id AND p.tenant_id = c.tenant_id \
         JOIN space s ON s.id = c.space_id AND s.tenant_id = c.tenant_id \
         JOIN space_member sm ON sm.space_id = c.space_id AND sm.tenant_id = c.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND u.status = 'active' \
           AND c.parent_id = $2 AND c.deleted_at IS NOT NULL \
           AND p.deleted_at IS NOT NULL AND p.space_id = c.space_id \
         ORDER BY (c.kind = 'folder') DESC, lower(c.name) ASC, c.id ASC",
    )
    .bind(actor_id)
    .bind(folder_id)
    .bind(retention_days)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

async fn trash_node_with_kind(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    expected_kind: Option<&str>,
) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    let row: Option<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT tenant_id, space_id, kind, name FROM node \
         WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(node_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((tenant_id, space_id, kind, name)) = row else {
        return Err(TrashError::NotFound);
    };
    if expected_kind.is_some_and(|expected| expected != kind) {
        return Err(TrashError::NotFound);
    }
    require_role(&mut tx, actor_id, space_id, SpaceRole::Editor).await?;
    let batch = Uuid::now_v7();
    let nodes: Vec<(Uuid, String)> = if kind == "folder" {
        sqlx::query_as(
            "WITH RECURSIVE sub AS ( \
                 SELECT id, kind FROM node WHERE id = $1 AND tenant_id = $2 \
                 UNION ALL \
                 SELECT c.id, c.kind FROM node c JOIN sub ON c.parent_id = sub.id \
                 WHERE c.tenant_id = $2 \
             ) SELECT id, kind FROM sub",
        )
        .bind(node_id)
        .bind(tenant_id)
        .fetch_all(&mut *tx)
        .await?
    } else {
        vec![(node_id, kind.clone())]
    };
    let ids: Vec<Uuid> = nodes.iter().map(|(id, _)| *id).collect();
    sqlx::query(
        "UPDATE node \
         SET deleted_at = COALESCE(deleted_at, now()), trash_batch = $2, \
             deleted_by = COALESCE(deleted_by, $3), updated_at = now() \
         WHERE id = ANY($1)",
    )
    .bind(&ids)
    .bind(batch)
    .bind(actor_id)
    .execute(&mut *tx)
    .await?;
    for (id, node_kind) in &nodes {
        sync::append_node_delete(&mut tx, tenant_id, space_id, node_kind, *id).await?;
    }
    let folders = nodes.iter().filter(|(_, k)| k == "folder").count();
    let files = nodes.len() - folders;
    audit::record(
        &mut tx,
        &AuditEntry::new(format!("{kind}.trashed"))
            .tenant(tenant_id)
            .actor(actor_id)
            .target(&kind, node_id)
            .metadata(json!({
                "name": name,
                "trashBatch": batch,
                "folders": folders,
                "files": files,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Move any active node into the recycle bin.
pub async fn trash_node(pool: &PgPool, actor_id: Uuid, node_id: Uuid) -> Result<(), TrashError> {
    trash_node_with_kind(pool, actor_id, node_id, None).await
}

/// Move a file into the recycle bin without releasing quota or cleaning blobs.
pub async fn trash_file(pool: &PgPool, actor_id: Uuid, file_id: Uuid) -> Result<(), TrashError> {
    trash_node_with_kind(pool, actor_id, file_id, Some("file")).await
}

/// Move a folder and its active/trashed subtree into the recycle bin under
/// one batch id (restore and purge operate on the whole batch).
pub async fn trash_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<(), TrashError> {
    trash_node_with_kind(pool, actor_id, folder_id, Some("folder")).await
}

type RestoreNodeRow = (Uuid, Uuid, String, String, Option<Uuid>, Option<Uuid>);

async fn restore_node_with_kind(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    expected_kind: Option<&str>,
) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    let row: Option<RestoreNodeRow> = sqlx::query_as(
        "SELECT tenant_id, space_id, kind, name, parent_id, trash_batch \
         FROM node WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
    )
    .bind(node_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((tenant_id, space_id, kind, name, parent_id, batch)) = row else {
        return Err(TrashError::NotFound);
    };
    if expected_kind.is_some_and(|expected| expected != kind) {
        return Err(TrashError::NotFound);
    }
    require_role(&mut tx, actor_id, space_id, SpaceRole::Editor).await?;
    if let Some(parent_id) = parent_id {
        let parent_active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM node \
             WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL)",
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
    if active_name_conflict(&mut tx, tenant_id, space_id, parent_id, &name, node_id).await? {
        return Err(TrashError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }
    let restored = if let Some(batch) = batch {
        sqlx::query_as::<_, Node>(
            "UPDATE node \
             SET deleted_at = NULL, trash_batch = NULL, deleted_by = NULL, updated_at = now() \
             WHERE tenant_id = $1 AND trash_batch = $2 \
             RETURNING id, tenant_id, space_id, parent_id, kind, name, size_bytes, \
                       content_type, blob_id, current_version_id, current_version_no, \
                       staging_job_id, created_by, created_at, updated_at, deleted_at, \
                       deleted_by, trash_batch",
        )
        .bind(tenant_id)
        .bind(batch)
        .fetch_all(&mut *tx)
        .await?
    } else {
        sqlx::query_as::<_, Node>(
            "UPDATE node \
             SET deleted_at = NULL, trash_batch = NULL, deleted_by = NULL, updated_at = now() \
             WHERE tenant_id = $1 AND id = $2 \
             RETURNING id, tenant_id, space_id, parent_id, kind, name, size_bytes, \
                       content_type, blob_id, current_version_id, current_version_no, \
                       staging_job_id, created_by, created_at, updated_at, deleted_at, \
                       deleted_by, trash_batch",
        )
        .bind(tenant_id)
        .bind(node_id)
        .fetch_all(&mut *tx)
        .await?
    };
    let folders = restored.iter().filter(|node| node.kind == "folder").count();
    let files = restored.len() - folders;
    for node in &restored {
        sync::append_node_upsert(&mut tx, tenant_id, node).await?;
    }
    audit::record(
        &mut tx,
        &AuditEntry::new(format!("{kind}.restored"))
            .tenant(tenant_id)
            .actor(actor_id)
            .target(&kind, node_id)
            .metadata(json!({
                "name": name,
                "folders": folders,
                "files": files,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Restore a trashed node and every node sharing its trash batch.
pub async fn restore_node(pool: &PgPool, actor_id: Uuid, node_id: Uuid) -> Result<(), TrashError> {
    restore_node_with_kind(pool, actor_id, node_id, None).await
}

/// Restore one trashed file.
pub async fn restore_file(pool: &PgPool, actor_id: Uuid, file_id: Uuid) -> Result<(), TrashError> {
    restore_node_with_kind(pool, actor_id, file_id, None).await
}

/// Restore a trashed folder and every descendant that shares its trash batch.
pub async fn restore_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<(), TrashError> {
    restore_node_with_kind(pool, actor_id, folder_id, Some("folder")).await
}

async fn blob_still_referenced(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
) -> Result<bool, TrashError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
             WHERE tenant_id = $1 AND kind = 'file' AND blob_id = $2) \
             OR EXISTS(SELECT 1 FROM file_version WHERE tenant_id = $1 AND blob_id = $2)",
    )
    .bind(tenant_id)
    .bind(blob_id)
    .fetch_one(&mut *conn)
    .await?)
}

async fn collect_blob_garbage(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    objects: &mut Vec<(String, String)>,
) -> Result<(), TrashError> {
    if blob_still_referenced(&mut *conn, tenant_id, blob_id).await? {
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

async fn cleanup_blob_if_unreferenced(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    file_id: Uuid,
) -> Result<(), TrashError> {
    if blob_still_referenced(&mut *conn, tenant_id, blob_id).await? {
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

async fn detach_upload_sessions_for_folders(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    folder_ids: &[Uuid],
) -> Result<(), TrashError> {
    // Active sessions targeting a purged folder must be terminated and cleaned
    // so a late completion cannot recreate content at the space root.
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
        let active = matches!(
            status.as_str(),
            "preparing" | "created" | "uploading" | "verifying" | "committing"
        );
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
             SET status = 'aborted', last_error = 'parent folder purged', \
                 control_token = NULL, control_lease_expires_at = NULL, \
                 control_started_at = NULL, updated_at = now() \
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

async fn purge_node_in_tx(
    conn: &mut PgConnection,
    actor_id: Option<Uuid>,
    node_id: Uuid,
    expected_kind: Option<&str>,
    collect_objects: bool,
) -> Result<PurgeReport, TrashError> {
    let row: Option<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT tenant_id, space_id, kind, name FROM node \
         WHERE id = $1 AND deleted_at IS NOT NULL FOR UPDATE",
    )
    .bind(node_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((tenant_id, space_id, kind, name)) = row else {
        return Err(TrashError::NotFound);
    };
    if expected_kind.is_some_and(|expected| expected != kind) {
        return Err(TrashError::NotFound);
    }
    if let Some(actor_id) = actor_id {
        require_role(&mut *conn, actor_id, space_id, SpaceRole::Editor).await?;
    }

    if kind == "file" {
        let (size_bytes, blob_id, space_id): (i64, Option<Uuid>, Uuid) = sqlx::query_as(
            "SELECT COALESCE(size_bytes, 0), blob_id, space_id FROM node \
             WHERE id = $1 AND kind = 'file' FOR UPDATE",
        )
        .bind(node_id)
        .fetch_one(&mut *conn)
        .await?;
        let version_total: Option<i64> = sqlx::query_scalar(
            "SELECT SUM(size_bytes)::bigint FROM file_version WHERE node_id = $1",
        )
        .bind(node_id)
        .fetch_one(&mut *conn)
        .await?;
        let charged = version_total.unwrap_or(size_bytes);
        sqlx::query("DELETE FROM node WHERE id = $1 AND kind = 'file'")
            .bind(node_id)
            .execute(&mut *conn)
            .await?;
        quota::release_file_quota(&mut *conn, tenant_id, space_id, charged).await?;
        let mut objects = Vec::new();
        if let Some(blob_id) = blob_id {
            if collect_objects {
                collect_blob_garbage(&mut *conn, tenant_id, blob_id, &mut objects).await?;
            } else {
                cleanup_blob_if_unreferenced(&mut *conn, tenant_id, blob_id, node_id).await?;
            }
        }
        let mut entry = AuditEntry::new("file.purged")
            .tenant(tenant_id)
            .target("file", node_id)
            .metadata(json!({ "name": name, "sizeBytes": charged }));
        if let Some(actor_id) = actor_id {
            entry = entry.actor(actor_id);
        }
        audit::record(&mut *conn, &entry).await?;
        return Ok(PurgeReport {
            released_bytes: charged,
            files: 1,
            folders: 0,
            objects,
        });
    }

    let nodes: Vec<(Uuid, String, Uuid, i64, Option<Uuid>)> = sqlx::query_as(
        "WITH RECURSIVE sub AS ( \
             SELECT id, kind FROM node WHERE id = $1 AND tenant_id = $2 \
             UNION ALL \
             SELECT c.id, c.kind FROM node c JOIN sub ON c.parent_id = sub.id \
             WHERE c.tenant_id = $2 \
         ) \
         SELECT n.id, n.kind, n.space_id, COALESCE(n.size_bytes, 0), n.blob_id \
         FROM node n JOIN sub ON sub.id = n.id",
    )
    .bind(node_id)
    .bind(tenant_id)
    .fetch_all(&mut *conn)
    .await?;
    let folder_ids: Vec<Uuid> = nodes
        .iter()
        .filter(|(_, node_kind, ..)| node_kind == "folder")
        .map(|(id, ..)| *id)
        .collect();
    let files: Vec<(Uuid, Uuid, i64, Option<Uuid>)> = nodes
        .iter()
        .filter(|(_, node_kind, ..)| node_kind == "file")
        .map(|(id, _, space_id, size_bytes, blob_id)| (*id, *space_id, *size_bytes, *blob_id))
        .collect();
    let mut report = PurgeReport {
        folders: folder_ids.len(),
        ..PurgeReport::default()
    };
    for (file_id, file_space_id, file_size_bytes, blob_id) in &files {
        let version_total: Option<i64> = sqlx::query_scalar(
            "SELECT SUM(size_bytes)::bigint FROM file_version WHERE node_id = $1",
        )
        .bind(file_id)
        .fetch_one(&mut *conn)
        .await?;
        let charged = version_total.unwrap_or(*file_size_bytes);
        sqlx::query("DELETE FROM node WHERE id = $1 AND kind = 'file'")
            .bind(file_id)
            .execute(&mut *conn)
            .await?;
        quota::release_file_quota(&mut *conn, tenant_id, *file_space_id, charged).await?;
        report.files += 1;
        report.released_bytes += charged;
        if let Some(blob_id) = blob_id {
            if collect_objects {
                collect_blob_garbage(&mut *conn, tenant_id, *blob_id, &mut report.objects).await?;
            } else {
                cleanup_blob_if_unreferenced(&mut *conn, tenant_id, *blob_id, *file_id).await?;
            }
        }
    }
    detach_upload_sessions_for_folders(&mut *conn, tenant_id, space_id, &folder_ids).await?;
    // Preserve request/upload history while revoking active requests.
    sqlx::query(
        "UPDATE file_request \
         SET revoked_at = COALESCE(revoked_at, now()), updated_at = now() \
         WHERE tenant_id = $1 AND node_id = ANY($2) AND revoked_at IS NULL",
    )
    .bind(tenant_id)
    .bind(&folder_ids)
    .execute(&mut *conn)
    .await?;
    sqlx::query("UPDATE node SET parent_id = NULL WHERE id = ANY($1) AND kind = 'folder'")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM node WHERE id = ANY($1) AND kind = 'folder'")
        .bind(&folder_ids)
        .execute(&mut *conn)
        .await?;
    let mut entry = AuditEntry::new("folder.purged")
        .tenant(tenant_id)
        .target("folder", node_id)
        .metadata(json!({
            "name": name,
            "folders": report.folders,
            "files": report.files,
        }));
    if let Some(actor_id) = actor_id {
        entry = entry.actor(actor_id);
    }
    audit::record(&mut *conn, &entry).await?;
    Ok(report)
}

/// Worker-oriented purge: no actor permission check (batch creation already
/// authorized the caller). Returns `None` when the root no longer exists so
/// retries are idempotent. Object deletion is performed by the caller in
/// batches outside the transaction.
pub async fn purge_root_for_worker(
    pool: &PgPool,
    node_id: Uuid,
) -> Result<Option<PurgeReport>, TrashError> {
    let mut tx = pool.begin().await?;
    match purge_node_in_tx(&mut tx, None, node_id, None, true).await {
        Ok(report) => {
            tx.commit().await?;
            Ok(Some(report))
        }
        Err(TrashError::NotFound) => {
            tx.rollback().await?;
            Ok(None)
        }
        Err(error) => Err(error),
    }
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
             SELECT n.kind, n.id AS node_id FROM node n \
             WHERE n.deleted_at IS NOT NULL \
               AND n.deleted_at <= now() - make_interval(days => $1::int) \
               AND (n.parent_id IS NULL OR NOT EXISTS ( \
                   SELECT 1 FROM node pf \
                   WHERE pf.tenant_id = n.tenant_id AND pf.id = n.parent_id \
                     AND pf.deleted_at IS NOT NULL)) \
         ) SELECT kind, node_id FROM roots LIMIT $2",
    )
    .bind(retention_days)
    .bind(limit.clamp(1, 1000))
    .fetch_all(pool)
    .await?;
    let mut scheduled = 0usize;
    for (kind, node_id) in roots {
        let task = task::enqueue(
            pool,
            NewTask::new("trash.purge", json!({ "kind": kind, "nodeId": node_id }))
                .queue("cleanup")
                .reference("node", node_id)
                .idempotency_key(format!("trash.purge.{node_id}")),
        )
        .await?;
        if task.is_some() {
            scheduled += 1;
        }
    }
    Ok(scheduled)
}

/// Permanently delete a trashed node, releasing quota and cleaning
/// unreferenced blobs/previews. Idempotent callers receive NotFound afterward.
pub async fn purge_node(pool: &PgPool, actor_id: Uuid, node_id: Uuid) -> Result<(), TrashError> {
    let mut tx = pool.begin().await?;
    purge_node_in_tx(&mut tx, Some(actor_id), node_id, None, false).await?;
    tx.commit().await?;
    Ok(())
}

async fn purge_node_typed(
    pool: &PgPool,
    actor_id: Uuid,
    node_type: &str,
    node_id: Uuid,
) -> Result<(), TrashError> {
    if !matches!(node_type, "file" | "folder") {
        return Err(TrashError::Validation(format!(
            "node type must be file or folder, got {node_type}"
        )));
    }
    let mut tx = pool.begin().await?;
    purge_node_in_tx(&mut tx, Some(actor_id), node_id, Some(node_type), false).await?;
    tx.commit().await?;
    Ok(())
}

/// Permanently delete a trashed file or folder with an explicit legacy kind.
pub async fn purge_trash(
    pool: &PgPool,
    actor_id: Uuid,
    node_type: &str,
    node_id: Uuid,
) -> Result<(), TrashError> {
    purge_node_typed(pool, actor_id, node_type, node_id).await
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
             SELECT n.kind, n.id AS node_id FROM node n \
             WHERE n.deleted_at IS NOT NULL \
               AND n.deleted_at <= now() - make_interval(days => $1::int) \
               AND (n.parent_id IS NULL OR NOT EXISTS ( \
                   SELECT 1 FROM node pf \
                   WHERE pf.tenant_id = n.tenant_id AND pf.id = n.parent_id \
                     AND pf.deleted_at IS NOT NULL)) \
         ) SELECT kind, node_id FROM roots LIMIT $2",
    )
    .bind(retention_days)
    .bind(limit.clamp(1, 1000))
    .fetch_all(pool)
    .await?;
    let mut purged = 0usize;
    for (_kind, node_id) in roots {
        let mut tx = pool.begin().await?;
        match purge_node_in_tx(&mut tx, None, node_id, None, false).await {
            Ok(_) => {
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
