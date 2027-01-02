//! File version history (stage 11 / v0.8): all retained versions are recorded
//! in `file_version`; `file` keeps current blob/version pointers for fast reads.
//! Restoring an old version creates a new version (linear, auditable history).
//! All retained versions are counted against space quota in this phase.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    metadata::{self, File, MetadataError, NodeRef},
    preview::{self, PreviewError},
    spaces::{SpaceError, SpaceRole},
    sync::{self, SyncError},
    task::{self, NewTask},
    upload::UploadError,
};

#[derive(Debug)]
pub enum VersionError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
    QuotaExceeded(String),
}

impl From<sqlx::Error> for VersionError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<MetadataError> for VersionError {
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

impl From<SyncError> for VersionError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Database(error) => Self::Database(error),
            SyncError::Metadata(error) => Self::from(error),
            SyncError::Space(error) => Self::from_space(error),
            SyncError::Validation(message) => Self::Validation(message),
            SyncError::InvalidCursor => Self::Validation("invalid sync cursor".to_owned()),
            SyncError::InvalidPageToken => Self::Validation("invalid page token".to_owned()),
            SyncError::ResetRequired => Self::Validation("sync reset required".to_owned()),
        }
    }
}

impl VersionError {
    fn from_space(error: SpaceError) -> Self {
        match error {
            SpaceError::Database(error) => Self::Database(error),
            SpaceError::Validation(message) => Self::Validation(message),
            SpaceError::NotFound => Self::NotFound,
            SpaceError::Forbidden => Self::Forbidden,
            SpaceError::Conflict(message) => Self::Conflict(message),
        }
    }
}

