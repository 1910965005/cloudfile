//! Derived preview/thumbnail metadata, authorization lookup and lifecycle
//! helpers (architecture section 7, v0.5 roadmap stage 7).
//!
//! Preview bytes are never stored in PostgreSQL and are not exposed directly
//! through object storage credentials. The API checks file permissions first,
//! then serves an indexed preview through the storage adapter. Generation is
//! asynchronous on the `preview` task queue and executed by the isolated
//! preview worker crate.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use bytes::Bytes;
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
pub const PREVIEW_DEFAULT_PACK_MIN_ASSETS: usize = 32;
pub const PREVIEW_DEFAULT_PACK_MAX_ASSETS: usize = 256;
pub const PREVIEW_DEFAULT_PACK_MAX_BYTES: u64 = 64 * 1024 * 1024;
pub const PREVIEW_DEFAULT_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Pack sealing policy. A value of zero for `min_assets` disables packing and
/// keeps the single-object backend for all previews.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewPackSettings {
    pub min_assets: usize,
    pub max_assets: usize,
    pub max_bytes: u64,
}

impl Default for PreviewPackSettings {
    fn default() -> Self {
        Self {
            min_assets: PREVIEW_DEFAULT_PACK_MIN_ASSETS,
            max_assets: PREVIEW_DEFAULT_PACK_MAX_ASSETS,
            max_bytes: PREVIEW_DEFAULT_PACK_MAX_BYTES,
        }
    }
}

type CacheKey = (Uuid, i32, i64);

#[derive(Debug)]
struct PreviewCacheState {
    entries: HashMap<CacheKey, Bytes>,
    order: VecDeque<CacheKey>,
    used_bytes: usize,
}

/// Optional in-process LRU cache for ready preview bytes. PostgreSQL and
/// object storage remain the source of truth; cache misses fall through to
/// storage and cache entries are keyed by asset revision/time.
#[derive(Debug, Clone)]
pub struct PreviewCache {
    inner: Arc<Mutex<PreviewCacheState>>,
    max_bytes: usize,
}

