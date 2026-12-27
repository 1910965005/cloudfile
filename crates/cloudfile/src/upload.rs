//! Unified upload sessions for proxy uploads (architecture D4/D8/O3).
//!
//! Sessions are the only way file bytes enter storage. A session reserves
//! quota up front, streams a single object or logical parts through the API,
//! verifies the stored object, and atomically commits file metadata together
//! with blob state and quota settlement. Direct uploads will reuse the same
//! session state machine in stage 3.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    metadata::{self, File, MetadataError, NodeRef},
    preview::{self, PreviewError},
    spaces::SpaceRole,
    task::{self, NewTask},
    version,
};
use cloudfile_storage::{
    ChecksumAlgorithm, CompleteResult, ObjectMetadata, PresignedRequest, S3Storage, StorageError,
};

const MIB: i64 = 1024 * 1024;
const MIN_PART_BYTES: i64 = 5 * MIB;
const DEFAULT_PART_BYTES: i64 = 16 * MIB;
const MAX_PART_BYTES: i64 = 5 * 1024 * MIB;
const MAX_PARTS: i64 = 10_000;
const MAX_OBJECT_BYTES: i64 = 5 * MIB * MIB;
const DEFAULT_SINGLE_THRESHOLD_BYTES: i64 = 100 * MIB;
const IDLE_TTL_HOURS: i64 = 24;
const ABSOLUTE_TTL_DAYS: i64 = 7;
const DEFAULT_SPACE_QUOTA_BYTES: i64 = 100 * 1024 * MIB;
const PRESIGN_TTL_MINUTES: i64 = 15;
const MAX_PRESIGN_TTL_MINUTES: i64 = 7 * 24 * 60;

/// Upload policy values from O3, configurable per deployment and test.
#[derive(Debug, Clone, Copy)]
pub struct UploadSettings {
    pub single_threshold_bytes: i64,
    pub default_space_quota_bytes: i64,
    pub idle_ttl_hours: i64,
    pub absolute_ttl_days: i64,
    pub presign_ttl_minutes: i64,
    pub direct_upload_enabled: bool,
}

impl Default for UploadSettings {
    fn default() -> Self {
        Self {
            single_threshold_bytes: DEFAULT_SINGLE_THRESHOLD_BYTES,
            default_space_quota_bytes: DEFAULT_SPACE_QUOTA_BYTES,
            idle_ttl_hours: IDLE_TTL_HOURS,
            absolute_ttl_days: ABSOLUTE_TTL_DAYS,
            presign_ttl_minutes: PRESIGN_TTL_MINUTES,
            direct_upload_enabled: true,
        }
    }
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name)
        .ok()
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

impl UploadSettings {
    /// Load supported overrides from `CLOUDFILE_UPLOAD_*` / quota env vars,
    /// falling back to O3 defaults for missing or invalid values.
    pub fn from_env() -> Self {
        let mut settings = Self::default();
        if let Some(value) = std::env::var("CLOUDFILE_UPLOAD_SINGLE_THRESHOLD_BYTES")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| (MIN_PART_BYTES..=5 * 1024 * MIB).contains(value))
        {
            settings.single_threshold_bytes = value;
        }
        if let Some(value) = std::env::var("CLOUDFILE_DEFAULT_SPACE_QUOTA_BYTES")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0)
        {
            settings.default_space_quota_bytes = value;
        }
        if let Some(value) = std::env::var("CLOUDFILE_UPLOAD_PRESIGN_TTL_MINUTES")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| (1..=MAX_PRESIGN_TTL_MINUTES).contains(value))
        {
            settings.presign_ttl_minutes = value;
        }
        settings.direct_upload_enabled = env_bool("CLOUDFILE_UPLOAD_DIRECT_ENABLED", true);
        settings
    }

    pub fn sanitized(mut self) -> Self {
        self.single_threshold_bytes = self
            .single_threshold_bytes
            .clamp(MIN_PART_BYTES, 5 * 1024 * MIB);
        if self.default_space_quota_bytes <= 0 {
            self.default_space_quota_bytes = DEFAULT_SPACE_QUOTA_BYTES;
        }
        if self.idle_ttl_hours <= 0 {
            self.idle_ttl_hours = IDLE_TTL_HOURS;
        }
        if self.absolute_ttl_days <= 0 {
            self.absolute_ttl_days = ABSOLUTE_TTL_DAYS;
        }
        self.presign_ttl_minutes = self.presign_ttl_minutes.clamp(1, MAX_PRESIGN_TTL_MINUTES);
        self
    }
}

#[derive(Debug)]
pub enum UploadError {
    Database(sqlx::Error),
    Storage(StorageError),
    Metadata(MetadataError),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
    QuotaExceeded(String),
}