impl From<PreviewError> for VersionError {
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

impl From<VersionError> for UploadError {
    fn from(error: VersionError) -> Self {
        match error {
            VersionError::Database(error) => Self::Database(error),
            VersionError::Validation(message) => Self::Validation(message),
            VersionError::NotFound => Self::NotFound,
            VersionError::Forbidden => Self::Forbidden,
            VersionError::Conflict(message) => Self::Conflict(message),
            VersionError::QuotaExceeded(message) => Self::QuotaExceeded(message),
        }
    }
}

impl std::fmt::Display for VersionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
            Self::QuotaExceeded(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for VersionError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionSettings {
    pub enabled: bool,
    pub max_versions_per_file: i64,
    pub retention_days: i64,
}

impl Default for VersionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_versions_per_file: 10,
            retention_days: 90,
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct VersionView {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub file_id: Uuid,
    pub version_no: i32,
    pub blob_id: Option<Uuid>,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub checksum_algorithm: Option<String>,
    pub checksum_value: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub source: String,
    pub restored_from_version_id: Option<Uuid>,
    pub is_pinned: bool,
    pub label: Option<String>,
    pub is_current: bool,
}

#[derive(Debug, Clone)]
pub struct VersionDownload {
    pub file: File,
    pub version: VersionView,
    pub bucket: String,
    pub object_key: Option<String>,
}

async fn fetch_file_tx(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    file_id: Uuid,
) -> Result<File, VersionError> {
    sqlx::query_as::<_, File>(
        "SELECT id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                content_type, blob_id, created_by, created_at, updated_at \
         FROM node WHERE id = $1 AND tenant_id = $2 AND kind = 'file' AND deleted_at IS NULL",
    )
    .bind(file_id)
    .bind(tenant_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(VersionError::NotFound)
}

async fn fetch_version_by_id(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    file_id: Uuid,
    version_id: Uuid,
) -> Result<VersionView, VersionError> {
    sqlx::query_as::<_, VersionView>(
        "SELECT v.id, v.tenant_id, v.node_id AS file_id, v.version_no, v.blob_id, \
                v.size_bytes, v.content_type, v.checksum_algorithm, v.checksum_value, \
                v.created_by, u.display_name AS created_by_name, v.created_at, v.source, \
                v.restored_from_version_id, v.is_pinned, v.label, \
                (v.id = f.current_version_id OR (f.current_version_id IS NULL AND v.version_no = f.current_version_no)) AS is_current \
         FROM file_version v \
         JOIN node f ON f.id = v.node_id AND f.tenant_id = v.tenant_id AND f.kind = 'file' \
         LEFT JOIN app_user u ON u.id = v.created_by AND u.tenant_id = v.tenant_id \
         WHERE v.tenant_id = $1 AND v.node_id = $2 AND v.id = $3",
    )
    .bind(tenant_id)
    .bind(file_id)
    .bind(version_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(VersionError::NotFound)
}

/// Create a new version from a completed upload targeting an existing file.
#[allow(clippy::too_many_arguments)]
pub async fn commit_upload_version(
    conn: &mut PgConnection,
    actor_id: Uuid,
    file_id: Uuid,
    tenant_id: Uuid,
    expected_space_id: Uuid,
    blob_id: Uuid,
    size_bytes: i64,
    content_type: Option<&str>,
    checksum_algorithm: &str,
    checksum_value: Option<&str>,
) -> Result<(File, i32), VersionError> {
    let existing = sqlx::query_as::<_, File>(
        "SELECT id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                content_type, blob_id, created_by, created_at, updated_at \
         FROM node WHERE id = $1 AND tenant_id = $2 AND kind = 'file' AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(file_id)
    .bind(tenant_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(VersionError::NotFound)?;
    if existing.space_id != expected_space_id {
        return Err(VersionError::Conflict(
            "target file moved to another space while upload was in progress".to_owned(),
        ));
    }
    let previous_version_no: Option<i32> = sqlx::query_scalar(
        "SELECT current_version_no FROM node WHERE id = $1 AND tenant_id = $2 AND kind = 'file'",
    )
    .bind(file_id)
    .bind(tenant_id)
    .fetch_one(&mut *conn)
    .await?;
    let version_no: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version_no), 0)::int + 1 FROM file_version \
         WHERE tenant_id = $1 AND node_id = $2",
    )
    .bind(tenant_id)
    .bind(file_id)
    .fetch_one(&mut *conn)
    .await?;
    let version_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO file_version \
         (id, tenant_id, node_id, version_no, blob_id, size_bytes, content_type, \
          checksum_algorithm, checksum_value, created_by, source) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'upload')",
    )
    .bind(version_id)
    .bind(tenant_id)
    .bind(file_id)
    .bind(version_no)
    .bind(blob_id)
    .bind(size_bytes)
    .bind(content_type)
    .bind(checksum_algorithm)
    .bind(checksum_value)
    .bind(actor_id)
    .execute(&mut *conn)
    .await?;
    let file = sqlx::query_as::<_, File>(
        "UPDATE node \
         SET blob_id = $2, size_bytes = $3, content_type = $4, \
             current_version_id = $5, current_version_no = $6, updated_at = now() \
         WHERE id = $1 AND kind = 'file' \
         RETURNING id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                   content_type, blob_id, created_by, created_at, updated_at",
    )
    .bind(file_id)
    .bind(blob_id)
    .bind(size_bytes)
    .bind(content_type)
    .bind(version_id)
    .bind(version_no)
    .fetch_one(&mut *conn)
    .await?;
    sync::append_file_upsert(conn, tenant_id, &file).await?;
    audit::record(
        &mut *conn,
        &AuditEntry::new("file.version_created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file", file_id)
            .metadata(json!({
                "versionId": version_id,
                "versionNo": version_no,
                "previousVersionNo": previous_version_no,
                "blobId": blob_id,
                "sizeBytes": size_bytes,
                "source": "upload",
            })),
    )
    .await?;
    Ok((file, version_no))
}

/// List versions of a file visible to the actor.
pub async fn list_versions(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<Vec<VersionView>, VersionError> {
    let file = metadata::get_file(pool, actor_id, file_id).await?;
    let rows = sqlx::query_as::<_, VersionView>(
        "SELECT v.id, v.tenant_id, v.node_id AS file_id, v.version_no, v.blob_id, \
                v.size_bytes, v.content_type, v.checksum_algorithm, v.checksum_value, \
                v.created_by, u.display_name AS created_by_name, v.created_at, v.source, \
                v.restored_from_version_id, v.is_pinned, v.label, \
                (v.id = f.current_version_id OR (f.current_version_id IS NULL AND v.version_no = f.current_version_no)) AS is_current \
         FROM file_version v \
         JOIN node f ON f.id = v.node_id AND f.tenant_id = v.tenant_id AND f.kind = 'file' \
         LEFT JOIN app_user u ON u.id = v.created_by AND u.tenant_id = v.tenant_id \
         WHERE v.tenant_id = $1 AND v.node_id = $2 \
         ORDER BY v.version_no DESC \
         LIMIT $3 OFFSET $4",
    )
    .bind(file.tenant_id)
    .bind(file.id)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_version(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    version_id: Uuid,
) -> Result<VersionView, VersionError> {
    let file = metadata::get_file(pool, actor_id, file_id).await?;
    let mut conn = pool.acquire().await?;
    fetch_version_by_id(&mut conn, file.tenant_id, file_id, version_id).await
}

async fn require_editor(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
) -> Result<File, VersionError> {
    let file = metadata::get_file(pool, actor_id, file_id).await?;
    let role = metadata::effective_role(pool, actor_id, NodeRef::File(file_id)).await?;
    if role < SpaceRole::Editor {
        return Err(VersionError::Forbidden);
    }
    Ok(file)
}

async fn adjust_used_quota(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    delta: i64,
    default_space_quota_bytes: i64,
) -> Result<(), VersionError> {
    if delta == 0 {
        return Ok(());
    }
    let default_quota = default_space_quota_bytes.max(1);
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes) \
         VALUES ($1, $2, $3) ON CONFLICT (space_id) DO NOTHING",
    )
    .bind(space_id)
    .bind(tenant_id)
    .bind(default_quota)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE space_quota \
         SET used_bytes = GREATEST(0, used_bytes + $2), updated_at = now() \
         WHERE space_id = $1",
    )
    .bind(space_id)
    .bind(delta)
    .execute(&mut *conn)
    .await?;
    let (kind, amount) = if delta > 0 {
        ("settle", delta)
    } else {
        ("release", delta)
    };
    sqlx::query(
        "INSERT INTO quota_ledger (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
         VALUES ($1, $2, $3, NULL, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(space_id)
    .bind(kind)
    .bind(amount)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn reserve_restore_quota(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    bytes: i64,
    default_space_quota_bytes: i64,
) -> Result<(), VersionError> {
    if bytes <= 0 {
        return adjust_used_quota(conn, tenant_id, space_id, 0, default_space_quota_bytes).await;
    }
    let default_quota = default_space_quota_bytes.max(1);
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes) \
         VALUES ($1, $2, $3) ON CONFLICT (space_id) DO NOTHING",
    )
    .bind(space_id)
    .bind(tenant_id)
    .bind(default_quota)
    .execute(&mut *conn)
    .await?;
    let (quota, used, reserved): (i64, i64, i64) = sqlx::query_as(
        "SELECT quota_bytes, used_bytes, reserved_bytes FROM space_quota \
         WHERE space_id = $1 FOR UPDATE",
    )
    .bind(space_id)
    .fetch_one(&mut *conn)
    .await?;
    let projected = i128::from(used) + i128::from(reserved) + i128::from(bytes);
    if projected > i128::from(quota) {
        return Err(VersionError::QuotaExceeded(format!(
            "space quota exceeded: {} bytes requested, {} bytes available",
            bytes,
            (i128::from(quota) - i128::from(used) - i128::from(reserved)).max(0)
        )));
    }
    adjust_used_quota(conn, tenant_id, space_id, bytes, default_space_quota_bytes).await
}

async fn cleanup_blob_if_unreferenced(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
) -> Result<(), VersionError> {
    let still_referenced: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node WHERE tenant_id = $1 AND kind = 'file' AND blob_id = $2) \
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

async fn insert_restored_version(
    conn: &mut PgConnection,
    actor_id: Uuid,
    file: &File,
    source_version: &VersionView,
) -> Result<(File, i32), VersionError> {
    let previous_version_no: Option<i32> =
        sqlx::query_scalar("SELECT current_version_no FROM node WHERE id = $1 AND kind = 'file'")
            .bind(file.id)
            .fetch_one(&mut *conn)
            .await?;
    let version_no: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version_no), 0)::int + 1 FROM file_version \
         WHERE tenant_id = $1 AND node_id = $2",
    )
    .bind(file.tenant_id)
    .bind(file.id)
    .fetch_one(&mut *conn)
    .await?;
    let version_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO file_version \
         (id, tenant_id, node_id, version_no, blob_id, size_bytes, content_type, \
          checksum_algorithm, checksum_value, created_by, source, restored_from_version_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'restore', $11)",
    )
    .bind(version_id)
    .bind(file.tenant_id)
    .bind(file.id)
    .bind(version_no)
    .bind(source_version.blob_id)
    .bind(source_version.size_bytes)
    .bind(source_version.content_type.as_deref())
    .bind(source_version.checksum_algorithm.as_deref())
    .bind(source_version.checksum_value.as_deref())
    .bind(actor_id)
    .bind(source_version.id)
    .execute(&mut *conn)
    .await?;
    let updated = sqlx::query_as::<_, File>(
        "UPDATE node \
         SET blob_id = $2, size_bytes = $3, content_type = $4, \
             current_version_id = $5, current_version_no = $6, updated_at = now() \
         WHERE id = $1 AND kind = 'file' \
         RETURNING id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                   content_type, blob_id, created_by, created_at, updated_at",
    )
    .bind(file.id)
    .bind(source_version.blob_id)
    .bind(source_version.size_bytes)
    .bind(source_version.content_type.as_deref())
    .bind(version_id)
    .bind(version_no)
    .fetch_one(&mut *conn)
    .await?;
    sync::append_file_upsert(conn, file.tenant_id, &updated).await?;
    audit::record(
        &mut *conn,
        &AuditEntry::new("file.version_restored")
            .tenant(file.tenant_id)
            .actor(actor_id)
            .target("file", file.id)
            .metadata(json!({
                "versionId": version_id,
                "versionNo": version_no,
                "restoredFromVersionId": source_version.id,
                "restoredFromVersionNo": source_version.version_no,
                "previousVersionNo": previous_version_no,
            })),
    )
    .await?;
    Ok((updated, version_no))
}

