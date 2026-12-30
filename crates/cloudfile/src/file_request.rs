//! File requests / drop links (v0.8 7.3): authenticated owners create a
//! tokenized request scoped to one folder; anonymous visitors can submit
//! files through the regular upload session state machine without browsing
//! the target folder or other files.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use cloudfile_storage::S3Storage;

use crate::{
    audit::{self, AuditEntry},
    identity::hash_token,
    metadata::{self, MetadataError, NodeRef},
    spaces::{self, SpaceError, SpaceRole},
    upload::{self, CreateUpload, UploadError, UploadSettings},
};

const DEFAULT_MAX_FILES: i32 = 100;
const DEFAULT_MAX_TOTAL_BYTES: i64 = 1024 * 1024 * 1024;
const ABSOLUTE_MAX_FILE_BYTES: i64 = 100 * 1024 * 1024;
const MAX_BATCH_BYTES: i64 = 10 * 1024 * 1024 * 1024;

#[derive(Debug)]
pub enum FileRequestError {
    Database(sqlx::Error),
    Storage(cloudfile_storage::StorageError),
    Upload(UploadError),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
    TooLarge(String),
    QuotaExceeded(String),
    RequestTimeout(String),
}

impl From<sqlx::Error> for FileRequestError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<cloudfile_storage::StorageError> for FileRequestError {
    fn from(error: cloudfile_storage::StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<UploadError> for FileRequestError {
    fn from(error: UploadError) -> Self {
        match error {
            UploadError::Database(error) => Self::Database(error),
            UploadError::Storage(error) => Self::Storage(error),
            UploadError::Metadata(error) => Self::from_metadata(error),
            UploadError::Validation(message) => Self::Validation(message),
            UploadError::NotFound => Self::NotFound,
            UploadError::Forbidden => Self::Forbidden,
            UploadError::Conflict(message)
            | UploadError::InProgress(message)
            | UploadError::StateConflict(message) => Self::Conflict(message),
            UploadError::QuotaExceeded(message) => Self::QuotaExceeded(message),
            UploadError::RequestTimeout(message) => Self::RequestTimeout(message),
        }
    }
}

impl FileRequestError {
    fn from_metadata(error: MetadataError) -> Self {
        match error {
            MetadataError::Database(error) => Self::Database(error),
            MetadataError::Validation(message) => Self::Validation(message),
            MetadataError::NotFound => Self::NotFound,
            MetadataError::Forbidden => Self::Forbidden,
            MetadataError::Conflict(message) => Self::Conflict(message),
        }
    }
}

impl std::fmt::Display for FileRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Storage(error) => write!(f, "storage error: {error}"),
            Self::Upload(error) => write!(f, "upload error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("file request not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
            Self::TooLarge(message) => f.write_str(message),
            Self::QuotaExceeded(message) => f.write_str(message),
            Self::RequestTimeout(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for FileRequestError {}

#[derive(Debug, Clone, FromRow)]
pub struct FileRequest {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub node_id: Option<Uuid>,
    pub token_hash: String,
    pub token_prefix: String,
    pub title: String,
    pub description: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub max_files: i32,
    pub max_total_bytes: i64,
    pub max_file_bytes: i64,
    pub allowed_content_types: Option<Vec<String>>,
    pub uploaded_files: i32,
    pub uploaded_bytes: i64,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
struct PublicRequestLock {
    node_id: Option<Uuid>,
    revoked_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    max_files: i32,
    max_total_bytes: i64,
    uploaded_files: i32,
    uploaded_bytes: i64,
}

const COLUMNS: &str = "id, tenant_id, space_id, node_id, token_hash, token_prefix, title, \
    description, expires_at, revoked_at, max_files, max_total_bytes, max_file_bytes, \
    allowed_content_types, uploaded_files, uploaded_bytes, created_by, created_at, updated_at, \
    last_used_at";

#[derive(Debug, Clone)]
pub struct CreateFileRequestInput {
    pub folder_id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub max_files: Option<i32>,
    pub max_total_bytes: Option<i64>,
    pub max_file_bytes: Option<i64>,
    pub allowed_content_types: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct PublicUploadSession {
    pub upload_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PublicUploadResult {
    pub file_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub uploaded_files: i32,
    pub uploaded_bytes: i64,
}

fn random_token() -> Result<String, FileRequestError> {
    let mut bytes = [0_u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| FileRequestError::Validation(format!("random failed: {error}")))?;
    Ok(format!("fr_{}", URL_SAFE_NO_PAD.encode(bytes)))
}

fn normalize_content_type(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase())
}

fn content_type_allowed(allowed: &[String], content_type: Option<&str>) -> bool {
    if allowed.is_empty() {
        return true;
    }
    let Some(content_type) = content_type else {
        return false;
    };
    let content_type = content_type.to_ascii_lowercase();
    allowed.iter().any(|pattern| {
        let pattern = pattern.to_ascii_lowercase();
        pattern == "*"
            || pattern == content_type
            || pattern
                .strip_suffix("/*")
                .is_some_and(|prefix| content_type.starts_with(&format!("{prefix}/")))
    })
}

fn valid_content_type_token(token: &str) -> bool {
    !token.is_empty()
        && token.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#' | b'$' | b'&' | b'^' | b'_' | b'.' | b'+' | b'-'
                )
        })
}

fn validate_allowed_content_types(
    values: Option<Vec<String>>,
) -> Result<Option<Vec<String>>, FileRequestError> {
    let Some(values) = values else {
        return Ok(None);
    };
    if values.is_empty() {
        return Err(FileRequestError::Validation(
            "allowedContentTypes must contain at least one content type".to_owned(),
        ));
    }
    let mut normalized = Vec::with_capacity(values.len());
    for raw in values {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 200 {
            return Err(FileRequestError::Validation(
                "allowedContentTypes entries must be 1-200 characters".to_owned(),
            ));
        }
        let lower = trimmed.to_ascii_lowercase();
        let pattern = if lower == "*" || lower == "*/*" {
            "*".to_owned()
        } else {
            let Some((kind, subtype)) = lower.split_once('/') else {
                return Err(FileRequestError::Validation(format!(
                    "allowedContentTypes entry is invalid: {raw}"
                )));
            };
            let valid = valid_content_type_token(kind)
                && (subtype == "*" || valid_content_type_token(subtype));
            if !valid {
                return Err(FileRequestError::Validation(format!(
                    "allowedContentTypes entry is invalid: {raw}"
                )));
            }
            lower
        };
        normalized.push(pattern);
    }
    Ok(Some(normalized))
}

async fn ensure_manage(
    pool: &PgPool,
    actor_id: Uuid,
    request: &FileRequest,
) -> Result<(), FileRequestError> {
    if request.created_by == Some(actor_id) {
        return Ok(());
    }
    let is_admin: Option<bool> = sqlx::query_scalar(
        "SELECT is_platform_admin FROM app_user WHERE id = $1 AND status = 'active'",
    )
    .bind(actor_id)
    .fetch_optional(pool)
    .await?;
    if is_admin == Some(true) {
        return Ok(());
    }
    let role = spaces::space_role_for_user(&mut *pool.acquire().await?, request.space_id, actor_id)
        .await
        .map_err(|error| FileRequestError::Validation(error.to_string()))?;
    if role.is_some_and(|role| role >= SpaceRole::Admin) {
        Ok(())
    } else {
        Err(FileRequestError::NotFound)
    }
}

pub async fn create_file_request(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    input: CreateFileRequestInput,
    global_max_file_bytes: i64,
) -> Result<(FileRequest, String), FileRequestError> {
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(FileRequestError::Validation(
            "title must be 1-200 characters".to_owned(),
        ));
    }
    let description = input.description.unwrap_or_default().trim().to_owned();
    if description.chars().count() > 4000 {
        return Err(FileRequestError::Validation(
            "description must be at most 4000 characters".to_owned(),
        ));
    }
    if let Some(expires_at) = input.expires_at
        && expires_at <= Utc::now()
    {
        return Err(FileRequestError::Validation(
            "expiresAt must be in the future".to_owned(),
        ));
    }
    let max_files = input.max_files.unwrap_or(DEFAULT_MAX_FILES);
    if !(1..=10_000).contains(&max_files) {
        return Err(FileRequestError::Validation(
            "maxFiles must be between 1 and 10000".to_owned(),
        ));
    }
    let max_total_bytes = input.max_total_bytes.unwrap_or(DEFAULT_MAX_TOTAL_BYTES);
    if !(1..=MAX_BATCH_BYTES).contains(&max_total_bytes) {
        return Err(FileRequestError::Validation(format!(
            "maxTotalBytes must be between 1 and {MAX_BATCH_BYTES}"
        )));
    }
    let global_max = global_max_file_bytes.clamp(1, ABSOLUTE_MAX_FILE_BYTES);
    let max_file_bytes = input.max_file_bytes.unwrap_or(global_max);
    if max_file_bytes <= 0 || max_file_bytes > global_max {
        return Err(FileRequestError::Validation(format!(
            "maxFileBytes must be between 1 and {global_max}"
        )));
    }
    let allowed_content_types = validate_allowed_content_types(input.allowed_content_types)?;

    // Resolve target folder and require editor permission before creating the token.
    let _folder = metadata::get_folder(pool, actor_id, input.folder_id)
        .await
        .map_err(FileRequestError::from_metadata)?;
    let folder_row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT tenant_id, space_id FROM node \
         WHERE id = $1 AND kind = 'folder' AND deleted_at IS NULL AND staging_job_id IS NULL",
    )
    .bind(input.folder_id)
    .fetch_optional(pool)
    .await?;
    let Some((tenant_id, folder_space_id)) = folder_row else {
        return Err(FileRequestError::NotFound);
    };
    if folder_space_id != space_id {
        return Err(FileRequestError::NotFound);
    }
    let role = metadata::effective_role(pool, actor_id, NodeRef::Folder(input.folder_id))
        .await
        .map_err(FileRequestError::from_metadata)?;
    if role < SpaceRole::Editor {
        return Err(FileRequestError::Forbidden);
    }

    let token = random_token()?;
    let token_hash = hash_token(&token);
    let token_prefix: String = token.chars().take(10).collect();
    let id = Uuid::now_v7();
    let request = sqlx::query_as::<_, FileRequest>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO file_request \
         (id, tenant_id, space_id, node_id, token_hash, token_prefix, title, description, \
          expires_at, max_files, max_total_bytes, max_file_bytes, allowed_content_types, \
          created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) \
         RETURNING {COLUMNS}"
    )))
    .bind(id)
    .bind(tenant_id)
    .bind(space_id)
    .bind(input.folder_id)
    .bind(&token_hash)
    .bind(&token_prefix)
    .bind(title)
    .bind(&description)
    .bind(input.expires_at)
    .bind(max_files)
    .bind(max_total_bytes)
    .bind(max_file_bytes)
    .bind(&allowed_content_types)
    .bind(actor_id)
    .fetch_one(pool)
    .await?;
    let mut audit_conn = pool.acquire().await?;
    audit::record(
        &mut audit_conn,
        &AuditEntry::new("file_request.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file_request", id)
            .metadata(json!({
                "spaceId": space_id,
                "folderId": input.folder_id,
                "title": title,
                "expiresAt": input.expires_at,
                "maxFiles": max_files,
                "maxTotalBytes": max_total_bytes,
                "maxFileBytes": max_file_bytes,
            })),
    )
    .await?;
    Ok((request, token))
}