impl From<sqlx::Error> for UploadError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<StorageError> for UploadError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<MetadataError> for UploadError {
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

impl From<PreviewError> for UploadError {
    fn from(error: PreviewError) -> Self {
        match error {
            PreviewError::Database(error) => Self::Database(error),
            PreviewError::Storage(error) => Self::Storage(error),
            PreviewError::Metadata(error) => Self::Metadata(error),
            PreviewError::Validation(message) => Self::Validation(message),
            PreviewError::NotFound => Self::NotFound,
            PreviewError::Unsupported => {
                Self::Validation("preview is not supported for this file".to_owned())
            }
            PreviewError::NotReady => Self::Conflict("preview is not ready".to_owned()),
        }
    }
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Storage(error) => write!(f, "storage error: {error}"),
            Self::Metadata(error) => write!(f, "metadata error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("upload session not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
            Self::QuotaExceeded(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for UploadError {}

#[derive(Debug, Clone, FromRow)]
pub struct UploadSession {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub content_type: Option<String>,
    pub size_bytes: i64,
    pub mode: String,
    pub requested_mode: Option<String>,
    pub fallback_used: bool,
    pub status: String,
    pub strategy: String,
    pub blob_id: Uuid,
    pub bucket: String,
    pub object_key: String,
    pub multipart_upload_id: Option<String>,
    pub part_size_bytes: i64,
    pub part_count: i32,
    pub checksum_algorithm: String,
    pub expires_at: DateTime<Utc>,
    pub idle_expires_at: DateTime<Utc>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

impl UploadSession {
    pub fn is_active(&self) -> bool {
        matches!(self.status.as_str(), "created" | "uploading" | "verifying")
    }

    pub fn is_expired_at(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at || now >= self.idle_expires_at
    }
}

#[derive(Debug, Clone)]
pub struct CreateUpload {
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub content_type: Option<String>,
    pub size_bytes: i64,
    pub preferred_mode: Option<String>,
    pub allow_fallback: bool,
    pub target_file_id: Option<Uuid>,
}

#[derive(Debug, Clone)]
pub struct UploadParts {
    pub session: UploadSession,
    pub parts: Vec<cloudfile_storage::UploadedPart>,
}

#[derive(Debug, Clone)]
pub struct CompletedUpload {
    pub session: UploadSession,
    pub file: File,
}

/// Short-lived browser transfer target returned by presign endpoints.
#[derive(Debug, Clone)]
pub struct PresignedUpload {
    pub method: &'static str,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

fn presigned_upload(request: PresignedRequest, expires_at: DateTime<Utc>) -> PresignedUpload {
    PresignedUpload {
        method: request.method,
        url: request.url,
        headers: request.headers.into_iter().collect(),
        expires_at,
    }
}

fn validate_checksum_value(value: &str) -> Result<String, UploadError> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    {
        return Err(UploadError::Validation(
            "checksumValue must be a base64-encoded checksum".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_content_type(value: Option<&str>) -> Result<Option<String>, UploadError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 255
        || !trimmed.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
    {
        return Err(UploadError::Validation(
            "content type must be 1-255 printable ASCII characters".to_owned(),
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn ceil_div(value: i64, divisor: i64) -> i64 {
    (value + divisor - 1) / divisor
}

fn round_up_mib(value: i64) -> i64 {
    ceil_div(value, MIB) * MIB
}

/// Choose single PUT or logical parts according to O3 defaults.
pub fn plan_upload(
    size_bytes: i64,
    settings: UploadSettings,
) -> Result<(&'static str, i64, i32), UploadError> {
    if size_bytes < 0 {
        return Err(UploadError::Validation(
            "sizeBytes must not be negative".to_owned(),
        ));
    }
    if size_bytes > MAX_OBJECT_BYTES {
        return Err(UploadError::Validation(
            "file exceeds the 5 TiB upload limit".to_owned(),
        ));
    }
    if size_bytes <= settings.sanitized().single_threshold_bytes {
        return Ok(("single", size_bytes, 0));
    }
    let mut part_size = DEFAULT_PART_BYTES.max(round_up_mib(ceil_div(size_bytes, MAX_PARTS)));
    part_size = part_size.max(MIN_PART_BYTES);
    if part_size > MAX_PART_BYTES {
        return Err(UploadError::Validation(
            "file requires parts larger than the 5 GiB part limit".to_owned(),
        ));
    }
    let part_count = ceil_div(size_bytes, part_size);
    if part_count > MAX_PARTS {
        return Err(UploadError::Validation(
            "file requires more than 10000 parts".to_owned(),
        ));
    }
    let part_count = i32::try_from(part_count)
        .map_err(|_| UploadError::Validation("part count is too large".to_owned()))?;
    Ok(("multipart", part_size, part_count))
}

fn choose_mode(
    preferred: Option<&str>,
    allow_fallback: bool,
    settings: UploadSettings,
) -> Result<(String, Option<String>, bool), UploadError> {
    let requested = match preferred.map(str::trim) {
        None | Some("") => None,
        Some("proxy") => Some("proxy"),
        Some("direct") => Some("direct"),
        Some(other) => {
            return Err(UploadError::Validation(format!(
                "preferredMode must be proxy or direct, got {other}"
            )));
        }
    };
    match requested {
        None | Some("proxy") => Ok(("proxy".to_owned(), requested.map(str::to_owned), false)),
        Some("direct") if settings.direct_upload_enabled => {
            Ok(("direct".to_owned(), Some("direct".to_owned()), false))
        }
        Some("direct") if allow_fallback => {
            Ok(("proxy".to_owned(), Some("direct".to_owned()), true))
        }
        Some("direct") => Err(UploadError::Validation(
            "direct upload mode is not enabled and allowFallback is false".to_owned(),
        )),
        _ => unreachable!(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn reserve_quota(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    upload_id: Uuid,
    bytes: i64,
    quota_bytes: i64,
) -> Result<(), UploadError> {
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes) \
         VALUES ($1, $2, $3) ON CONFLICT (space_id) DO NOTHING",
    )
    .bind(space_id)
    .bind(tenant_id)
    .bind(quota_bytes)
    .execute(&mut *conn)
    .await?;
    let (quota, used, reserved) = sqlx::query_as::<_, (i64, i64, i64)>(
        "SELECT quota_bytes, used_bytes, reserved_bytes \
         FROM space_quota WHERE space_id = $1 FOR UPDATE",
    )
    .bind(space_id)
    .fetch_one(&mut *conn)
    .await?;
    let projected = used as i128 + reserved as i128 + bytes as i128;
    if projected > quota as i128 {
        return Err(UploadError::QuotaExceeded(format!(
            "space quota exceeded: {bytes} bytes requested, \
             {} bytes available",
            (quota as i128 - used as i128 - reserved as i128).max(0)
        )));
    }
    sqlx::query(
        "UPDATE space_quota \
         SET reserved_bytes = reserved_bytes + $2, updated_at = now() \
         WHERE space_id = $1",
    )
    .bind(space_id)
    .bind(bytes)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO quota_ledger (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
         VALUES ($1, $2, $3, $4, 'reserve', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(space_id)
    .bind(upload_id)
    .bind(bytes)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn settle_quota(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    upload_id: Uuid,
    bytes: i64,
) -> Result<(), UploadError> {
    sqlx::query(
        "UPDATE space_quota \
         SET reserved_bytes = GREATEST(0, reserved_bytes - $2), \
             used_bytes = used_bytes + $2, updated_at = now() \
         WHERE space_id = $1",
    )
    .bind(space_id)
    .bind(bytes)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO quota_ledger (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
         VALUES ($1, $2, $3, $4, 'settle', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(space_id)
    .bind(upload_id)
    .bind(bytes)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn release_quota(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    upload_id: Uuid,
    bytes: i64,
) -> Result<(), UploadError> {
    sqlx::query(
        "UPDATE space_quota \
         SET reserved_bytes = GREATEST(0, reserved_bytes - $2), updated_at = now() \
         WHERE space_id = $1",
    )
    .bind(space_id)
    .bind(bytes)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO quota_ledger (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
         VALUES ($1, $2, $3, $4, 'release', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(space_id)
    .bind(upload_id)
    .bind(-bytes)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn enqueue_cleanup(
    conn: &mut PgConnection,
    session: &UploadSession,
    reason: &str,
) -> Result<(), UploadError> {
    let payload = json!({
        "bucket": session.bucket,
        "objectKey": session.object_key,
        "multipartUploadId": session.multipart_upload_id,
        "reason": reason,
    });
    task::enqueue(
        &mut *conn,
        NewTask::new("upload.cleanup", payload)
            .queue("cleanup")
            .reference("upload_session", session.id)
            .idempotency_key(format!("upload.cleanup.{}", session.id)),
    )
    .await?;
    Ok(())
}

async fn fetch_owned_in_tx(
    conn: &mut PgConnection,
    actor_id: Uuid,
    upload_id: Uuid,
) -> Result<UploadSession, UploadError> {
    sqlx::query_as::<_, UploadSession>(
        "SELECT u.id, u.tenant_id, u.space_id, u.parent_id, u.name, u.content_type, \
                u.size_bytes, u.mode, u.requested_mode, u.fallback_used, u.status, \
                u.strategy, u.blob_id, u.bucket, u.object_key, u.multipart_upload_id, \
                u.part_size_bytes, u.part_count, u.checksum_algorithm, u.expires_at, \
                u.idle_expires_at, u.created_by, u.created_at, u.updated_at, \
                u.completed_at, u.last_error \
         FROM upload_session u \
         JOIN app_user a ON a.id = u.created_by AND a.tenant_id = u.tenant_id \
         WHERE u.id = $1 AND u.created_by = $2 AND a.status = 'active' \
         FOR UPDATE OF u",
    )
    .bind(upload_id)
    .bind(actor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(UploadError::NotFound)
}

async fn fetch_file_by_blob(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    created_by: Uuid,
) -> Result<File, UploadError> {
    sqlx::query_as::<_, File>(
        "SELECT id, tenant_id, space_id, parent_id, name, size_bytes, content_type, \
                blob_id, created_by, created_at, updated_at \
         FROM file \
         WHERE tenant_id = $1 AND blob_id = $2 AND created_by = $3 AND deleted_at IS NULL \
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(tenant_id)
    .bind(blob_id)
    .bind(created_by)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(UploadError::NotFound)
}

async fn transition_terminal(
    conn: &mut PgConnection,
    session: &mut UploadSession,
    status: &str,
    reason: &str,
    actor_id: Option<Uuid>,
) -> Result<(), UploadError> {
    sqlx::query(
        "UPDATE upload_session \
         SET status = $2, updated_at = now(), last_error = $3 \
         WHERE id = $1",
    )
    .bind(session.id)
    .bind(status)
    .bind(reason)
    .execute(&mut *conn)
    .await?;
    sqlx::query("UPDATE blob SET status = 'deleted', updated_at = now() WHERE id = $1")
        .bind(session.blob_id)
        .execute(&mut *conn)
        .await?;
    release_quota(
        &mut *conn,
        session.tenant_id,
        session.space_id,
        session.id,
        session.size_bytes,
    )
    .await?;
    enqueue_cleanup(&mut *conn, session, status).await?;
    let mut entry = AuditEntry::new(format!("upload.{status}"))
        .tenant(session.tenant_id)
        .target("upload_session", session.id)
        .metadata(json!({
            "reason": reason,
            "spaceId": session.space_id,
            "sizeBytes": session.size_bytes,
        }));
    if let Some(actor_id) = actor_id {
        entry = entry.actor(actor_id);
    }
    audit::record(&mut *conn, &entry).await?;
    session.status = status.to_owned();
    session.last_error = Some(reason.to_owned());
    session.updated_at = Utc::now();
    Ok(())
}

async fn expire_if_due(
    pool: &PgPool,
    session: UploadSession,
) -> Result<UploadSession, UploadError> {
    if !session.is_active() || !session.is_expired_at(Utc::now()) {
        return Ok(session);
    }
    let mut tx = pool.begin().await?;
    let mut locked = sqlx::query_as::<_, UploadSession>(
        "SELECT id, tenant_id, space_id, parent_id, name, content_type, size_bytes, \
                mode, requested_mode, fallback_used, status, strategy, blob_id, bucket, \
                object_key, multipart_upload_id, part_size_bytes, part_count, \
                checksum_algorithm, expires_at, idle_expires_at, created_by, created_at, \
                updated_at, completed_at, last_error \
         FROM upload_session WHERE id = $1 FOR UPDATE",
    )
    .bind(session.id)
    .fetch_one(&mut *tx)
    .await?;
    if locked.is_active() && locked.is_expired_at(Utc::now()) {
        let actor_id = locked.created_by;
        transition_terminal(
            &mut tx,
            &mut locked,
            "expired",
            "upload session expired",
            actor_id,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(locked)
}

async fn mark_failed(
    pool: &PgPool,
    actor_id: Uuid,
    upload_id: Uuid,
    reason: &str,
) -> Result<UploadSession, UploadError> {
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    if session.is_active() {
        transition_terminal(&mut tx, &mut session, "failed", reason, Some(actor_id)).await?;
    }
    tx.commit().await?;
    Ok(session)
}

/// Expire active upload sessions past their absolute or idle deadline. Used
/// by the background worker so quota is released and cleanup tasks are queued
/// even when a client never touches the session again.
pub async fn expire_stale_uploads(pool: &PgPool, limit: i64) -> Result<usize, UploadError> {
    let limit = limit.clamp(1, 1000);
    let candidates: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM upload_session \
         WHERE status IN ('created', 'uploading', 'verifying') \
           AND (expires_at <= now() OR idle_expires_at <= now()) \
         ORDER BY expires_at ASC, id ASC \
         LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let mut expired = 0;
    for upload_id in candidates {
        let mut tx = pool.begin().await?;
        let session = sqlx::query_as::<_, UploadSession>(
            "SELECT id, tenant_id, space_id, parent_id, name, content_type, size_bytes, \
                    mode, requested_mode, fallback_used, status, strategy, blob_id, bucket, \
                    object_key, multipart_upload_id, part_size_bytes, part_count, \
                    checksum_algorithm, expires_at, idle_expires_at, created_by, created_at, \
                    updated_at, completed_at, last_error \
             FROM upload_session WHERE id = $1 FOR UPDATE",
        )
        .bind(upload_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(mut session) = session else {
            tx.rollback().await?;
            continue;
        };
        if session.is_active() && session.is_expired_at(Utc::now()) {
            let actor_id = session.created_by;
            transition_terminal(
                &mut tx,
                &mut session,
                "expired",
                "upload session expired",
                actor_id,
            )
            .await?;
            expired += 1;
        }
        tx.commit().await?;
    }
    Ok(expired)
}

/// Create a proxy upload session, reserve quota and prepare object storage.
pub async fn create_upload(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    input: CreateUpload,
    settings: UploadSettings,
) -> Result<UploadSession, UploadError> {
    let settings = settings.sanitized();
    let target_file = match input.target_file_id {
        Some(file_id) => {
            let file = metadata::get_file(pool, actor_id, file_id).await?;
            if file.space_id != input.space_id {
                return Err(UploadError::NotFound);
            }
            let role = metadata::effective_role(pool, actor_id, NodeRef::File(file_id)).await?;
            if role < SpaceRole::Editor {
                return Err(UploadError::Forbidden);
            }
            Some(file)
        }
        None => None,
    };
    let name = match &target_file {
        Some(file) => file.name.clone(),
        None => metadata::validate_name(&input.name)?,
    };
    let parent_id = match &target_file {
        Some(file) => file.parent_id,
        None => input.parent_id,
    };
    let content_type = validate_content_type(input.content_type.as_deref())?;
    let (strategy, part_size_bytes, part_count) = plan_upload(input.size_bytes, settings)?;
    let (mode, requested_mode, fallback_used) = choose_mode(
        input.preferred_mode.as_deref(),
        input.allow_fallback,
        settings,
    )?;

    let mut tx = pool.begin().await?;
    let tenant_id = match &target_file {
        Some(_) => {
            let space_tenant: Uuid =
                sqlx::query_scalar("SELECT tenant_id FROM space WHERE id = $1 FOR UPDATE")
                    .bind(input.space_id)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or(UploadError::NotFound)?;
            space_tenant
        }
        None => {
            metadata::lock_space_for_create(&mut tx, actor_id, input.space_id, parent_id).await?
        }
    };
    if target_file.is_none()
        && metadata::name_taken(&mut tx, input.space_id, parent_id, &name, None, None).await?
    {
        return Err(UploadError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }

    let upload_id = Uuid::now_v7();
    let blob_id = Uuid::now_v7();
    let object_key = format!("blobs/{blob_id}");
    let now = Utc::now();
    let expires_at = now + Duration::days(settings.absolute_ttl_days);
    let idle_expires_at = (now + Duration::hours(settings.idle_ttl_hours)).min(expires_at);

    let multipart_upload_id = if strategy == "multipart" {
        Some(storage.create_multipart_upload(&object_key).await?)
    } else {
        None
    };

    let result: Result<UploadSession, UploadError> = async {
        sqlx::query(
            "INSERT INTO blob \
             (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
              content_type, status, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', $8)",
        )
        .bind(blob_id)
        .bind(tenant_id)
        .bind(storage.bucket())
        .bind(&object_key)
        .bind(input.size_bytes)
        .bind(storage.checksum_algorithm().as_str())
        .bind(content_type.as_deref())
        .bind(actor_id)
        .execute(&mut *tx)
        .await?;

        let session = sqlx::query_as::<_, UploadSession>(
            "INSERT INTO upload_session \
             (id, tenant_id, space_id, parent_id, name, content_type, size_bytes, mode, \
              requested_mode, fallback_used, status, strategy, blob_id, bucket, object_key, \
              multipart_upload_id, part_size_bytes, part_count, checksum_algorithm, \
              expires_at, idle_expires_at, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'created', $11, $12, $13, \
                     $14, $15, $16, $17, $18, $19, $20, $21) \
             RETURNING id, tenant_id, space_id, parent_id, name, content_type, size_bytes, \
                       mode, requested_mode, fallback_used, status, strategy, blob_id, bucket, \
                       object_key, multipart_upload_id, part_size_bytes, part_count, \
                       checksum_algorithm, expires_at, idle_expires_at, created_by, created_at, \
                       updated_at, completed_at, last_error",
        )
        .bind(upload_id)
        .bind(tenant_id)
        .bind(input.space_id)
        .bind(parent_id)
        .bind(&name)
        .bind(content_type.as_deref())
        .bind(input.size_bytes)
        .bind(&mode)
        .bind(requested_mode.as_deref())
        .bind(fallback_used)
        .bind(strategy)
        .bind(blob_id)
        .bind(storage.bucket())
        .bind(&object_key)
        .bind(multipart_upload_id.as_deref())
        .bind(part_size_bytes)
        .bind(part_count)
        .bind(storage.checksum_algorithm().as_str())
        .bind(expires_at)
        .bind(idle_expires_at)
        .bind(actor_id)
        .fetch_one(&mut *tx)
        .await?;

        if let Some(file) = &target_file {
            sqlx::query(
                "INSERT INTO upload_version_target (upload_id, tenant_id, file_id) \
                 VALUES ($1, $2, $3)",
            )
            .bind(upload_id)
            .bind(tenant_id)
            .bind(file.id)
            .execute(&mut *tx)
            .await?;
        }

        reserve_quota(
            &mut tx,
            tenant_id,
            input.space_id,
            upload_id,
            input.size_bytes,
            settings.default_space_quota_bytes,
        )
        .await?;

        audit::record(
            &mut tx,
            &AuditEntry::new("upload.created")
                .tenant(tenant_id)
                .actor(actor_id)
                .target("upload_session", upload_id)
                .metadata(json!({
                    "spaceId": input.space_id,
                    "parentId": parent_id,
                    "targetFileId": target_file.as_ref().map(|file| file.id),
                    "name": name,
                    "sizeBytes": input.size_bytes,
                    "mode": mode,
                    "strategy": strategy,
                    "partSizeBytes": part_size_bytes,
                    "partCount": part_count,
                })),
        )
        .await?;
        Ok(session)
    }
    .await;

    let session = match result {
        Ok(session) => session,
        Err(error) => {
            if let Some(multipart_upload_id) = multipart_upload_id.as_deref() {
                let _ = storage
                    .abort_multipart_upload(&object_key, multipart_upload_id)
                    .await;
            }
            return Err(error);
        }
    };

    if let Err(error) = tx.commit().await {
        if let Some(multipart_upload_id) = multipart_upload_id.as_deref() {
            let _ = storage
                .abort_multipart_upload(&object_key, multipart_upload_id)
                .await;
        }
        return Err(UploadError::Database(error));
    }
    Ok(session)
}

/// Fetch one upload session owned by the actor, expiring stale sessions.
pub async fn get_upload(
    pool: &PgPool,
    actor_id: Uuid,
    upload_id: Uuid,
) -> Result<UploadSession, UploadError> {
    let mut conn = pool.acquire().await?;
    let session = fetch_owned_in_tx(&mut conn, actor_id, upload_id).await?;
    drop(conn);
    expire_if_due(pool, session).await
}

async fn mark_uploading(
    pool: &PgPool,
    actor_id: Uuid,
    upload_id: Uuid,
    allowed_statuses: &[&str],
    settings: UploadSettings,
) -> Result<UploadSession, UploadError> {
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    if session.is_active() && session.is_expired_at(Utc::now()) {
        transition_terminal(
            &mut tx,
            &mut session,
            "expired",
            "upload session expired",
            Some(actor_id),
        )
        .await?;
        tx.commit().await?;
        return Err(UploadError::Conflict("upload session expired".to_owned()));
    }
    if !allowed_statuses.contains(&session.status.as_str()) {
        return Err(UploadError::Conflict(format!(
            "upload session is {} and cannot accept data",
            session.status
        )));
    }
    if session.mode != "proxy" {
        return Err(UploadError::Validation(
            "direct uploads must use presigned URLs".to_owned(),
        ));
    }
    let now = Utc::now();
    let idle = (now + Duration::hours(settings.idle_ttl_hours)).min(session.expires_at);
    session = sqlx::query_as::<_, UploadSession>(
        "UPDATE upload_session \
         SET status = CASE WHEN status = 'created' THEN 'uploading' ELSE status END, \
             idle_expires_at = $2, updated_at = now() \
         WHERE id = $1 \
         RETURNING id, tenant_id, space_id, parent_id, name, content_type, size_bytes, \
                   mode, requested_mode, fallback_used, status, strategy, blob_id, bucket, \
                   object_key, multipart_upload_id, part_size_bytes, part_count, \
                   checksum_algorithm, expires_at, idle_expires_at, created_by, created_at, \
                   updated_at, completed_at, last_error",
    )
    .bind(upload_id)
    .bind(idle)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(session)
}

/// Stream the whole object for a single-PUT proxy upload. The session row is
/// locked for the duration of the transfer so concurrent abort/complete
/// requests serialize cleanly and cannot orphan an in-flight object.
pub async fn upload_single_stream<B>(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
    body: B,
    content_length: u64,
    settings: UploadSettings,
) -> Result<UploadSession, UploadError>
where
    B: http_body::Body<Data = bytes::Bytes> + Send + Sync + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let settings = settings.sanitized();
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    if session.is_active() && session.is_expired_at(Utc::now()) {
        transition_terminal(
            &mut tx,
            &mut session,
            "expired",
            "upload session expired",
            Some(actor_id),
        )
        .await?;
        tx.commit().await?;
        return Err(UploadError::Conflict("upload session expired".to_owned()));
    }
    if !matches!(
        session.status.as_str(),
        "created" | "uploading" | "verifying"
    ) {
        return Err(UploadError::Conflict(format!(
            "upload session is {} and cannot accept data",
            session.status
        )));
    }
    if session.strategy != "single" {
        return Err(UploadError::Validation(
            "multipart uploads must be sent to the parts endpoint".to_owned(),
        ));
    }
    if session.mode != "proxy" {
        return Err(UploadError::Validation(
            "direct uploads must use presigned URLs".to_owned(),
        ));
    }
    let expected = u64::try_from(session.size_bytes)
        .map_err(|_| UploadError::Validation("invalid upload size".to_owned()))?;
    if content_length != expected {
        return Err(UploadError::Validation(format!(
            "Content-Length must equal declared sizeBytes ({expected})"
        )));
    }

    let idle = (Utc::now() + Duration::hours(settings.idle_ttl_hours)).min(session.expires_at);
    sqlx::query(
        "UPDATE upload_session \
         SET status = 'uploading', idle_expires_at = $2, updated_at = now() \
         WHERE id = $1",
    )
    .bind(upload_id)
    .bind(idle)
    .execute(&mut *tx)
    .await?;

    storage
        .put_object_stream(&session.object_key, body, Some(expected))
        .await?;
    let head = storage.head_object(&session.object_key).await?;
    if head.content_length != expected {
        let reason = format!(
            "stored size {} does not match declared size {}",
            head.content_length, expected
        );
        tx.rollback().await?;
        let failed = mark_failed(pool, actor_id, upload_id, &reason).await?;
        cleanup_terminated_storage(storage, &failed).await;
        return Err(UploadError::Validation(reason));
    }

    let updated = sqlx::query_as::<_, UploadSession>(
        "UPDATE upload_session \
         SET status = 'verifying', idle_expires_at = $2, updated_at = now() \
         WHERE id = $1 \
         RETURNING id, tenant_id, space_id, parent_id, name, content_type, size_bytes, \
                   mode, requested_mode, fallback_used, status, strategy, blob_id, bucket, \
                   object_key, multipart_upload_id, part_size_bytes, part_count, \
                   checksum_algorithm, expires_at, idle_expires_at, created_by, created_at, \
                   updated_at, completed_at, last_error",
    )
    .bind(upload_id)
    .bind(idle)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(updated)
}

/// Expected byte size of one logical part.
pub fn expected_part_size(session: &UploadSession, part_number: i32) -> Result<u64, UploadError> {
    if session.strategy != "multipart" {
        return Err(UploadError::Validation(
            "single uploads do not have parts".to_owned(),
        ));
    }
    if part_number < 1 || part_number > session.part_count {
        return Err(UploadError::Validation(format!(
            "partNumber must be between 1 and {}",
            session.part_count
        )));
    }
    let size = if part_number < session.part_count {
        session.part_size_bytes
    } else {
        session.size_bytes - session.part_size_bytes * i64::from(part_number - 1)
    };
    u64::try_from(size).map_err(|_| UploadError::Validation("invalid part size".to_owned()))
}

/// Stream one logical part for a multipart proxy upload.
#[allow(clippy::too_many_arguments)]
pub async fn upload_part_stream<B>(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
    part_number: i32,
    body: B,
    content_length: u64,
    settings: UploadSettings,
) -> Result<cloudfile_storage::UploadedPart, UploadError>
where
    B: http_body::Body<Data = bytes::Bytes> + Send + Sync + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let session = mark_uploading(
        pool,
        actor_id,
        upload_id,
        &["created", "uploading"],
        settings,
    )
    .await?;
    let expected = expected_part_size(&session, part_number)?;
    if content_length != expected {
        return Err(UploadError::Validation(format!(
            "Content-Length for part {part_number} must be {expected}"
        )));
    }
    let multipart_upload_id = session
        .multipart_upload_id
        .as_deref()
        .ok_or_else(|| UploadError::Conflict("multipart upload is not initialized".to_owned()))?;
    let part = storage
        .upload_part_stream(
            &session.object_key,
            multipart_upload_id,
            part_number,
            body,
            expected,
        )
        .await?;
    Ok(part)
}

/// Presign a single PutObject URL for a direct-mode session.
pub async fn presign_single_upload(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
    checksum_value: Option<&str>,
    settings: UploadSettings,
) -> Result<PresignedUpload, UploadError> {
    let settings = settings.sanitized();
    let checksum = checksum_value.map(validate_checksum_value).transpose()?;
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    if session.is_active() && session.is_expired_at(Utc::now()) {
        transition_terminal(
            &mut tx,
            &mut session,
            "expired",
            "upload session expired",
            Some(actor_id),
        )
        .await?;
        tx.commit().await?;
        return Err(UploadError::Conflict("upload session expired".to_owned()));
    }
    if !session.is_active() {
        return Err(UploadError::Conflict(format!(
            "upload session is {} and cannot issue upload URLs",
            session.status
        )));
    }
    if session.mode != "direct" {
        return Err(UploadError::Validation(
            "upload session is not in direct mode".to_owned(),
        ));
    }
    if session.strategy != "single" {
        return Err(UploadError::Validation(
            "multipart uploads require per-part presigned URLs".to_owned(),
        ));
    }
    if session.status == "verifying" {
        return Err(UploadError::Conflict(
            "upload content has already been received".to_owned(),
        ));
    }

    let now = Utc::now();
    let idle = (now + Duration::hours(settings.idle_ttl_hours)).min(session.expires_at);
    sqlx::query(
        "UPDATE upload_session \
         SET status = 'uploading', idle_expires_at = $2, updated_at = now() \
         WHERE id = $1",
    )
    .bind(upload_id)
    .bind(idle)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let ttl = std::time::Duration::from_secs(
        u64::try_from(settings.presign_ttl_minutes * 60).unwrap_or(900),
    );
    let signed = storage
        .presign_put_with_checksum(&session.object_key, checksum.as_deref(), ttl)
        .await?;
    Ok(presigned_upload(
        signed,
        Utc::now() + Duration::minutes(settings.presign_ttl_minutes),
    ))
}

/// Presign an UploadPart URL for one logical part of a direct-mode multipart
/// session. The part checksum is bound into the signature.
#[allow(clippy::too_many_arguments)]
pub async fn presign_upload_part(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
    part_number: i32,
    checksum_value: &str,
    settings: UploadSettings,
) -> Result<PresignedUpload, UploadError> {
    let settings = settings.sanitized();
    let checksum = validate_checksum_value(checksum_value)?;
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    if session.is_active() && session.is_expired_at(Utc::now()) {
        transition_terminal(
            &mut tx,
            &mut session,
            "expired",
            "upload session expired",
            Some(actor_id),
        )
        .await?;
        tx.commit().await?;
        return Err(UploadError::Conflict("upload session expired".to_owned()));
    }
    if !session.is_active() {
        return Err(UploadError::Conflict(format!(
            "upload session is {} and cannot issue upload URLs",
            session.status
        )));
    }
    if session.mode != "direct" {
        return Err(UploadError::Validation(
            "upload session is not in direct mode".to_owned(),
        ));
    }
    if session.strategy != "multipart" {
        return Err(UploadError::Validation(
            "single uploads require the content presign endpoint".to_owned(),
        ));
    }
    if session.status == "verifying" {
        return Err(UploadError::Conflict(
            "upload content has already been received".to_owned(),
        ));
    }
    expected_part_size(&session, part_number)?;
    let multipart_upload_id = session
        .multipart_upload_id
        .clone()
        .ok_or_else(|| UploadError::Conflict("multipart upload is not initialized".to_owned()))?;

    let now = Utc::now();
    let idle = (now + Duration::hours(settings.idle_ttl_hours)).min(session.expires_at);
    sqlx::query(
        "UPDATE upload_session \
         SET status = 'uploading', idle_expires_at = $2, updated_at = now() \
         WHERE id = $1",
    )
    .bind(upload_id)
    .bind(idle)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let ttl = std::time::Duration::from_secs(
        u64::try_from(settings.presign_ttl_minutes * 60).unwrap_or(900),
    );
    let signed = storage
        .presign_upload_part(
            &session.object_key,
            &multipart_upload_id,
            part_number,
            &checksum,
            ttl,
        )
        .await?;
    Ok(presigned_upload(
        signed,
        Utc::now() + Duration::minutes(settings.presign_ttl_minutes),
    ))
}

/// List parts already persisted by object storage for resume/status queries.
pub async fn list_upload_parts(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
) -> Result<UploadParts, UploadError> {
    let session = get_upload(pool, actor_id, upload_id).await?;
    if session.strategy != "multipart" {
        return Ok(UploadParts {
            session,
            parts: Vec::new(),
        });
    }
    let multipart_upload_id = session
        .multipart_upload_id
        .as_deref()
        .ok_or_else(|| UploadError::Conflict("multipart upload is not initialized".to_owned()))?;
    let mut parts = storage
        .list_parts(&session.object_key, multipart_upload_id)
        .await?;
    parts.sort_by_key(|part| part.part_number);
    Ok(UploadParts { session, parts })
}

fn checksum_for(algorithm: &str, metadata: &ObjectMetadata) -> Option<(String, String)> {
    let parsed = algorithm.parse::<ChecksumAlgorithm>().ok()?;
    let value = match parsed {
        ChecksumAlgorithm::Crc64Nvme => metadata.checksum_crc64_nvme.clone(),
        ChecksumAlgorithm::Crc32C => metadata.checksum_crc32_c.clone(),
        ChecksumAlgorithm::Sha256 => metadata.checksum_sha256.clone(),
    }?;
    Some((parsed.as_str().to_owned(), value))
}

fn checksum_for_complete(algorithm: &str, result: &CompleteResult) -> Option<(String, String)> {
    let parsed = algorithm.parse::<ChecksumAlgorithm>().ok()?;
    let value = match parsed {
        ChecksumAlgorithm::Crc64Nvme => result.checksum_crc64_nvme.clone(),
        ChecksumAlgorithm::Crc32C => result.checksum_crc32_c.clone(),
        ChecksumAlgorithm::Sha256 => result.checksum_sha256.clone(),
    }?;
    Some((parsed.as_str().to_owned(), value))
}

/// Verify uploaded data and atomically commit file metadata, blob status and
/// quota settlement. Calling complete again after commit is idempotent.
pub async fn complete_upload(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
) -> Result<CompletedUpload, UploadError> {
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    let target_file_id: Option<Uuid> =
        sqlx::query_scalar("SELECT file_id FROM upload_version_target WHERE upload_id = $1")
            .bind(upload_id)
            .fetch_optional(&mut *tx)
            .await?;
    if session.status == "committed" {
        let file = if let Some(target_file_id) = target_file_id {
            sqlx::query_as::<_, File>(
                "SELECT id, tenant_id, space_id, parent_id, name, size_bytes, content_type, \
                        blob_id, created_by, created_at, updated_at \
                 FROM file WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
            )
            .bind(target_file_id)
            .bind(session.tenant_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(UploadError::NotFound)?
        } else {
            fetch_file_by_blob(&mut tx, session.tenant_id, session.blob_id, actor_id).await?
        };
        tx.commit().await?;
        return Ok(CompletedUpload { session, file });
    }
    if session.is_active() && session.is_expired_at(Utc::now()) {
        transition_terminal(
            &mut tx,
            &mut session,
            "expired",
            "upload session expired",
            Some(actor_id),
        )
        .await?;
        tx.commit().await?;
        return Err(UploadError::Conflict("upload session expired".to_owned()));
    }
    if !session.is_active() {
        return Err(UploadError::Conflict(format!(
            "upload session is {} and cannot be completed",
            session.status
        )));
    }
    if session.mode == "proxy" && session.strategy == "single" && session.status != "verifying" {
        return Err(UploadError::Conflict(
            "upload content has not been received".to_owned(),
        ));
    }

    let expected_size = u64::try_from(session.size_bytes)
        .map_err(|_| UploadError::Validation("invalid upload size".to_owned()))?;
    sqlx::query("UPDATE upload_session SET status = 'verifying', updated_at = now() WHERE id = $1")
        .bind(upload_id)
        .execute(&mut *tx)
        .await?;
    let completed_result: Option<CompleteResult> = if session.strategy == "multipart" {
        let multipart_upload_id = session.multipart_upload_id.clone().ok_or_else(|| {
            UploadError::Conflict("multipart upload is not initialized".to_owned())
        })?;
        let mut parts = storage
            .list_parts(&session.object_key, &multipart_upload_id)
            .await?;
        parts.sort_by_key(|part| part.part_number);
        let expected_numbers: Vec<i32> = (1..=session.part_count).collect();
        let actual_numbers: Vec<i32> = parts.iter().map(|part| part.part_number).collect();
        if actual_numbers != expected_numbers {
            let missing: Vec<i32> = expected_numbers
                .into_iter()
                .filter(|number| !actual_numbers.contains(number))
                .collect();
            return Err(UploadError::Conflict(format!(
                "upload is incomplete; missing parts: {missing:?}"
            )));
        }
        for part in &parts {
            let expected = expected_part_size(&session, part.part_number)?;
            if let Some(size) = part.size
                && size != expected
            {
                let reason = format!(
                    "part {} size {} does not match expected {}",
                    part.part_number, size, expected
                );
                tx.rollback().await?;
                let failed = mark_failed(pool, actor_id, upload_id, &reason).await?;
                cleanup_terminated_storage(storage, &failed).await;
                return Err(UploadError::Validation(reason));
            }
        }
        let result = storage
            .complete_multipart_upload(
                &session.object_key,
                &multipart_upload_id,
                &parts,
                None,
                Some(expected_size),
            )
            .await?;
        Some(result)
    } else {
        None
    };

    let head = match storage.head_object(&session.object_key).await {
        Ok(head) => head,
        Err(StorageError::NotFound(_)) => {
            let reason = "uploaded object is missing from storage".to_owned();
            tx.rollback().await?;
            let failed = mark_failed(pool, actor_id, upload_id, &reason).await?;
            cleanup_terminated_storage(storage, &failed).await;
            return Err(UploadError::Conflict(reason));
        }
        Err(error) => return Err(UploadError::Storage(error)),
    };
    if head.content_length != expected_size {
        let reason = format!(
            "stored size {} does not match declared size {}",
            head.content_length, expected_size
        );
        tx.rollback().await?;
        let failed = mark_failed(pool, actor_id, upload_id, &reason).await?;
        cleanup_terminated_storage(storage, &failed).await;
        return Err(UploadError::Validation(reason));
    }
    let checksum = checksum_for(&session.checksum_algorithm, &head).or_else(|| {
        completed_result
            .as_ref()
            .and_then(|result| checksum_for_complete(&session.checksum_algorithm, result))
    });
    let (checksum_algorithm, checksum_value) = match checksum {
        Some((algorithm, value)) => (algorithm, Some(value)),
        None => (session.checksum_algorithm.clone(), None),
    };

    sqlx::query(
        "UPDATE blob \
         SET status = 'committed', size_bytes = $2, checksum_algorithm = $3, \
             checksum_value = $4, updated_at = now() \
         WHERE id = $1",
    )
    .bind(session.blob_id)
    .bind(session.size_bytes)
    .bind(&checksum_algorithm)
    .bind(checksum_value.as_deref())
    .execute(&mut *tx)
    .await?;

    let commit_result: Result<File, UploadError> = if let Some(target_file_id) = target_file_id {
        version::commit_upload_version(
            &mut tx,
            actor_id,
            target_file_id,
            session.tenant_id,
            session.space_id,
            session.blob_id,
            session.size_bytes,
            session.content_type.as_deref(),
            &checksum_algorithm,
            checksum_value.as_deref(),
        )
        .await
        .map(|(file, _)| file)
        .map_err(UploadError::from)
    } else {
        metadata::create_file_in_transaction(
            &mut tx,
            actor_id,
            session.space_id,
            session.parent_id,
            &session.name,
            session.content_type.as_deref(),
            session.size_bytes,
            Some(session.blob_id),
        )
        .await
        .map_err(UploadError::Metadata)
    };
    let file = match commit_result {
        Ok(file) => file,
        Err(error) => {
            tx.rollback().await?;
            let reason = format!("metadata commit failed: {error}");
            let failed = mark_failed(pool, actor_id, upload_id, &reason).await?;
            cleanup_terminated_storage(storage, &failed).await;
            return Err(error);
        }
    };

    let committed = sqlx::query_as::<_, UploadSession>(
        "UPDATE upload_session \
         SET status = 'committed', completed_at = now(), updated_at = now(), last_error = NULL \
         WHERE id = $1 \
         RETURNING id, tenant_id, space_id, parent_id, name, content_type, size_bytes, \
                   mode, requested_mode, fallback_used, status, strategy, blob_id, bucket, \
                   object_key, multipart_upload_id, part_size_bytes, part_count, \
                   checksum_algorithm, expires_at, idle_expires_at, created_by, created_at, \
                   updated_at, completed_at, last_error",
    )
    .bind(upload_id)
    .fetch_one(&mut *tx)
    .await?;
    settle_quota(
        &mut tx,
        committed.tenant_id,
        committed.space_id,
        committed.id,
        committed.size_bytes,
    )
    .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("upload.committed")
            .tenant(committed.tenant_id)
            .actor(actor_id)
            .target("upload_session", committed.id)
            .metadata(json!({
                "fileId": file.id,
                "blobId": committed.blob_id,
                "sizeBytes": committed.size_bytes,
                "strategy": committed.strategy,
            })),
    )
    .await?;
    preview::enqueue_for_upload(
        &mut tx,
        committed.tenant_id,
        committed.blob_id,
        committed.content_type.as_deref(),
        &committed.name,
    )
    .await?;
    tx.commit().await?;
    Ok(CompletedUpload {
        session: committed,
        file,
    })
}

/// Abort an upload and release its reserved quota. Idempotent for aborted
/// sessions; committed or otherwise terminal sessions cannot be aborted.
pub async fn abort_upload(
    pool: &PgPool,
    actor_id: Uuid,
    upload_id: Uuid,
) -> Result<UploadSession, UploadError> {
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    if session.status == "aborted" {
        tx.commit().await?;
        return Ok(session);
    }
    if session.is_active() && session.is_expired_at(Utc::now()) {
        transition_terminal(
            &mut tx,
            &mut session,
            "expired",
            "upload session expired",
            Some(actor_id),
        )
        .await?;
        tx.commit().await?;
        return Err(UploadError::Conflict("upload session expired".to_owned()));
    }
    if !session.is_active() {
        return Err(UploadError::Conflict(format!(
            "upload session is {} and cannot be aborted",
            session.status
        )));
    }
    transition_terminal(
        &mut tx,
        &mut session,
        "aborted",
        "aborted by client",
        Some(actor_id),
    )
    .await?;
    tx.commit().await?;
    Ok(session)
}

/// Idempotently abort any multipart upload and delete the object key. Shared
/// by the immediate cleanup path and the durable worker task.
pub async fn cleanup_storage_objects(
    storage: &S3Storage,
    bucket: &str,
    object_key: &str,
    multipart_upload_id: Option<&str>,
) -> Result<(), StorageError> {
    if bucket != storage.bucket() {
        return Err(StorageError::InvalidConfig(format!(
            "cleanup target bucket {bucket} does not match configured bucket {}",
            storage.bucket()
        )));
    }
    if let Some(upload_id) = multipart_upload_id {
        match storage.abort_multipart_upload(object_key, upload_id).await {
            Ok(()) | Err(StorageError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
    }
    match storage.delete_object(object_key).await {
        Ok(()) | Err(StorageError::NotFound(_)) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Best-effort immediate storage cleanup after a terminal transition. The
/// queued `upload.cleanup` task remains the durable retry path.
pub async fn cleanup_terminated_storage(storage: &S3Storage, session: &UploadSession) {
    if let Err(error) = cleanup_storage_objects(
        storage,
        &session.bucket,
        &session.object_key,
        session.multipart_upload_id.as_deref(),
    )
    .await
    {
        tracing::warn!(
            upload_id = %session.id,
            error = %error,
            "immediate upload cleanup failed; cleanup task remains queued"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_upload_uses_single_threshold_and_adaptive_parts() {
        let settings = UploadSettings::default();
        assert_eq!(
            plan_upload(0, settings).expect("zero is valid"),
            ("single", 0, 0)
        );
        assert_eq!(
            plan_upload(100 * MIB, settings).expect("threshold is single"),
            ("single", 100 * MIB, 0)
        );
        let (strategy, part_size, part_count) =
            plan_upload(100 * MIB + 1, settings).expect("just over threshold");
        assert_eq!(strategy, "multipart");
        assert_eq!(part_size, 16 * MIB);
        assert_eq!(part_count, 7);

        let custom = UploadSettings {
            single_threshold_bytes: 5 * MIB,
            ..settings
        };
        let (strategy, part_size, part_count) =
            plan_upload(17 * MIB, custom).expect("custom threshold");
        assert_eq!(strategy, "multipart");
        assert_eq!(part_size, 16 * MIB);
        assert_eq!(part_count, 2);

        let (strategy, part_size, part_count) =
            plan_upload(MAX_OBJECT_BYTES, settings).expect("5 TiB uses adaptive parts");
        assert_eq!(strategy, "multipart");
        assert!((MIN_PART_BYTES..=MAX_PART_BYTES).contains(&part_size));
        assert_eq!(part_size % MIB, 0);
        assert!(part_count > 0 && i64::from(part_count) <= MAX_PARTS);
    }

    #[test]
    fn plan_upload_rejects_invalid_sizes() {
        let settings = UploadSettings::default();
        assert!(matches!(
            plan_upload(-1, settings),
            Err(UploadError::Validation(_))
        ));
        assert!(matches!(
            plan_upload(MAX_OBJECT_BYTES + 1, settings),
            Err(UploadError::Validation(_))
        ));
    }

    #[test]
    fn settings_are_clamped_to_safe_ranges() {
        let mut settings = UploadSettings {
            single_threshold_bytes: 1,
            default_space_quota_bytes: 0,
            idle_ttl_hours: 0,
            absolute_ttl_days: -1,
            presign_ttl_minutes: 0,
            direct_upload_enabled: false,
        };
        settings = settings.sanitized();
        assert_eq!(settings.single_threshold_bytes, MIN_PART_BYTES);
        assert_eq!(
            settings.default_space_quota_bytes,
            DEFAULT_SPACE_QUOTA_BYTES
        );
        assert_eq!(settings.idle_ttl_hours, IDLE_TTL_HOURS);
        assert_eq!(settings.absolute_ttl_days, ABSOLUTE_TTL_DAYS);
        assert_eq!(settings.presign_ttl_minutes, 1);
    }

    #[test]
    fn mode_selection_respects_direct_policy_and_fallback() {
        let enabled = UploadSettings::default();
        assert_eq!(
            choose_mode(None, false, enabled).expect("default proxy"),
            ("proxy".to_owned(), None, false)
        );
        assert_eq!(
            choose_mode(Some("direct"), false, enabled).expect("direct allowed"),
            ("direct".to_owned(), Some("direct".to_owned()), false)
        );
        let disabled = UploadSettings {
            direct_upload_enabled: false,
            ..enabled
        };
        assert!(matches!(
            choose_mode(Some("direct"), false, disabled),
            Err(UploadError::Validation(_))
        ));
        assert_eq!(
            choose_mode(Some("direct"), true, disabled).expect("fallback to proxy"),
            ("proxy".to_owned(), Some("direct".to_owned()), true)
        );
    }

    #[test]
    fn checksum_values_must_be_base64() {
        assert_eq!(
            validate_checksum_value(" AAAAAAAAAAA= ").expect("valid"),
            "AAAAAAAAAAA="
        );
        assert!(validate_checksum_value("").is_err());
        assert!(validate_checksum_value("has spaces").is_err());
    }

    #[test]
    fn expected_part_size_handles_final_part() {
        let session = UploadSession {
            id: Uuid::now_v7(),
            tenant_id: Uuid::now_v7(),
            space_id: Uuid::now_v7(),
            parent_id: None,
            name: "big.bin".to_owned(),
            content_type: None,
            size_bytes: 17 * MIB,
            mode: "proxy".to_owned(),
            requested_mode: None,
            fallback_used: false,
            status: "created".to_owned(),
            strategy: "multipart".to_owned(),
            blob_id: Uuid::now_v7(),
            bucket: "test".to_owned(),
            object_key: "blobs/test".to_owned(),
            multipart_upload_id: Some("upload".to_owned()),
            part_size_bytes: 16 * MIB,
            part_count: 2,
            checksum_algorithm: "CRC64NVME".to_owned(),
            expires_at: Utc::now() + Duration::days(7),
            idle_expires_at: Utc::now() + Duration::days(1),
            created_by: Some(Uuid::now_v7()),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            completed_at: None,
            last_error: None,
        };
        assert_eq!(
            expected_part_size(&session, 1).expect("part 1"),
            16 * MIB as u64
        );
        assert_eq!(expected_part_size(&session, 2).expect("part 2"), MIB as u64);
        assert!(expected_part_size(&session, 0).is_err());
        assert!(expected_part_size(&session, 3).is_err());
    }
}