/// Restore an old version by creating a new current version that references
/// the old content; history stays linear and restorable.
pub async fn restore_version(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    version_id: Uuid,
    default_space_quota_bytes: i64,
) -> Result<(File, i32), VersionError> {
    let file = require_editor(pool, actor_id, file_id).await?;
    let mut tx = pool.begin().await?;
    let current = fetch_file_tx(&mut tx, file.tenant_id, file.id).await?;
    let source = fetch_version_by_id(&mut tx, file.tenant_id, file.id, version_id).await?;
    reserve_restore_quota(
        &mut tx,
        file.tenant_id,
        current.space_id,
        source.size_bytes,
        default_space_quota_bytes,
    )
    .await?;
    let result = insert_restored_version(&mut tx, actor_id, &current, &source).await?;
    tx.commit().await?;
    Ok(result)
}

async fn delete_version_tx(
    conn: &mut PgConnection,
    actor_id: Option<Uuid>,
    audit_action: &str,
    reason: &str,
    file_id: Uuid,
    version_id: Uuid,
    default_space_quota_bytes: i64,
) -> Result<(), VersionError> {
    // Lock the parent file and version; current versions are never deletable.
    let (tenant_id, space_id, current_version_id): (Uuid, Uuid, Option<Uuid>) = sqlx::query_as(
        "SELECT tenant_id, space_id, current_version_id FROM node \
         WHERE id = $1 AND kind = 'file' AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(file_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(VersionError::NotFound)?;
    let version = fetch_version_by_id(&mut *conn, tenant_id, file_id, version_id).await?;
    let current_version_no: Option<i32> =
        sqlx::query_scalar("SELECT current_version_no FROM node WHERE id = $1 AND kind = 'file'")
            .bind(file_id)
            .fetch_one(&mut *conn)
            .await?;
    let is_current = current_version_id == Some(version.id)
        || (current_version_id.is_none() && current_version_no == Some(version.version_no));
    if is_current || version.is_current {
        return Err(VersionError::Conflict(
            "the current version cannot be deleted".to_owned(),
        ));
    }
    if version.is_pinned {
        return Err(VersionError::Conflict(
            "pinned versions must be unpinned before deletion".to_owned(),
        ));
    }
    let shared: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM share_link \
         WHERE pinned_version_id = $1 AND revoked_at IS NULL \
           AND (expires_at IS NULL OR expires_at > now()))",
    )
    .bind(version_id)
    .fetch_one(&mut *conn)
    .await?;
    if shared {
        return Err(VersionError::Conflict(
            "version is pinned by an active share link".to_owned(),
        ));
    }
    sqlx::query("DELETE FROM file_version WHERE id = $1 AND tenant_id = $2")
        .bind(version_id)
        .bind(tenant_id)
        .execute(&mut *conn)
        .await?;
    adjust_used_quota(
        conn,
        tenant_id,
        space_id,
        -version.size_bytes,
        default_space_quota_bytes,
    )
    .await?;
    if let Some(blob_id) = version.blob_id {
        cleanup_blob_if_unreferenced(conn, tenant_id, blob_id).await?;
    }
    let mut entry = AuditEntry::new(audit_action)
        .tenant(tenant_id)
        .target("file", file_id)
        .metadata(json!({
            "versionId": version.id,
            "versionNo": version.version_no,
            "blobId": version.blob_id,
            "sizeBytes": version.size_bytes,
            "reason": reason,
        }));
    if let Some(actor_id) = actor_id {
        entry = entry.actor(actor_id);
    }
    audit::record(&mut *conn, &entry).await?;
    Ok(())
}