pub async fn list_file_requests(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
) -> Result<Vec<FileRequest>, FileRequestError> {
    let (space, role) = spaces::get_space(pool, actor_id, space_id)
        .await
        .map_err(|error| match error {
            SpaceError::NotFound => FileRequestError::NotFound,
            SpaceError::Forbidden => FileRequestError::Forbidden,
            SpaceError::Validation(message) => FileRequestError::Validation(message),
            SpaceError::Conflict(message) => FileRequestError::Conflict(message),
            SpaceError::Database(error) => FileRequestError::Database(error),
        })?;
    if role < SpaceRole::Viewer {
        return Err(FileRequestError::Forbidden);
    }
    let requests = sqlx::query_as::<_, FileRequest>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM file_request \
         WHERE tenant_id = $1 AND space_id = $2 ORDER BY created_at DESC, id DESC"
    )))
    .bind(space.tenant_id)
    .bind(space_id)
    .fetch_all(pool)
    .await?;
    Ok(requests)
}

pub async fn get_file_request(
    pool: &PgPool,
    actor_id: Uuid,
    request_id: Uuid,
) -> Result<FileRequest, FileRequestError> {
    let request = sqlx::query_as::<_, FileRequest>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM file_request WHERE id = $1"
    )))
    .bind(request_id)
    .fetch_optional(pool)
    .await?
    .ok_or(FileRequestError::NotFound)?;
    ensure_manage(pool, actor_id, &request).await?;
    Ok(request)
}