impl PreviewCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(PreviewCacheState {
                entries: HashMap::new(),
                order: VecDeque::new(),
                used_bytes: 0,
            })),
            max_bytes,
        }
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn used_bytes(&self) -> usize {
        self.inner.lock().map(|state| state.used_bytes).unwrap_or(0)
    }

    fn cache_key(asset: &PreviewAsset) -> CacheKey {
        (
            asset.id,
            asset.revision,
            asset.updated_at.timestamp_micros(),
        )
    }

    fn get(&self, key: CacheKey) -> Option<Bytes> {
        if self.max_bytes == 0 {
            return None;
        }
        let mut state = self.inner.lock().ok()?;
        let bytes = state.entries.get(&key).cloned()?;
        if let Some(position) = state.order.iter().position(|existing| *existing == key) {
            state.order.remove(position);
        }
        state.order.push_back(key);
        Some(bytes)
    }

    fn insert(&self, key: CacheKey, bytes: Bytes) {
        if self.max_bytes == 0 || bytes.len() > self.max_bytes {
            return;
        }
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        if let Some(previous) = state.entries.remove(&key) {
            state.used_bytes = state.used_bytes.saturating_sub(previous.len());
            if let Some(position) = state.order.iter().position(|existing| *existing == key) {
                state.order.remove(position);
            }
        }
        while state.used_bytes.saturating_add(bytes.len()) > self.max_bytes {
            let Some(oldest) = state.order.pop_front() else {
                break;
            };
            if let Some(removed) = state.entries.remove(&oldest) {
                state.used_bytes = state.used_bytes.saturating_sub(removed.len());
            }
        }
        state.used_bytes = state.used_bytes.saturating_add(bytes.len());
        state.entries.insert(key, bytes);
        state.order.push_back(key);
    }

    pub fn invalidate_asset(&self, asset_id: Uuid) {
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        let removed_ids: Vec<CacheKey> = state
            .entries
            .keys()
            .filter(|key| key.0 == asset_id)
            .copied()
            .collect();
        for key in removed_ids {
            if let Some(removed) = state.entries.remove(&key) {
                state.used_bytes = state.used_bytes.saturating_sub(removed.len());
            }
            if let Some(position) = state.order.iter().position(|existing| *existing == key) {
                state.order.remove(position);
            }
        }
    }
}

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
pub struct PreviewPack {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub bucket: String,
    pub object_key: String,
    pub status: String,
    pub size_bytes: i64,
    pub checksum_algorithm: Option<String>,
    pub checksum_value: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub sealed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
struct PackCandidate {
    id: Uuid,
    storage_key: Option<String>,
    byte_length: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PackSealSummary {
    pub packs_sealed: usize,
    pub assets_packed: usize,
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

/// Resolve a trashed file for read-only preview access, limited to active
/// members of the owning space.
pub async fn get_trash_preview_for_file(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    variant: PreviewVariant,
    allow_retry: bool,
) -> Result<(File, PreviewAsset), PreviewError> {
    let file = sqlx::query_as::<_, File>(
        "SELECT n.id, n.tenant_id, n.space_id, n.parent_id, n.name, \
                COALESCE(n.size_bytes, 0) AS size_bytes, n.content_type, n.blob_id, \
                n.created_by, n.created_at, n.updated_at \
         FROM node n \
         JOIN space_member sm ON sm.space_id = n.space_id AND sm.tenant_id = n.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE n.id = $1 AND n.kind = 'file' AND n.deleted_at IS NOT NULL \
           AND sm.user_id = $2 AND u.status = 'active'",
    )
    .bind(file_id)
    .bind(actor_id)
    .fetch_optional(pool)
    .await?
    .ok_or(PreviewError::NotFound)?;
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

async fn read_preview_bytes(
    pool: &PgPool,
    storage: &S3Storage,
    cache: Option<&PreviewCache>,
    file: File,
    asset: PreviewAsset,
) -> Result<PreviewContent, PreviewError> {
    if asset.status != "ready" {
        return Err(PreviewError::NotReady);
    }
    let cache_key = PreviewCache::cache_key(&asset);
    if let Some(bytes) = cache.and_then(|cache| cache.get(cache_key)) {
        return Ok(PreviewContent { file, asset, bytes });
    }

    let bytes = if let Some(key) = asset.storage_key.as_deref() {
        let bucket = asset
            .storage_bucket
            .as_deref()
            .ok_or(PreviewError::NotReady)?;
        if bucket != storage.bucket() {
            return Err(PreviewError::Storage(StorageError::InvalidConfig(
                "preview asset is stored in a different bucket".to_owned(),
            )));
        }
        storage.get_object(key).await?
    } else if let (Some(pack_id), Some(offset), Some(length)) =
        (asset.pack_id, asset.pack_offset, asset.pack_length)
    {
        if offset < 0 || length < 0 {
            return Err(PreviewError::NotReady);
        }
        let pack = sqlx::query_as::<_, PreviewPack>(
            "SELECT id, tenant_id, bucket, object_key, status, size_bytes, \
                    checksum_algorithm, checksum_value, created_at, updated_at, sealed_at \
             FROM preview_pack WHERE tenant_id = $1 AND id = $2",
        )
        .bind(asset.tenant_id)
        .bind(pack_id)
        .fetch_optional(pool)
        .await?
        .ok_or(PreviewError::NotReady)?;
        if pack.bucket != storage.bucket() {
            return Err(PreviewError::Storage(StorageError::InvalidConfig(
                "preview pack is stored in a different bucket".to_owned(),
            )));
        }
        if length == 0 {
            Bytes::new()
        } else {
            let start = u64::try_from(offset).map_err(|_| PreviewError::NotReady)?;
            let length_u64 = u64::try_from(length).map_err(|_| PreviewError::NotReady)?;
            let end = start
                .checked_add(length_u64 - 1)
                .ok_or(PreviewError::NotReady)?;
            let bytes = storage
                .get_object_range(&pack.object_key, start, end)
                .await?;
            if i64::try_from(bytes.len()).unwrap_or(i64::MAX) != length {
                return Err(PreviewError::Storage(StorageError::InvalidResponse(
                    "preview pack range length does not match metadata".to_owned(),
                )));
            }
            bytes
        }
    } else {
        return Err(PreviewError::NotReady);
    };
    if let Some(cache) = cache {
        cache.insert(cache_key, bytes.clone());
    }
    Ok(PreviewContent { file, asset, bytes })
}

pub async fn trash_preview_bytes(
    pool: &PgPool,
    storage: &S3Storage,
    cache: Option<&PreviewCache>,
    actor_id: Uuid,
    file_id: Uuid,
    variant: PreviewVariant,
) -> Result<PreviewContent, PreviewError> {
    let (file, asset) = get_trash_preview_for_file(pool, actor_id, file_id, variant, false).await?;
    read_preview_bytes(pool, storage, cache, file, asset).await
}

pub async fn preview_bytes(
    pool: &PgPool,
    storage: &S3Storage,
    cache: Option<&PreviewCache>,
    actor_id: Uuid,
    file_id: Uuid,
    variant: PreviewVariant,
) -> Result<PreviewContent, PreviewError> {
    let (file, asset) = get_preview_for_file(pool, actor_id, file_id, variant, false).await?;
    read_preview_bytes(pool, storage, cache, file, asset).await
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
    pack_settings: &PreviewPackSettings,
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
    maybe_enqueue_pack_seal(&mut tx, tenant_id, asset.id, pack_settings).await?;
    tx.commit().await?;
    Ok(asset)
}

async fn maybe_enqueue_pack_seal(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    trigger_asset_id: Uuid,
    settings: &PreviewPackSettings,
) -> Result<(), PreviewError> {
    if settings.min_assets == 0 || settings.max_assets == 0 || settings.max_bytes == 0 {
        return Ok(());
    }
    let max_bytes = i64::try_from(settings.max_bytes).unwrap_or(i64::MAX);
    let eligible: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_asset \
         WHERE tenant_id = $1 AND status = 'ready' AND pack_id IS NULL \
           AND storage_key IS NOT NULL AND byte_length IS NOT NULL \
           AND byte_length >= 0 AND byte_length <= $2",
    )
    .bind(tenant_id)
    .bind(max_bytes)
    .fetch_one(&mut *conn)
    .await?;
    if eligible < i64::try_from(settings.min_assets).unwrap_or(i64::MAX) {
        return Ok(());
    }
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM task \
         WHERE kind = 'preview.pack.seal' AND status IN ('available', 'leased') \
           AND payload->>'tenantId' = $1)",
    )
    .bind(tenant_id.to_string())
    .fetch_one(&mut *conn)
    .await?;
    if active {
        return Ok(());
    }
    task::enqueue(
        &mut *conn,
        NewTask::new("preview.pack.seal", json!({ "tenantId": tenant_id }))
            .queue("preview")
            .reference("tenant", tenant_id)
            .idempotency_key(format!("preview.pack.seal.{tenant_id}.{trigger_asset_id}")),
    )
    .await?;
    Ok(())
}

fn checksum_parts(
    storage: &S3Storage,
    stored: &cloudfile_storage::CompleteResult,
) -> (Option<String>, Option<String>) {
    match storage.checksum_algorithm() {
        cloudfile_storage::ChecksumAlgorithm::Crc64Nvme => (
            Some("CRC64NVME".to_owned()),
            stored.checksum_crc64_nvme.clone(),
        ),
        cloudfile_storage::ChecksumAlgorithm::Crc32C => {
            (Some("CRC32C".to_owned()), stored.checksum_crc32_c.clone())
        }
        cloudfile_storage::ChecksumAlgorithm::Sha256 => {
            (Some("SHA-256".to_owned()), stored.checksum_sha256.clone())
        }
    }
}

async fn cleanup_pack_claim(
    pool: &PgPool,
    storage: &S3Storage,
    tenant_id: Uuid,
    pack_id: Uuid,
    token: Uuid,
    pack_key: &str,
) -> Result<(), PreviewError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE preview_asset \
         SET pack_claim_token = NULL, pack_claim_lease_expires_at = NULL, updated_at = now() \
         WHERE tenant_id = $1 AND pack_claim_token = $2 AND pack_id IS NULL",
    )
    .bind(tenant_id)
    .bind(token)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM preview_pack \
         WHERE id = $1 AND tenant_id = $2 AND status = 'open' AND claim_token = $3",
    )
    .bind(pack_id)
    .bind(tenant_id)
    .bind(token)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if let Err(error) = storage.delete_object(pack_key).await
        && !matches!(error, StorageError::NotFound(_))
    {
        tracing::warn!(
            pack_id = %pack_id,
            object_key = %pack_key,
            error = %error,
            "failed to delete abandoned preview pack object"
        );
    }
    Ok(())
}

