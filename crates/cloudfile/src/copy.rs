//! File copy (stage 11): duplicates logical metadata, blob bytes and quota
//! accounting into a target folder within the same tenant.

use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use cloudfile_storage::{S3Storage, StorageError};

use crate::{
    metadata::{self, File, MetadataError},
    quota,
    spaces::{self, SpaceError, SpaceRole},
    tags,
};

type CopiedBlob = (Uuid, String, Option<String>, Option<String>, Option<String>);

#[derive(Debug)]
pub enum CopyError {
    Database(sqlx::Error),
    Storage(StorageError),
    Metadata(MetadataError),
    Space(SpaceError),
    Quota(quota::QuotaError),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
    QuotaExceeded(String),
}

impl From<sqlx::Error> for CopyError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<StorageError> for CopyError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<MetadataError> for CopyError {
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

impl From<SpaceError> for CopyError {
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

impl From<quota::QuotaError> for CopyError {
    fn from(error: quota::QuotaError) -> Self {
        match error {
            quota::QuotaError::Database(error) => Self::Database(error),
            quota::QuotaError::Validation(message) => Self::Validation(message),
            quota::QuotaError::NotFound => Self::NotFound,
        }
    }
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Storage(error) => write!(f, "storage error: {error}"),
            Self::Metadata(error) => write!(f, "metadata error: {error}"),
            Self::Space(error) => write!(f, "space error: {error}"),
            Self::Quota(error) => write!(f, "quota error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
            Self::QuotaExceeded(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CopyError {}

fn validate_copy_name(name: &str) -> Result<String, CopyError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 255
        || trimmed.contains('/')
        || trimmed.contains('\0')
    {
        return Err(CopyError::Validation(
            "name must be 1-255 characters without slashes or NUL".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

async fn ensure_active_folder(
    pool: &PgPool,
    tenant_id: Uuid,
    space_id: Uuid,
    parent_id: Uuid,
) -> Result<(), CopyError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE id = $1 AND tenant_id = $2 AND space_id = $3 AND kind = 'folder' \
           AND deleted_at IS NULL)",
    )
    .bind(parent_id)
    .bind(tenant_id)
    .bind(space_id)
    .fetch_one(pool)
    .await?;
    if !exists {
        return Err(CopyError::NotFound);
    }
    Ok(())
}

/// Copy a file into a target folder in the same tenant (same or another space
/// where the actor has editor permission). Returns the new file metadata.
#[allow(clippy::too_many_arguments)]
pub async fn copy_file(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    file_id: Uuid,
    target_space_id: Option<Uuid>,
    target_parent_id: Option<Uuid>,
    target_name: Option<&str>,
    default_quota_bytes: i64,
) -> Result<File, CopyError> {
    let source = metadata::get_file(pool, actor_id, file_id).await?;
    let target_space_id = target_space_id.unwrap_or(source.space_id);
    let target_space =
        sqlx::query_as::<_, (Uuid, Uuid)>("SELECT tenant_id, id FROM space WHERE id = $1")
            .bind(target_space_id)
            .fetch_optional(pool)
            .await?
            .ok_or(CopyError::NotFound)?;
    if target_space.0 != source.tenant_id {
        return Err(CopyError::NotFound);
    }
    let role =
        spaces::space_role_for_user(pool.acquire().await?.as_mut(), target_space_id, actor_id)
            .await?
            .ok_or(CopyError::NotFound)?;
    if role < SpaceRole::Editor {
        return Err(CopyError::Forbidden);
    }
    if let Some(parent_id) = target_parent_id {
        ensure_active_folder(pool, source.tenant_id, target_space_id, parent_id).await?;
    }
    let name = validate_copy_name(target_name.unwrap_or(&source.name))?;

    // Copy object bytes before opening the metadata transaction; cleanup on failure.
    let mut copied_blob: Option<CopiedBlob> = None;
    if let Some(blob_id) = source.blob_id {
        let blob =
            sqlx::query_as::<_, (String, String, i64, Option<String>, Option<String>, String)>(
                "SELECT bucket, object_key, size_bytes, checksum_algorithm, checksum_value, status \
             FROM blob WHERE id = $1 AND tenant_id = $2",
            )
            .bind(blob_id)
            .bind(source.tenant_id)
            .fetch_optional(pool)
            .await?
            .ok_or(CopyError::NotFound)?;
        if blob.5 != "committed" {
            return Err(CopyError::NotFound);
        }
        if blob.0 != storage.bucket() {
            return Err(CopyError::Storage(StorageError::InvalidConfig(
                "source blob is stored in a different bucket".to_owned(),
            )));
        }
        let new_blob_id = Uuid::now_v7();
        let new_key = format!("blobs/{new_blob_id}");
        if let Err(copy_error) = storage.copy_object(&blob.1, &new_key).await {
            tracing::warn!(
                error = %copy_error,
                source = %blob.1,
                "CopyObject failed; falling back to GET/PUT copy"
            );
            let bytes = storage.get_object(&blob.1).await?;
            if i64::try_from(bytes.len()).unwrap_or(-1) != blob.2 {
                return Err(CopyError::Storage(StorageError::InvalidResponse(
                    "source object length does not match blob metadata".to_owned(),
                )));
            }
            if let Err(error) = storage.put_object(&new_key, bytes).await {
                return Err(CopyError::Storage(error));
            }
        }
        copied_blob = Some((new_blob_id, new_key, blob.3, blob.4, Some(blob.0)));
    }

    let result: Result<File, CopyError> = async {
        let mut tx = pool.begin().await?;
        // Ensure/lock quota ledger row first.
        let locked = sqlx::query(
            "INSERT INTO space_quota (space_id, tenant_id, quota_bytes) \
             VALUES ($1, $2, $3) ON CONFLICT (space_id) DO NOTHING",
        )
        .bind(target_space_id)
        .bind(source.tenant_id)
        .bind(default_quota_bytes.max(1))
        .execute(&mut *tx)
        .await?;
        let _ = locked;
        let (quota_bytes, used_bytes, reserved_bytes): (i64, i64, i64) = sqlx::query_as(
            "SELECT quota_bytes, used_bytes, reserved_bytes FROM space_quota \
             WHERE space_id = $1 FOR UPDATE",
        )
        .bind(target_space_id)
        .fetch_one(&mut *tx)
        .await?;
        if source.size_bytes > 0 {
            let projected =
                i128::from(used_bytes) + i128::from(reserved_bytes) + i128::from(source.size_bytes);
            if projected > i128::from(quota_bytes) {
                return Err(CopyError::QuotaExceeded(format!(
                    "space quota exceeded: {} bytes requested, {} bytes remaining",
                    source.size_bytes,
                    (i128::from(quota_bytes) - i128::from(used_bytes) - i128::from(reserved_bytes))
                        .max(0)
                )));
            }
        }
        if let Some((new_blob_id, new_key, checksum_algorithm, checksum_value, bucket)) =
            copied_blob.as_ref()
        {
            sqlx::query(
                "INSERT INTO blob \
                 (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
                  checksum_value, content_type, status, created_by) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'committed', $9)",
            )
            .bind(new_blob_id)
            .bind(source.tenant_id)
            .bind(bucket.as_deref().unwrap_or(storage.bucket()))
            .bind(new_key)
            .bind(source.size_bytes)
            .bind(checksum_algorithm.as_deref())
            .bind(checksum_value.as_deref())
            .bind(source.content_type.as_deref())
            .bind(actor_id)
            .execute(&mut *tx)
            .await?;
        }
        let file = metadata::create_file_in_transaction(
            &mut tx,
            actor_id,
            target_space_id,
            target_parent_id,
            &name,
            source.content_type.as_deref(),
            source.size_bytes,
            copied_blob.as_ref().map(|(id, _, _, _, _)| *id),
        )
        .await?;
        tags::copy_node_tags_conn(&mut tx, Some(actor_id), file_id, file.id, target_space_id)
            .await?;
        if source.size_bytes > 0 {
            sqlx::query(
                "UPDATE space_quota SET used_bytes = used_bytes + $2, updated_at = now() \
                 WHERE space_id = $1",
            )
            .bind(target_space_id)
            .bind(source.size_bytes)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO quota_ledger \
                 (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
                 VALUES ($1, $2, $3, NULL, 'settle', $4)",
            )
            .bind(Uuid::now_v7())
            .bind(source.tenant_id)
            .bind(target_space_id)
            .bind(source.size_bytes)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(file)
    }
    .await;

    if result.is_err()
        && let Some((_, new_key, _, _, _)) = copied_blob.as_ref()
    {
        let _ = storage.delete_object(new_key).await;
    }
    result
}

#[allow(dead_code)]
fn _quota_marker(_: quota::SpaceQuota) {}

#[allow(dead_code)]
fn _json_marker() -> serde_json::Value {
    json!({})
}