pub async fn revoke_file_request(
    pool: &PgPool,
    actor_id: Uuid,
    request_id: Uuid,
) -> Result<FileRequest, FileRequestError> {
    let request = get_file_request(pool, actor_id, request_id).await?;
    let updated = sqlx::query_as::<_, FileRequest>(sqlx::AssertSqlSafe(format!(
        "UPDATE file_request SET revoked_at = COALESCE(revoked_at, now()), updated_at = now() \
         WHERE id = $1 RETURNING {COLUMNS}"
    )))
    .bind(request.id)
    .fetch_one(pool)
    .await?;
    let mut audit_conn = pool.acquire().await?;
    audit::record(
        &mut audit_conn,
        &AuditEntry::new("file_request.revoked")
            .tenant(request.tenant_id)
            .actor(actor_id)
            .target("file_request", request.id),
    )
    .await?;
    Ok(updated)
}

async fn active_request_by_token(
    pool: &PgPool,
    token: &str,
) -> Result<FileRequest, FileRequestError> {
    if token.trim().is_empty() {
        return Err(FileRequestError::NotFound);
    }
    let token_hash = hash_token(token.trim());
    sqlx::query_as::<_, FileRequest>(
        "SELECT fr.id, fr.tenant_id, fr.space_id, fr.node_id, fr.token_hash, fr.token_prefix, \
                fr.title, fr.description, fr.expires_at, fr.revoked_at, fr.max_files, \
                fr.max_total_bytes, fr.max_file_bytes, fr.allowed_content_types, \
                fr.uploaded_files, fr.uploaded_bytes, fr.created_by, fr.created_at, \
                fr.updated_at, fr.last_used_at \
         FROM file_request fr \
         JOIN node f ON f.id = fr.node_id AND f.tenant_id = fr.tenant_id \
              AND f.space_id = fr.space_id AND f.kind = 'folder' \
         WHERE fr.token_hash = $1 AND fr.revoked_at IS NULL \
           AND (fr.expires_at IS NULL OR fr.expires_at > now()) \
           AND f.deleted_at IS NULL AND f.staging_job_id IS NULL",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?
    .ok_or(FileRequestError::NotFound)
}

pub async fn public_file_request(
    pool: &PgPool,
    token: &str,
) -> Result<FileRequest, FileRequestError> {
    active_request_by_token(pool, token).await
}

async fn reserve_public_upload(
    pool: &PgPool,
    request: &FileRequest,
    upload_id: Uuid,
    file_name: &str,
    size_bytes: i64,
) -> Result<(), FileRequestError> {
    let mut tx = pool.begin().await?;
    let Some(locked) = sqlx::query_as::<_, PublicRequestLock>(
        "SELECT node_id, revoked_at, expires_at, max_files, max_total_bytes, \
                uploaded_files, uploaded_bytes \
         FROM file_request WHERE id = $1 FOR UPDATE",
    )
    .bind(request.id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Err(FileRequestError::NotFound);
    };
    if locked.revoked_at.is_some() || locked.expires_at.is_some_and(|value| value <= Utc::now()) {
        return Err(FileRequestError::NotFound);
    }
    let Some(node_id) = locked.node_id else {
        return Err(FileRequestError::NotFound);
    };
    let folder_active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE id = $1 AND tenant_id = $2 AND space_id = $3 AND kind = 'folder' \
           AND deleted_at IS NULL AND staging_job_id IS NULL)",
    )
    .bind(node_id)
    .bind(request.tenant_id)
    .bind(request.space_id)
    .fetch_one(&mut *tx)
    .await?;
    if !folder_active {
        return Err(FileRequestError::NotFound);
    }
    // Active linked upload sessions are reservations: they count against both
    // maxFiles and maxTotalBytes even before their file metadata commits.
    let (reserved_files, reserved_bytes): (i64, i64) = sqlx::query_as(
        "SELECT count(*)::bigint, COALESCE(SUM(s.size_bytes), 0)::bigint \
         FROM file_request_upload fru \
         JOIN upload_session s ON s.id = fru.upload_id \
         WHERE fru.request_id = $1 \
           AND s.status IN ('preparing', 'created', 'uploading', 'verifying', 'committing')",
    )
    .bind(request.id)
    .fetch_one(&mut *tx)
    .await?;
    let projected_files = i64::from(locked.uploaded_files) + reserved_files + 1;
    if projected_files > i64::from(locked.max_files) {
        return Err(FileRequestError::Conflict(
            "file request has reached maxFiles".to_owned(),
        ));
    }
    let projected_bytes =
        i128::from(locked.uploaded_bytes) + i128::from(reserved_bytes) + i128::from(size_bytes);
    if projected_bytes > i128::from(locked.max_total_bytes) {
        return Err(FileRequestError::TooLarge(
            "file request has reached maxTotalBytes".to_owned(),
        ));
    }
    sqlx::query(
        "INSERT INTO file_request_upload (upload_id, request_id, tenant_id, file_name) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(upload_id)
    .bind(request.id)
    .bind(request.tenant_id)
    .bind(file_name)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE file_request SET last_used_at = now(), updated_at = now() WHERE id = $1")
        .bind(request.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn create_public_upload(
    pool: &PgPool,
    storage: &S3Storage,
    token: &str,
    name: &str,
    content_type: Option<&str>,
    size_bytes: i64,
    upload_settings: UploadSettings,
) -> Result<PublicUploadSession, FileRequestError> {
    let request = active_request_by_token(pool, token).await?;
    let name = metadata::validate_name(name).map_err(FileRequestError::from_metadata)?;
    if size_bytes < 0 {
        return Err(FileRequestError::Validation(
            "sizeBytes must not be negative".to_owned(),
        ));
    }
    if size_bytes > request.max_file_bytes {
        return Err(FileRequestError::TooLarge(format!(
            "file exceeds maxFileBytes ({} bytes)",
            request.max_file_bytes
        )));
    }
    if request.uploaded_files >= request.max_files {
        return Err(FileRequestError::Conflict(
            "file request has reached maxFiles".to_owned(),
        ));
    }
    if request.uploaded_bytes.saturating_add(size_bytes) > request.max_total_bytes {
        return Err(FileRequestError::TooLarge(
            "file request has reached maxTotalBytes".to_owned(),
        ));
    }
    let content_type = normalize_content_type(content_type);
    let allowed = request.allowed_content_types.clone().unwrap_or_default();
    if !content_type_allowed(&allowed, content_type.as_deref()) {
        return Err(FileRequestError::Validation(
            "content type is not allowed by this file request".to_owned(),
        ));
    }
    let actor_id = request.created_by.ok_or(FileRequestError::Forbidden)?;
    let parent_id = request.node_id.ok_or(FileRequestError::NotFound)?;
    let mut settings = upload_settings;
    settings.single_threshold_bytes = ABSOLUTE_MAX_FILE_BYTES;
    settings.direct_upload_enabled = false;
    let session = upload::create_upload(
        pool,
        storage,
        actor_id,
        CreateUpload {
            space_id: request.space_id,
            parent_id: Some(parent_id),
            name: name.clone(),
            content_type: content_type.clone(),
            size_bytes,
            preferred_mode: Some("proxy".to_owned()),
            allow_fallback: false,
            target_file_id: None,
        },
        settings,
    )
    .await?;
    if session.strategy != "single" {
        if let Ok(aborted) = upload::abort_upload(pool, actor_id, session.id).await {
            upload::cleanup_terminated_storage(storage, &aborted).await;
        }
        return Err(FileRequestError::TooLarge(
            "file exceeds the public single-upload limit".to_owned(),
        ));
    }
    if let Err(error) = reserve_public_upload(pool, &request, session.id, &name, size_bytes).await {
        if let Ok(aborted) = upload::abort_upload(pool, actor_id, session.id).await {
            upload::cleanup_terminated_storage(storage, &aborted).await;
        }
        return Err(error);
    }
    Ok(PublicUploadSession {
        upload_id: session.id,
        name,
        size_bytes,
        expires_at: session.expires_at,
    })
}

pub async fn complete_public_upload<B>(
    pool: &PgPool,
    storage: &S3Storage,
    token: &str,
    upload_id: Uuid,
    body: B,
    content_length: u64,
    upload_settings: UploadSettings,
) -> Result<PublicUploadResult, FileRequestError>
where
    B: http_body::Body<Data = bytes::Bytes> + Send + Sync + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let request = active_request_by_token(pool, token).await?;
    let linked: Option<(String,)> = sqlx::query_as(
        "SELECT u.file_name FROM file_request_upload u \
         JOIN upload_session s ON s.id = u.upload_id \
         WHERE u.upload_id = $1 AND u.request_id = $2",
    )
    .bind(upload_id)
    .bind(request.id)
    .fetch_optional(pool)
    .await?;
    if linked.is_none() {
        return Err(FileRequestError::NotFound);
    }
    let actor_id = request.created_by.ok_or(FileRequestError::Forbidden)?;
    let session = upload::get_upload(pool, actor_id, upload_id).await?;
    let mut settings = upload_settings;
    settings.single_threshold_bytes = ABSOLUTE_MAX_FILE_BYTES;
    settings.direct_upload_enabled = false;

    let completed = if matches!(session.status.as_str(), "committed" | "verifying") {
        match upload::complete_upload_with_settings(pool, storage, actor_id, upload_id, settings)
            .await
        {
            Ok(completed) => completed,
            Err(error) => {
                if !matches!(
                    error,
                    UploadError::InProgress(_) | UploadError::StateConflict(_)
                ) && let Ok(aborted) = upload::abort_upload(pool, actor_id, upload_id).await
                {
                    upload::cleanup_terminated_storage(storage, &aborted).await;
                }
                return Err(error.into());
            }
        }
    } else {
        if let Err(error) = upload::upload_single_stream(
            pool,
            storage,
            actor_id,
            upload_id,
            body,
            content_length,
            settings,
        )
        .await
        {
            if !matches!(
                error,
                UploadError::InProgress(_) | UploadError::StateConflict(_)
            ) && let Ok(aborted) = upload::abort_upload(pool, actor_id, upload_id).await
            {
                upload::cleanup_terminated_storage(storage, &aborted).await;
            }
            return Err(error.into());
        }
        match upload::complete_upload_with_settings(pool, storage, actor_id, upload_id, settings)
            .await
        {
            Ok(completed) => completed,
            Err(error) => {
                if !matches!(
                    error,
                    UploadError::InProgress(_) | UploadError::StateConflict(_)
                ) && let Ok(aborted) = upload::abort_upload(pool, actor_id, upload_id).await
                {
                    upload::cleanup_terminated_storage(storage, &aborted).await;
                }
                return Err(error.into());
            }
        }
    };
    let (uploaded_files, uploaded_bytes): (i32, i64) =
        sqlx::query_as("SELECT uploaded_files, uploaded_bytes FROM file_request WHERE id = $1")
            .bind(request.id)
            .fetch_one(pool)
            .await?;
    Ok(PublicUploadResult {
        file_id: completed.file.id,
        name: completed.file.name,
        size_bytes: completed.file.size_bytes,
        uploaded_files,
        uploaded_bytes,
    })
}