async fn recover_expired_pack_claims(
    pool: &PgPool,
    storage: &S3Storage,
    tenant_id: Uuid,
) -> Result<(), PreviewError> {
    let expired: Vec<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, object_key, claim_token FROM preview_pack \
         WHERE tenant_id = $1 AND status = 'open' AND claim_token IS NOT NULL \
           AND claim_lease_expires_at <= now() \
         ORDER BY id LIMIT 100",
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;
    for (pack_id, object_key, claim_token) in expired {
        let mut tx = pool.begin().await?;
        let deleted = sqlx::query(
            "DELETE FROM preview_pack \
             WHERE id = $1 AND tenant_id = $2 AND status = 'open' \
               AND claim_token = $3 AND claim_lease_expires_at <= now()",
        )
        .bind(pack_id)
        .bind(tenant_id)
        .bind(claim_token)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if let Some(token) = claim_token {
            sqlx::query(
                "UPDATE preview_asset \
                 SET pack_claim_token = NULL, pack_claim_lease_expires_at = NULL, \
                     updated_at = now() \
                 WHERE tenant_id = $1 AND pack_claim_token = $2 AND pack_id IS NULL \
                   AND pack_claim_lease_expires_at <= now()",
            )
            .bind(tenant_id)
            .bind(token)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        if deleted == 1
            && let Err(error) = storage.delete_object(&object_key).await
            && !matches!(error, StorageError::NotFound(_))
        {
            tracing::warn!(
                pack_id = %pack_id,
                object_key = %object_key,
                error = %error,
                "failed to delete expired preview pack claim object"
            );
        }
    }
    sqlx::query(
        "UPDATE preview_asset \
         SET pack_claim_token = NULL, pack_claim_lease_expires_at = NULL, updated_at = now() \
         WHERE tenant_id = $1 AND pack_claim_token IS NOT NULL \
           AND pack_claim_lease_expires_at <= now() \
           AND NOT EXISTS ( \
               SELECT 1 FROM preview_pack p \
               WHERE p.tenant_id = $1 AND p.claim_token = preview_asset.pack_claim_token \
           )",
    )
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Seal ready single-object previews for a tenant into pack objects once the
/// configured threshold is reached. Candidate assets are claimed in a short
/// transaction with a lease token; all S3 reads/uploads run with no database
/// connection, transaction or row lock held, and finalization CAS-commits the
/// pack and asset metadata in a second short transaction.
pub async fn seal_ready_previews(
    pool: &PgPool,
    storage: &S3Storage,
    tenant_id: Uuid,
    settings: &PreviewPackSettings,
) -> Result<PackSealSummary, PreviewError> {
    let mut summary = PackSealSummary::default();
    if settings.min_assets == 0 || settings.max_assets == 0 || settings.max_bytes == 0 {
        return Ok(summary);
    }
    let max_assets = settings.max_assets.max(1);
    let max_bytes = i64::try_from(settings.max_bytes).unwrap_or(i64::MAX);
    let lease_seconds: i64 = 300;

    loop {
        recover_expired_pack_claims(pool, storage, tenant_id).await?;
        let mut tx = pool.begin().await?;
        let candidates = sqlx::query_as::<_, PackCandidate>(
            "SELECT id, storage_key, byte_length \
             FROM preview_asset \
             WHERE tenant_id = $1 AND status = 'ready' AND pack_id IS NULL \
               AND storage_key IS NOT NULL AND storage_bucket = $2 \
               AND byte_length IS NOT NULL AND byte_length >= 0 AND byte_length <= $3 \
               AND (pack_claim_token IS NULL OR pack_claim_lease_expires_at IS NULL \
                    OR pack_claim_lease_expires_at <= now()) \
             ORDER BY id \
             LIMIT $4 FOR UPDATE SKIP LOCKED",
        )
        .bind(tenant_id)
        .bind(storage.bucket())
        .bind(max_bytes)
        .bind(i64::try_from(max_assets).unwrap_or(i64::MAX))
        .fetch_all(&mut *tx)
        .await?;

        if candidates.len() < settings.min_assets {
            tx.rollback().await?;
            break;
        }

        let mut selected = Vec::new();
        let mut total_bytes = 0u64;
        for candidate in candidates {
            let length = u64::try_from(candidate.byte_length.unwrap_or(0)).unwrap_or(u64::MAX);
            if !selected.is_empty() && total_bytes.saturating_add(length) > settings.max_bytes {
                break;
            }
            total_bytes = total_bytes.saturating_add(length);
            selected.push(candidate);
        }
        if selected.len() < settings.min_assets {
            tx.rollback().await?;
            break;
        }
        if selected.len() > max_assets {
            selected.truncate(max_assets);
        }

        let token = Uuid::now_v7();
        let pack_id = Uuid::now_v7();
        let pack_key = format!("previews/packs/{tenant_id}/{pack_id}.pack");
        let lease_expires = Utc::now() + chrono::Duration::seconds(lease_seconds);
        let asset_ids: Vec<Uuid> = selected.iter().map(|candidate| candidate.id).collect();
        let claimed = sqlx::query(
            "UPDATE preview_asset \
             SET pack_claim_token = $2, pack_claim_lease_expires_at = $3, updated_at = now() \
             WHERE id = ANY($1) AND tenant_id = $4 AND status = 'ready' AND pack_id IS NULL \
               AND (pack_claim_token IS NULL OR pack_claim_lease_expires_at IS NULL \
                    OR pack_claim_lease_expires_at <= now())",
        )
        .bind(&asset_ids)
        .bind(token)
        .bind(lease_expires)
        .bind(tenant_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if claimed != selected.len() as u64 {
            tx.rollback().await?;
            continue;
        }
        sqlx::query(
            "INSERT INTO preview_pack \
             (id, tenant_id, bucket, object_key, status, size_bytes, \
              claim_token, claim_lease_expires_at, updated_at) \
             VALUES ($1, $2, $3, $4, 'open', 0, $5, $6, now())",
        )
        .bind(pack_id)
        .bind(tenant_id)
        .bind(storage.bucket())
        .bind(&pack_key)
        .bind(token)
        .bind(lease_expires)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        // Data plane: read single-object previews and build the pack with no
        // database transaction/row lock held.
        let mut pack_bytes = Vec::with_capacity(usize::try_from(total_bytes).unwrap_or(0));
        let mut placements = Vec::with_capacity(selected.len());
        let mut source_keys = Vec::with_capacity(selected.len());
        let build_result: Result<(), PreviewError> = async {
            for candidate in &selected {
                let key = candidate
                    .storage_key
                    .as_deref()
                    .ok_or(PreviewError::NotReady)?;
                let expected_length = candidate.byte_length.ok_or(PreviewError::NotReady)?;
                let bytes = storage.get_object(key).await?;
                if i64::try_from(bytes.len()).unwrap_or(i64::MAX) != expected_length {
                    return Err(PreviewError::Storage(StorageError::InvalidResponse(
                        "stored preview object length does not match metadata".to_owned(),
                    )));
                }
                let offset = i64::try_from(pack_bytes.len()).map_err(|_| {
                    PreviewError::Storage(StorageError::InvalidConfig(
                        "preview pack is too large".to_owned(),
                    ))
                })?;
                pack_bytes.extend_from_slice(&bytes);
                placements.push((candidate.id, offset, expected_length, key.to_owned()));
                source_keys.push(key.to_owned());
            }
            Ok(())
        }
        .await;
        if let Err(error) = build_result {
            cleanup_pack_claim(pool, storage, tenant_id, pack_id, token, &pack_key).await?;
            return Err(error);
        }

        let stored = match storage
            .put_object(&pack_key, Bytes::from(pack_bytes.clone()))
            .await
        {
            Ok(stored) => stored,
            Err(error) => {
                cleanup_pack_claim(pool, storage, tenant_id, pack_id, token, &pack_key).await?;
                return Err(PreviewError::Storage(error));
            }
        };
        let (checksum_algorithm, checksum_value) = checksum_parts(storage, &stored);
        let size_bytes = i64::try_from(pack_bytes.len()).map_err(|_| {
            PreviewError::Storage(StorageError::InvalidConfig(
                "preview pack is too large".to_owned(),
            ))
        })?;

        // Short finalize transaction with CAS on pack + asset claim token.
        let mut finalize_tx = pool.begin().await?;
        let persisted: Result<(), PreviewError> = async {
            let sealed = sqlx::query(
                "UPDATE preview_pack \
                 SET status = 'sealed', size_bytes = $2, checksum_algorithm = $3, \
                     checksum_value = $4, sealed_at = now(), updated_at = now(), \
                     claim_token = NULL, claim_lease_expires_at = NULL \
                 WHERE id = $1 AND tenant_id = $5 AND status = 'open' \
                   AND claim_token = $6",
            )
            .bind(pack_id)
            .bind(size_bytes)
            .bind(checksum_algorithm.as_deref())
            .bind(checksum_value.as_deref())
            .bind(tenant_id)
            .bind(token)
            .execute(&mut *finalize_tx)
            .await?
            .rows_affected();
            if sealed != 1 {
                return Err(PreviewError::Validation(
                    "preview pack claim was lost before finalization".to_owned(),
                ));
            }
            for (asset_id, offset, length, _) in &placements {
                let updated = sqlx::query(
                    "UPDATE preview_asset \
                     SET pack_id = $2, pack_offset = $3, pack_length = $4, \
                         storage_bucket = $5, storage_key = NULL, \
                         pack_claim_token = NULL, pack_claim_lease_expires_at = NULL, \
                         updated_at = now() \
                     WHERE id = $1 AND pack_id IS NULL AND pack_claim_token = $6 \
                       AND tenant_id = $7",
                )
                .bind(asset_id)
                .bind(pack_id)
                .bind(offset)
                .bind(length)
                .bind(storage.bucket())
                .bind(token)
                .bind(tenant_id)
                .execute(&mut *finalize_tx)
                .await?
                .rows_affected();
                if updated != 1 {
                    return Err(PreviewError::Validation(
                        "preview asset changed while sealing pack".to_owned(),
                    ));
                }
            }
            audit::record(
                &mut finalize_tx,
                &AuditEntry::new("preview.pack.sealed")
                    .tenant(tenant_id)
                    .target("preview_pack", pack_id)
                    .metadata(json!({
                        "assetCount": placements.len(),
                        "sizeBytes": size_bytes,
                        "bucket": storage.bucket(),
                        "objectKey": pack_key,
                    })),
            )
            .await?;
            Ok(())
        }
        .await;
        if let Err(error) = persisted {
            finalize_tx.rollback().await?;
            cleanup_pack_claim(pool, storage, tenant_id, pack_id, token, &pack_key).await?;
            return Err(error);
        }
        if let Err(error) = finalize_tx.commit().await {
            // Commit outcome is ambiguous; leave the claim to expire so
            // recovery either observes the sealed pack or reclaims it safely.
            return Err(error.into());
        }
        for key in source_keys {
            match storage.delete_object(&key).await {
                Ok(()) | Err(StorageError::NotFound(_)) => {}
                Err(error) => {
                    tracing::warn!(
                        object_key = %key,
                        error = %error,
                        "failed to delete single-object preview after pack seal"
                    );
                }
            }
        }
        summary.packs_sealed += 1;
        summary.assets_packed += placements.len();
    }
    Ok(summary)
}

/// Delete a pack row and its object when no preview assets reference it.
pub async fn gc_pack_if_empty(
    pool: &PgPool,
    storage: &S3Storage,
    pack_id: Uuid,
) -> Result<bool, PreviewError> {
    let mut tx = pool.begin().await?;
    let pack = sqlx::query_as::<_, PreviewPack>(
        "SELECT id, tenant_id, bucket, object_key, status, size_bytes, \
                checksum_algorithm, checksum_value, created_at, updated_at, sealed_at \
         FROM preview_pack WHERE id = $1 FOR UPDATE",
    )
    .bind(pack_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(pack) = pack else {
        tx.commit().await?;
        return Ok(false);
    };
    let has_assets: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM preview_asset WHERE pack_id = $1)")
            .bind(pack_id)
            .fetch_one(&mut *tx)
            .await?;
    let active_claim: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM preview_pack \
         WHERE id = $1 AND status = 'open' AND claim_token IS NOT NULL \
           AND claim_lease_expires_at > now())",
    )
    .bind(pack_id)
    .fetch_one(&mut *tx)
    .await?;
    if has_assets || active_claim {
        tx.commit().await?;
        return Ok(false);
    }
    if pack.bucket != storage.bucket() {
        return Err(PreviewError::Storage(StorageError::InvalidConfig(
            "preview pack is stored in a different bucket".to_owned(),
        )));
    }
    sqlx::query("DELETE FROM preview_pack WHERE id = $1")
        .bind(pack_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    match storage.delete_object(&pack.object_key).await {
        Ok(()) | Err(StorageError::NotFound(_)) => {}
        Err(error) => {
            tracing::warn!(
                pack_id = %pack.id,
                object_key = %pack.object_key,
                error = %error,
                "failed to delete empty preview pack object"
            );
        }
    }
    Ok(true)
}

/// Clean up all empty/orphan packs in bounded batches. Safe to call from
/// maintenance sweeps or operator commands.
pub async fn gc_empty_packs(pool: &PgPool, storage: &S3Storage) -> Result<usize, PreviewError> {
    let mut removed = 0usize;
    loop {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT p.id FROM preview_pack p \
             WHERE NOT EXISTS (SELECT 1 FROM preview_asset a WHERE a.pack_id = p.id) \
               AND NOT (p.status = 'open' AND p.claim_token IS NOT NULL \
                        AND p.claim_lease_expires_at > now()) \
             ORDER BY p.id LIMIT 200",
        )
        .fetch_all(pool)
        .await?;
        if ids.is_empty() {
            break;
        }
        for id in ids {
            if gc_pack_if_empty(pool, storage, id).await? {
                removed += 1;
            }
        }
    }
    Ok(removed)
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
    let rows = sqlx::query_as::<_, (Uuid, Option<String>, Option<String>, Option<Uuid>)>(
        "SELECT id, storage_bucket, storage_key, pack_id FROM preview_asset \
         WHERE source_blob_id = $1",
    )
    .bind(blob_id)
    .fetch_all(pool)
    .await?;
    let mut pack_ids = std::collections::BTreeSet::new();
    for (_, bucket, key, pack_id) in &rows {
        if let Some(pack_id) = pack_id {
            pack_ids.insert(*pack_id);
        }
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
    for pack_id in pack_ids {
        gc_pack_if_empty(pool, storage, pack_id).await?;
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_cache_evicts_by_lru_and_supports_invalidation() {
        let cache = PreviewCache::new(8);
        let asset_id = Uuid::now_v7();
        let first = (asset_id, 1, 100);
        let second = (Uuid::now_v7(), 1, 100);
        cache.insert(first, Bytes::from_static(b"1234"));
        cache.insert(second, Bytes::from_static(b"5678"));
        assert_eq!(cache.used_bytes(), 8);
        assert!(cache.get(first).is_some());
        cache.insert((Uuid::now_v7(), 1, 100), Bytes::from_static(b"abcd"));
        assert!(cache.get(second).is_none());
        assert_eq!(cache.used_bytes(), 8);
        cache.invalidate_asset(asset_id);
        assert!(cache.get(first).is_none());
        assert_eq!(cache.used_bytes(), 4);
        let disabled = PreviewCache::new(0);
        disabled.insert(first, Bytes::from_static(b"1234"));
        assert!(disabled.get(first).is_none());
    }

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
