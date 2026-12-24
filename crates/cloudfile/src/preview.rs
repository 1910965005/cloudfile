//! Derived preview/thumbnail metadata, authorization lookup and lifecycle
//! helpers (architecture section 7, v0.5 roadmap stage 7).
//!
//! Preview bytes are never stored in PostgreSQL and are not exposed directly
//! through object storage credentials. The API checks file permissions first,
//! then serves an indexed preview through the storage adapter. Generation is
//! asynchronous on the `preview` task queue and executed by the isolated
//! preview worker crate.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use cloudfile_storage::{S3Storage, StorageError};

use crate::{
    audit::{self, AuditEntry},
    metadata::{self, File, MetadataError},
    task::{self, NewTask},
};

pub const PREVIEW_SPEC_VERSION: i32 = 1;
pub const PREVIEW_GENERATOR_VERSION: i32 = 1;
pub const PREVIEW_MAX_SOURCE_BYTES: i64 = 32 * 1024 * 1024;
pub const PREVIEW_MAX_SOURCE_PIXELS: u64 = 64_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewVariant {
    Sm,
    Md,
}

impl PreviewVariant {
    pub fn parse(value: &str) -> Result<Self, PreviewError> {
        match value.trim() {
            "sm" => Ok(Self::Sm),
            "md" => Ok(Self::Md),
            other => Err(PreviewError::Validation(format!(
                "preview variant must be sm or md, got {other}"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
        }
    }

    pub fn max_edge(self) -> u32 {
        match self {
            Self::Sm => 256,
            Self::Md => 1024,
        }
    }
}

#[derive(Debug)]
pub enum PreviewError {
    Database(sqlx::Error),
    Storage(StorageError),
    Metadata(MetadataError),
    Validation(String),
    NotFound,
    Unsupported,
    NotReady,
}

impl From<sqlx::Error> for PreviewError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<StorageError> for PreviewError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<MetadataError> for PreviewError {
    fn from(error: MetadataError) -> Self {
        match error {
            MetadataError::Database(error) => Self::Database(error),
            MetadataError::Validation(message) => Self::Validation(message),
            MetadataError::NotFound => Self::NotFound,
            MetadataError::Forbidden => Self::NotFound,
            MetadataError::Conflict(message) => Self::Validation(message),
        }
    }
}

impl std::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Storage(error) => write!(f, "storage error: {error}"),
            Self::Metadata(error) => write!(f, "metadata error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Unsupported => f.write_str("preview is not supported for this file"),
            Self::NotReady => f.write_str("preview is not ready"),
        }
    }
}

impl std::error::Error for PreviewError {}

#[derive(Debug, Clone, FromRow)]
pub struct PreviewAsset {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub source_blob_id: Uuid,
    pub variant: String,
    pub spec_version: i32,
    pub generator_version: i32,
    pub status: String,
    pub content_type: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub byte_length: Option<i64>,
    pub checksum_algorithm: Option<String>,
    pub checksum_value: Option<String>,
    pub storage_bucket: Option<String>,
    pub storage_key: Option<String>,
    pub pack_id: Option<Uuid>,
    pub pack_offset: Option<i64>,
    pub pack_length: Option<i64>,
    pub error: Option<String>,
    pub revision: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub generated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct PreviewSource {
    pub tenant_id: Uuid,
    pub bucket: String,
    pub object_key: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct PreviewOutput {
    pub content_type: String,
    pub width: i32,
    pub height: i32,
    pub byte_length: i64,
    pub storage_bucket: String,
    pub storage_key: String,
    pub checksum_algorithm: Option<String>,
    pub checksum_value: Option<String>,
}

#[derive(Debug)]
pub struct PreviewContent {
    pub file: File,
    pub asset: PreviewAsset,
    pub bytes: bytes::Bytes,
}

const SELECT_ASSET_BY_KEY_FOR_UPDATE_SQL: &str = "SELECT id, tenant_id, source_blob_id, variant, spec_version, \
                   generator_version, status, content_type, width, height, byte_length, \
                   checksum_algorithm, checksum_value, storage_bucket, storage_key, pack_id, \
                   pack_offset, pack_length, error, revision, created_at, updated_at, generated_at \
     FROM preview_asset \
     WHERE source_blob_id = $1 AND variant = $2 \
       AND spec_version = $3 AND generator_version = $4 FOR UPDATE";

const UPDATE_ASSET_RETRY_SQL: &str = "UPDATE preview_asset \
     SET status = 'pending', error = NULL, revision = revision + 1, updated_at = now() \
     WHERE id = $1 RETURNING id, tenant_id, source_blob_id, variant, spec_version, \
                   generator_version, status, content_type, width, height, byte_length, \
                   checksum_algorithm, checksum_value, storage_bucket, storage_key, pack_id, \
                   pack_offset, pack_length, error, revision, created_at, updated_at, generated_at";

const INSERT_ASSET_SQL: &str = "INSERT INTO preview_asset \
     (id, tenant_id, source_blob_id, variant, spec_version, generator_version, status) \
     VALUES ($1, $2, $3, $4, $5, $6, 'pending') RETURNING id, tenant_id, source_blob_id, variant, spec_version, \
                   generator_version, status, content_type, width, height, byte_length, \
                   checksum_algorithm, checksum_value, storage_bucket, storage_key, pack_id, \
                   pack_offset, pack_length, error, revision, created_at, updated_at, generated_at";

const UPDATE_ASSET_GENERATING_SQL: &str = "UPDATE preview_asset \
     SET status = 'generating', error = NULL, updated_at = now() \
     WHERE id = $1 RETURNING id, tenant_id, source_blob_id, variant, spec_version, \
                   generator_version, status, content_type, width, height, byte_length, \
                   checksum_algorithm, checksum_value, storage_bucket, storage_key, pack_id, \
                   pack_offset, pack_length, error, revision, created_at, updated_at, generated_at";

const UPDATE_ASSET_READY_SQL: &str = "UPDATE preview_asset \
     SET status = 'ready', content_type = $2, width = $3, height = $4, \
         byte_length = $5, checksum_algorithm = $6, checksum_value = $7, \
         storage_bucket = $8, storage_key = $9, error = NULL, \
         generated_at = now(), updated_at = now() \
     WHERE id = $1 AND status = 'generating' RETURNING id, tenant_id, source_blob_id, variant, spec_version, \
                   generator_version, status, content_type, width, height, byte_length, \
                   checksum_algorithm, checksum_value, storage_bucket, storage_key, pack_id, \
                   pack_offset, pack_length, error, revision, created_at, updated_at, generated_at";

pub fn is_previewable_content_type(content_type: Option<&str>, name: &str) -> bool {
    let normalized = content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(
        normalized.as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif"
    ) {
        return true;
    }
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(extension.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif")
}

pub fn preview_object_key(blob_id: Uuid, variant: PreviewVariant, extension: &str) -> String {
    format!("previews/{blob_id}/{}.{}", variant.as_str(), extension)
}

async fn enqueue_generation_task(
    conn: &mut PgConnection,
    asset: &PreviewAsset,
) -> Result<(), PreviewError> {
    task::enqueue(
        &mut *conn,
        NewTask::new(
            "preview.generate",
            json!({
                "blobId": asset.source_blob_id,
                "variant": asset.variant,
                "specVersion": asset.spec_version,
                "generatorVersion": asset.generator_version,
            }),
        )
        .queue("preview")
        .reference("preview_asset", asset.id)
        .idempotency_key(format!("preview.generate.{}.{}", asset.id, asset.revision)),
    )
    .await?;
    Ok(())
}

async fn find_asset_for_update(
    conn: &mut PgConnection,
    blob_id: Uuid,
    variant: PreviewVariant,
) -> Result<Option<PreviewAsset>, PreviewError> {
    Ok(
        sqlx::query_as::<_, PreviewAsset>(SELECT_ASSET_BY_KEY_FOR_UPDATE_SQL)
            .bind(blob_id)
            .bind(variant.as_str())
            .bind(PREVIEW_SPEC_VERSION)
            .bind(PREVIEW_GENERATOR_VERSION)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

async fn ensure_generation_task(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    variant: PreviewVariant,
    allow_retry: bool,
) -> Result<PreviewAsset, PreviewError> {
    if let Some(asset) = find_asset_for_update(&mut *conn, blob_id, variant).await? {
        if asset.status == "ready" {
            return Ok(asset);
        }
        if (asset.status == "failed" || asset.status == "stale") && allow_retry {
            let updated = sqlx::query_as::<_, PreviewAsset>(UPDATE_ASSET_RETRY_SQL)
                .bind(asset.id)
                .fetch_one(&mut *conn)
                .await?;
            enqueue_generation_task(&mut *conn, &updated).await?;
            return Ok(updated);
        }
        if asset.status == "pending" || asset.status == "generating" {
            enqueue_generation_task(&mut *conn, &asset).await?;
        }
        return Ok(asset);
    }

    let asset = sqlx::query_as::<_, PreviewAsset>(INSERT_ASSET_SQL)
        .bind(Uuid::now_v7())
        .bind(tenant_id)
        .bind(blob_id)
        .bind(variant.as_str())
        .bind(PREVIEW_SPEC_VERSION)
        .bind(PREVIEW_GENERATOR_VERSION)
        .fetch_one(&mut *conn)
        .await?;
    enqueue_generation_task(&mut *conn, &asset).await?;
    Ok(asset)
}

/// Enqueue the small thumbnail task when a previewable file is committed.
pub async fn enqueue_for_upload(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    content_type: Option<&str>,
    name: &str,
) -> Result<(), PreviewError> {
    if !is_previewable_content_type(content_type, name) {
        return Ok(());
    }
    ensure_generation_task(conn, tenant_id, blob_id, PreviewVariant::Sm, false).await?;
    Ok(())
}

/// Resolve a file for preview access, authorize the actor and ensure the
/// requested variant has metadata/task enqueued when absent.
pub async fn get_preview_for_file(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    variant: PreviewVariant,
    allow_retry: bool,
) -> Result<(File, PreviewAsset), PreviewError> {
    let file = metadata::get_file(pool, actor_id, file_id).await?;
    let blob_id = file.blob_id.ok_or(PreviewError::Unsupported)?;
    if !is_previewable_content_type(file.content_type.as_deref(), &file.name) {
        return Err(PreviewError::Unsupported);
    }
    let mut tx = pool.begin().await?;
    let asset =
        ensure_generation_task(&mut tx, file.tenant_id, blob_id, variant, allow_retry).await?;
    tx.commit().await?;
    Ok((file, asset))
}

pub async fn preview_bytes(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    file_id: Uuid,
    variant: PreviewVariant,
) -> Result<PreviewContent, PreviewError> {
    let (file, asset) = get_preview_for_file(pool, actor_id, file_id, variant, false).await?;
    if asset.status != "ready" {
        return Err(PreviewError::NotReady);
    }
    let bucket = asset
        .storage_bucket
        .as_deref()
        .ok_or(PreviewError::NotReady)?;
    let key = asset.storage_key.as_deref().ok_or(PreviewError::NotReady)?;
    if bucket != storage.bucket() {
        return Err(PreviewError::Storage(StorageError::InvalidConfig(
            "preview asset is stored in a different bucket".to_owned(),
        )));
    }
    let bytes = storage.get_object(key).await?;
    Ok(PreviewContent { file, asset, bytes })
}

/// When a source blob is deleted, mark all derived preview rows stale and
/// enqueue a cleanup task in the same transaction.
pub async fn mark_blob_previews_stale(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
) -> Result<(), PreviewError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM preview_asset \
         WHERE tenant_id = $1 AND source_blob_id = $2)",
    )
    .bind(tenant_id)
    .bind(blob_id)
    .fetch_one(&mut *conn)
    .await?;
    if !exists {
        return Ok(());
    }
    sqlx::query(
        "UPDATE preview_asset \
         SET status = 'stale', error = NULL, updated_at = now() \
         WHERE tenant_id = $1 AND source_blob_id = $2 AND status <> 'stale'",
    )
    .bind(tenant_id)
    .bind(blob_id)
    .execute(&mut *conn)
    .await?;
    task::enqueue(
        &mut *conn,
        NewTask::new("preview.cleanup", json!({ "blobId": blob_id }))
            .queue("preview")
            .reference("blob", blob_id)
            .idempotency_key(format!("preview.cleanup.{blob_id}")),
    )
    .await?;
    Ok(())
}

/// Claim a preview asset for generation. Returns `None` when the task is
/// already satisfied or the asset no longer exists.
pub async fn claim_preview_generation(
    pool: &PgPool,
    blob_id: Uuid,
    variant: PreviewVariant,
    spec_version: i32,
    generator_version: i32,
) -> Result<Option<PreviewAsset>, PreviewError> {
    let mut tx = pool.begin().await?;
    let asset = sqlx::query_as::<_, PreviewAsset>(SELECT_ASSET_BY_KEY_FOR_UPDATE_SQL)
        .bind(blob_id)
        .bind(variant.as_str())
        .bind(spec_version)
        .bind(generator_version)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(asset) = asset else {
        tx.commit().await?;
        return Ok(None);
    };
    if asset.status == "ready" {
        tx.commit().await?;
        return Ok(None);
    }
    if asset.status == "stale" {
        tx.commit().await?;
        return Ok(None);
    }
    let claimed = sqlx::query_as::<_, PreviewAsset>(UPDATE_ASSET_GENERATING_SQL)
        .bind(asset.id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(claimed))
}

pub async fn load_preview_source(
    pool: &PgPool,
    blob_id: Uuid,
) -> Result<PreviewSource, PreviewError> {
    sqlx::query_as::<_, PreviewSource>(
        "SELECT tenant_id, bucket, object_key, size_bytes, content_type, status \
         FROM blob WHERE id = $1",
    )
    .bind(blob_id)
    .fetch_optional(pool)
    .await?
    .ok_or(PreviewError::NotFound)
}

pub async fn complete_preview_generation(
    pool: &PgPool,
    tenant_id: Uuid,
    asset_id: Uuid,
    output: &PreviewOutput,
) -> Result<PreviewAsset, PreviewError> {
    let mut tx = pool.begin().await?;
    let asset = sqlx::query_as::<_, PreviewAsset>(UPDATE_ASSET_READY_SQL)
        .bind(asset_id)
        .bind(&output.content_type)
        .bind(output.width)
        .bind(output.height)
        .bind(output.byte_length)
        .bind(output.checksum_algorithm.as_deref())
        .bind(output.checksum_value.as_deref())
        .bind(&output.storage_bucket)
        .bind(&output.storage_key)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(PreviewError::NotReady)?;
    audit::record(
        &mut tx,
        &AuditEntry::new("preview.generated")
            .tenant(tenant_id)
            .target("preview_asset", asset.id)
            .metadata(json!({
                "sourceBlobId": asset.source_blob_id,
                "variant": asset.variant,
                "contentType": asset.content_type,
                "width": asset.width,
                "height": asset.height,
                "byteLength": asset.byte_length,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(asset)
}

pub async fn fail_preview_generation(
    pool: &PgPool,
    asset_id: Uuid,
    error: &str,
) -> Result<(), PreviewError> {
    sqlx::query(
        "UPDATE preview_asset \
         SET status = 'failed', error = $2, updated_at = now() \
         WHERE id = $1 AND status IN ('pending', 'generating')",
    )
    .bind(asset_id)
    .bind(error)
    .execute(pool)
    .await?;
    Ok(())
}

/// Delete all single-object preview bytes for a blob and remove their index
/// rows. The operation is idempotent and safe to retry from the task queue.
pub async fn cleanup_previews_for_blob(
    pool: &PgPool,
    storage: &S3Storage,
    blob_id: Uuid,
) -> Result<usize, PreviewError> {
    let rows = sqlx::query_as::<_, (Uuid, Option<String>, Option<String>)>(
        "SELECT id, storage_bucket, storage_key FROM preview_asset \
         WHERE source_blob_id = $1",
    )
    .bind(blob_id)
    .fetch_all(pool)
    .await?;
    for (_, bucket, key) in &rows {
        if let (Some(bucket), Some(key)) = (bucket.as_deref(), key.as_deref()) {
            if bucket != storage.bucket() {
                return Err(PreviewError::Storage(StorageError::InvalidConfig(
                    "preview asset is stored in a different bucket".to_owned(),
                )));
            }
            match storage.delete_object(key).await {
                Ok(()) | Err(StorageError::NotFound(_)) => {}
                Err(error) => return Err(PreviewError::Storage(error)),
            }
        }
    }
    let deleted = sqlx::query("DELETE FROM preview_asset WHERE source_blob_id = $1")
        .bind(blob_id)
        .execute(pool)
        .await?
        .rows_affected() as usize;
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_and_previewable_types_are_validated() {
        assert_eq!(PreviewVariant::parse("sm").expect("sm").max_edge(), 256);
        assert_eq!(PreviewVariant::parse("md").expect("md").max_edge(), 1024);
        assert!(matches!(
            PreviewVariant::parse("lg"),
            Err(PreviewError::Validation(_))
        ));
        assert!(is_previewable_content_type(Some("image/png"), "a.bin"));
        assert!(is_previewable_content_type(
            Some("image/jpeg; charset=binary"),
            "a"
        ));
        assert!(is_previewable_content_type(None, "photo.webp"));
        assert!(!is_previewable_content_type(
            Some("text/plain"),
            "readme.txt"
        ));
        assert!(!is_previewable_content_type(None, "archive.zip"));
    }
}