/// Delete a non-current historical version (releases its logical quota and
/// cleans effectively-unreferenced blobs/previews).
pub async fn delete_version(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    version_id: Uuid,
    default_space_quota_bytes: i64,
) -> Result<(), VersionError> {
    require_editor(pool, actor_id, file_id).await?;
    let mut tx = pool.begin().await?;
    delete_version_tx(
        &mut tx,
        Some(actor_id),
        "file.version_deleted",
        "manual",
        file_id,
        version_id,
        default_space_quota_bytes,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Resolve version bytes metadata for download and record an audit entry.
pub async fn version_download(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    version_id: Uuid,
) -> Result<VersionDownload, VersionError> {
    version_download_with_deduper(pool, actor_id, file_id, version_id, None).await
}

/// Resolve version bytes metadata for download, optionally deduplicating
/// `file.version_downloaded` audit entries within the configured window.
pub async fn version_download_with_deduper(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    version_id: Uuid,
    deduper: Option<&audit::AccessAuditDeduper>,
) -> Result<VersionDownload, VersionError> {
    let file = metadata::get_file(pool, actor_id, file_id).await?;
    let mut conn = pool.acquire().await?;
    let version = fetch_version_by_id(&mut conn, file.tenant_id, file_id, version_id).await?;
    let (bucket, object_key) = match version.blob_id {
        Some(blob_id) => {
            let row: Option<(String, String, String)> = sqlx::query_as(
                "SELECT bucket, object_key, status FROM blob \
                 WHERE id = $1 AND tenant_id = $2",
            )
            .bind(blob_id)
            .bind(file.tenant_id)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((bucket, object_key, status)) = row else {
                return Err(VersionError::NotFound);
            };
            if status != "committed" {
                return Err(VersionError::NotFound);
            }
            (bucket, Some(object_key))
        }
        None => {
            if version.size_bytes > 0 {
                return Err(VersionError::NotFound);
            }
            ("".to_owned(), None)
        }
    };
    let should_audit = match deduper {
        Some(deduper) => {
            deduper
                .should_record(
                    file.tenant_id,
                    actor_id,
                    version.id,
                    "file.version_downloaded",
                )
                .await
        }
        None => true,
    };
    if should_audit {
        audit::record(
            &mut conn,
            &AuditEntry::new("file.version_downloaded")
                .tenant(file.tenant_id)
                .actor(actor_id)
                .target("file", file.id)
                .metadata(json!({
                    "versionId": version.id,
                    "versionNo": version.version_no,
                })),
        )
        .await?;
    }
    Ok(VersionDownload {
        file,
        version,
        bucket,
        object_key,
    })
}

/// Prune historical versions beyond the count/age policy. Current and pinned
/// versions are always kept; trashed files keep their versions until purge.
pub async fn prune_versions(
    pool: &PgPool,
    settings: VersionSettings,
    default_space_quota_bytes: i64,
    limit: i64,
) -> Result<usize, VersionError> {
    if !settings.enabled {
        return Ok(0);
    }
    let candidate_ids: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "WITH ranked AS ( \
             SELECT v.id, v.node_id AS file_id, v.version_no, v.created_at, v.is_pinned, \
                    f.current_version_id, f.current_version_no, \
                    ROW_NUMBER() OVER (PARTITION BY v.node_id ORDER BY v.version_no DESC) AS rn \
             FROM file_version v \
             JOIN node f ON f.id = v.node_id AND f.tenant_id = v.tenant_id AND f.kind = 'file' \
             WHERE f.deleted_at IS NULL AND f.trash_batch IS NULL \
         ) \
         SELECT r.file_id, r.id FROM ranked r \
         WHERE r.version_no <> COALESCE(r.current_version_no, 0) \
           AND r.id <> COALESCE(r.current_version_id, '00000000-0000-0000-0000-000000000000'::uuid) \
           AND NOT r.is_pinned \
           AND NOT EXISTS ( \
               SELECT 1 FROM share_link sl \
               WHERE sl.pinned_version_id = r.id AND sl.revoked_at IS NULL \
                 AND (sl.expires_at IS NULL OR sl.expires_at > now())) \
           AND (r.rn > $1 OR r.created_at < now() - make_interval(days => $2::int)) \
         ORDER BY r.created_at ASC LIMIT $3",
    )
    .bind(settings.max_versions_per_file.clamp(1, 10_000))
    .bind(i32::try_from(settings.retention_days.clamp(1, 3650)).unwrap_or(90))
    .bind(limit.clamp(1, 1000))
    .fetch_all(pool)
    .await?;
    let mut pruned = 0usize;
    for (file_id, version_id) in candidate_ids {
        let mut tx = pool.begin().await?;
        match delete_version_tx(
            &mut tx,
            None,
            "file.version_pruned",
            "retention_policy",
            file_id,
            version_id,
            default_space_quota_bytes,
        )
        .await
        {
            Ok(()) => {
                tx.commit().await?;
                pruned += 1;
            }
            Err(VersionError::NotFound | VersionError::Conflict(_)) => {
                tx.rollback().await?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(pruned)
}

/// Count retained versions for a file (used by CLI `stat` and detail views).
pub async fn count_versions(pool: &PgPool, file_id: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*)::bigint FROM file_version WHERE node_id = $1")
        .bind(file_id)
        .fetch_one(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_and_clamps() {
        let settings = VersionSettings::default();
        assert!(settings.enabled);
        assert_eq!(settings.max_versions_per_file, 10);
        assert_eq!(settings.retention_days, 90);
    }
}
