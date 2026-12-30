//! Unified upload sessions for proxy uploads (architecture D4/D8/O3).
//!
//! Sessions are the only way file bytes enter storage. A session reserves
//! quota up front, streams a single object or logical parts through the API,
//! verifies the stored object, and atomically commits file metadata together
//! with blob state and quota settlement. Direct uploads will reuse the same
//! session state machine in stage 3.
//!
//! Control-plane/data-plane separation: every state change runs in a short
//! PostgreSQL transaction; all object-storage I/O (multipart create, streaming
//! PUT, ListParts/Complete, HEAD, preview pack sealing) runs outside database
//! connections, transactions and row locks. Concurrent writers are serialized
//! through database CAS tokens and leases rather than in-memory state.

use std::{
    collections::BTreeMap,
    pin::Pin,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    task::{Context, Poll, Waker},
    time::{Duration as StdDuration, Instant},
};

use bytes::Bytes;
use chrono::{DateTime, Duration, Utc};
use http_body::{Body as HttpBody, Frame};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use tokio::sync::watch;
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

const SESSION_COLUMNS: &str = "id, tenant_id, space_id, parent_id, name, content_type, \
    size_bytes, mode, requested_mode, fallback_used, status, strategy, blob_id, bucket, \
    object_key, multipart_upload_id, part_size_bytes, part_count, checksum_algorithm, \
    expires_at, idle_expires_at, created_by, created_at, updated_at, completed_at, \
    last_error, control_token, control_lease_expires_at, control_started_at";

/// Upload policy values from O3, configurable per deployment and test.
#[derive(Debug, Clone, Copy)]
pub struct UploadSettings {
    pub single_threshold_bytes: i64,
    pub default_space_quota_bytes: i64,
    pub idle_ttl_hours: i64,
    pub absolute_ttl_days: i64,
    pub presign_ttl_minutes: i64,
    pub direct_upload_enabled: bool,
    pub control_lease_seconds: i64,
    pub stream_idle_timeout_seconds: u64,
    pub stream_timeout_seconds: u64,
    pub max_concurrent_streams: usize,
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
            control_lease_seconds: 60,
            stream_idle_timeout_seconds: 30,
            stream_timeout_seconds: 3600,
            max_concurrent_streams: 32,
        }
    }
}

impl UploadSettings {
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
        self.control_lease_seconds = self.control_lease_seconds.clamp(5, 600);
        self.stream_idle_timeout_seconds = self.stream_idle_timeout_seconds.clamp(1, 3600);
        self.stream_timeout_seconds = self.stream_timeout_seconds.clamp(1, 86_400);
        self.max_concurrent_streams = self.max_concurrent_streams.clamp(1, 1024);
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
    InProgress(String),
    StateConflict(String),
    RequestTimeout(String),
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
            Self::InProgress(message) => f.write_str(message),
            Self::StateConflict(message) => f.write_str(message),
            Self::RequestTimeout(message) => f.write_str(message),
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
    pub control_token: Option<Uuid>,
    pub control_lease_expires_at: Option<DateTime<Utc>>,
    pub control_started_at: Option<DateTime<Utc>>,
}

impl UploadSession {
    pub fn is_active(&self) -> bool {
        matches!(
            self.status.as_str(),
            "preparing" | "created" | "uploading" | "verifying" | "committing"
        )
    }

    pub fn is_expired_at(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at || now >= self.idle_expires_at
    }

    pub fn owns_control_token(&self, token: Uuid) -> bool {
        self.control_token == Some(token)
    }

    pub fn control_lease_active_at(&self, now: DateTime<Utc>) -> bool {
        self.control_token.is_some()
            && self
                .control_lease_expires_at
                .is_some_and(|expires_at| expires_at > now)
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
    sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(
        "SELECT u.id, u.tenant_id, u.space_id, u.parent_id, u.name, u.content_type, \
                u.size_bytes, u.mode, u.requested_mode, u.fallback_used, u.status, \
                u.strategy, u.blob_id, u.bucket, u.object_key, u.multipart_upload_id, \
                u.part_size_bytes, u.part_count, u.checksum_algorithm, u.expires_at, \
                u.idle_expires_at, u.created_by, u.created_at, u.updated_at, \
                u.completed_at, u.last_error, u.control_token, \
                u.control_lease_expires_at, u.control_started_at \
         FROM upload_session u \
         JOIN app_user a ON a.id = u.created_by AND a.tenant_id = u.tenant_id \
         WHERE u.id = $1 AND u.created_by = $2 AND a.status = 'active' \
         FOR UPDATE OF u",
    ))
    .bind(upload_id)
    .bind(actor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(UploadError::NotFound)
}

async fn fetch_session_in_tx(
    conn: &mut PgConnection,
    upload_id: Uuid,
) -> Result<Option<UploadSession>, UploadError> {
    Ok(
        sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM upload_session WHERE id = $1 FOR UPDATE"
        )))
        .bind(upload_id)
        .fetch_optional(&mut *conn)
        .await?,
    )
}

async fn fetch_file_by_blob(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    blob_id: Uuid,
    created_by: Uuid,
) -> Result<File, UploadError> {
    sqlx::query_as::<_, File>(
        "SELECT id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                content_type, blob_id, created_by, created_at, updated_at \
         FROM node \
         WHERE tenant_id = $1 AND kind = 'file' AND blob_id = $2 AND created_by = $3 \
           AND deleted_at IS NULL \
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
         SET status = $2, updated_at = now(), last_error = $3, \
             control_token = NULL, control_lease_expires_at = NULL, \
             control_started_at = NULL \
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
    session.control_token = None;
    session.control_lease_expires_at = None;
    session.control_started_at = None;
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
    let Some(mut locked) = fetch_session_in_tx(&mut tx, session.id).await? else {
        tx.rollback().await?;
        return Err(UploadError::NotFound);
    };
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
        cancel_active_upload(locked.id);
    }
    tx.commit().await?;
    Ok(locked)
}

async fn expire_attempt_if_due(
    pool: &PgPool,
    upload_id: Uuid,
) -> Result<Option<UploadSession>, UploadError> {
    let mut tx = pool.begin().await?;
    let Some(mut session) = fetch_session_in_tx(&mut tx, upload_id).await? else {
        tx.rollback().await?;
        return Ok(None);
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
        tx.commit().await?;
        cancel_active_upload(upload_id);
        return Ok(Some(session));
    }
    tx.rollback().await?;
    Ok(None)
}

async fn fail_attempt_with_token(
    pool: &PgPool,
    actor_id: Uuid,
    upload_id: Uuid,
    token: Uuid,
    reason: &str,
) -> Result<Option<UploadSession>, UploadError> {
    let mut tx = pool.begin().await?;
    let Some(mut session) = fetch_session_in_tx(&mut tx, upload_id).await? else {
        tx.rollback().await?;
        return Ok(None);
    };
    if session.created_by != Some(actor_id)
        || !session.is_active()
        || !session.owns_control_token(token)
    {
        tx.commit().await?;
        return Ok(None);
    }
    transition_terminal(&mut tx, &mut session, "failed", reason, Some(actor_id)).await?;
    tx.commit().await?;
    cancel_active_upload(upload_id);
    Ok(Some(session))
}

async fn reset_attempt(
    pool: &PgPool,
    upload_id: Uuid,
    token: Uuid,
    previous_status: &str,
    reason: &str,
) -> Result<(), UploadError> {
    sqlx::query(
        "UPDATE upload_session \
         SET status = $3, control_token = NULL, control_lease_expires_at = NULL, \
             control_started_at = NULL, last_error = $4, updated_at = now() \
         WHERE id = $1 AND status IN ('uploading', 'committing') AND control_token = $2",
    )
    .bind(upload_id)
    .bind(token)
    .bind(previous_status)
    .bind(reason)
    .execute(pool)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// In-process cancellation + stream limits (acceleration only; DB CAS/lease is
// the source of truth).
// ---------------------------------------------------------------------------

type UploadCancels = Mutex<BTreeMap<Uuid, (Uuid, watch::Sender<bool>)>>;

static UPLOAD_CANCELS: LazyLock<UploadCancels> = LazyLock::new(|| Mutex::new(BTreeMap::new()));

struct CancelGuard {
    upload_id: Uuid,
    token: Uuid,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        let mut cancels = UPLOAD_CANCELS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cancels
            .get(&self.upload_id)
            .is_some_and(|(token, _)| *token == self.token)
        {
            cancels.remove(&self.upload_id);
        }
    }
}

fn register_cancel(upload_id: Uuid, token: Uuid) -> (CancelGuard, watch::Receiver<bool>) {
    let (tx, rx) = watch::channel(false);
    let mut cancels = UPLOAD_CANCELS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, previous)) = cancels.insert(upload_id, (token, tx)) {
        let _ = previous.send(true);
    }
    (CancelGuard { upload_id, token }, rx)
}

/// Ask any in-process stream currently owning `upload_id` to stop promptly.
/// The database state transition is what actually decides the outcome.
pub fn cancel_active_upload(upload_id: Uuid) {
    let cancels = UPLOAD_CANCELS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, sender)) = cancels.get(&upload_id) {
        let _ = sender.send(true);
    }
}

struct StreamState {
    bytes_read: AtomicU64,
    cancelled: AtomicBool,
    idle_timed_out: AtomicBool,
    total_timed_out: AtomicBool,
    last_frame: Mutex<Instant>,
    waker: Mutex<Option<Waker>>,
}

impl StreamState {
    fn new() -> Self {
        Self {
            bytes_read: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
            idle_timed_out: AtomicBool::new(false),
            total_timed_out: AtomicBool::new(false),
            last_frame: Mutex::new(Instant::now()),
            waker: Mutex::new(None),
        }
    }

    fn wake(&self) {
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.wake();
    }

    fn failure(&self) -> Option<String> {
        if self.cancelled.load(Ordering::SeqCst) {
            Some("upload was cancelled".to_owned())
        } else if self.total_timed_out.load(Ordering::SeqCst) {
            Some("upload stream exceeded the maximum duration".to_owned())
        } else if self.idle_timed_out.load(Ordering::SeqCst) {
            Some("upload stream timed out waiting for request body data".to_owned())
        } else {
            None
        }
    }
}

struct GuardedBody<B> {
    inner: Pin<Box<B>>,
    state: Arc<StreamState>,
}

impl<B> GuardedBody<B> {
    fn new(inner: B, state: Arc<StreamState>) -> Self {
        Self {
            inner: Box::pin(inner),
            state,
        }
    }
}

impl<B> HttpBody for GuardedBody<B>
where
    B: HttpBody<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    type Data = Bytes;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        if let Some(reason) = self.state.failure() {
            return Poll::Ready(Some(Err(Box::new(std::io::Error::other(reason)))));
        }
        match self.inner.as_mut().poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    self.state
                        .bytes_read
                        .fetch_add(data.len() as u64, Ordering::SeqCst);
                }
                *self
                    .state
                    .last_frame
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
                Poll::Ready(Some(Ok(frame)))
            }
            Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(error.into()))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => {
                *self
                    .state
                    .waker
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cx.waker().clone());
                if let Some(reason) = self.state.failure() {
                    return Poll::Ready(Some(Err(Box::new(std::io::Error::other(reason)))));
                }
                Poll::Pending
            }
        }
    }
}

fn spawn_stream_watchdog(
    mut cancel_rx: watch::Receiver<bool>,
    state: Arc<StreamState>,
    idle_timeout: StdDuration,
    total_timeout: StdDuration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let started = Instant::now();
        let total_deadline = started + total_timeout;
        loop {
            let now = Instant::now();
            if now >= total_deadline {
                state.total_timed_out.store(true, Ordering::SeqCst);
                state.wake();
                break;
            }
            let last_frame = *state
                .last_frame
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if now.duration_since(last_frame) >= idle_timeout {
                state.idle_timed_out.store(true, Ordering::SeqCst);
                state.wake();
                break;
            }
            let wait = idle_timeout
                .saturating_sub(now.duration_since(last_frame))
                .min(total_deadline.saturating_duration_since(now))
                .min(StdDuration::from_millis(100))
                .max(StdDuration::from_millis(10));
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                changed = cancel_rx.changed() => {
                    if changed.is_err() || *cancel_rx.borrow() {
                        state.cancel();
                        break;
                    }
                }
            }
        }
    })
}

fn spawn_heartbeat(
    pool: PgPool,
    upload_id: Uuid,
    token: Uuid,
    expected_status: &'static str,
    lease_seconds: i64,
    state: Arc<StreamState>,
) -> tokio::task::JoinHandle<()> {
    let interval_seconds = (lease_seconds / 3).max(1) as u64;
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(StdDuration::from_secs(interval_seconds)).await;
            let result = sqlx::query(
                "UPDATE upload_session \
                 SET control_lease_expires_at = now() + make_interval(secs => $3), \
                     updated_at = now() \
                 WHERE id = $1 AND status = $4 AND control_token = $2",
            )
            .bind(upload_id)
            .bind(token)
            .bind(lease_seconds as f64)
            .bind(expected_status)
            .execute(&pool)
            .await;
            match result {
                Ok(done) if done.rows_affected() == 1 => {}
                Ok(_) => {
                    tracing::info!(
                        upload_id = %upload_id,
                        status = expected_status,
                        "upload control lease was lost; cancelling data-plane operation"
                    );
                    state.cancel();
                    break;
                }
                Err(error) => {
                    tracing::warn!(
                        upload_id = %upload_id,
                        error = %error,
                        "upload control lease heartbeat failed"
                    );
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Lifecycle: create, fetch, stale recovery
// ---------------------------------------------------------------------------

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
        && metadata::name_taken(&mut tx, input.space_id, parent_id, &name, None).await?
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
    let multipart = strategy == "multipart";
    let control_token = multipart.then(Uuid::now_v7);
    let control_lease_expires_at =
        control_token.map(|_| now + Duration::seconds(settings.control_lease_seconds));
    let initial_status = if multipart { "preparing" } else { "created" };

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

    let session = sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO upload_session \
         (id, tenant_id, space_id, parent_id, name, content_type, size_bytes, mode, \
          requested_mode, fallback_used, status, strategy, blob_id, bucket, object_key, \
          multipart_upload_id, part_size_bytes, part_count, checksum_algorithm, \
          expires_at, idle_expires_at, created_by, control_token, \
          control_lease_expires_at, control_started_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, \
                 $15, NULL, $16, $17, $18, $19, $20, $21, $22, $23, $24) \
         RETURNING {SESSION_COLUMNS}"
    )))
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
    .bind(initial_status)
    .bind(strategy)
    .bind(blob_id)
    .bind(storage.bucket())
    .bind(&object_key)
    .bind(part_size_bytes)
    .bind(part_count)
    .bind(storage.checksum_algorithm().as_str())
    .bind(expires_at)
    .bind(idle_expires_at)
    .bind(actor_id)
    .bind(control_token)
    .bind(control_lease_expires_at)
    .bind(control_token.map(|_| now))
    .fetch_one(&mut *tx)
    .await?;

    if let Some(file) = &target_file {
        sqlx::query(
            "INSERT INTO upload_version_target (upload_id, tenant_id, node_id) \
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
    tx.commit().await?;

    if !multipart {
        return Ok(session);
    }
    let token = control_token.expect("multipart control token");
    let multipart_upload_id = match storage.create_multipart_upload(&object_key).await {
        Ok(upload_id) => upload_id,
        Err(error) => {
            let reason = format!("create multipart upload failed: {error}");
            if let Ok(Some(failed)) =
                fail_attempt_with_token(pool, actor_id, upload_id, token, &reason).await
            {
                cleanup_terminated_storage(storage, &failed).await;
            }
            return Err(UploadError::Storage(error));
        }
    };
    let updated = sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
        "UPDATE upload_session \
         SET multipart_upload_id = $2, status = 'created', control_token = NULL, \
             control_lease_expires_at = NULL, control_started_at = NULL, updated_at = now() \
         WHERE id = $1 AND status = 'preparing' AND control_token = $3 \
           AND control_lease_expires_at > now() \
         RETURNING {SESSION_COLUMNS}"
    )))
    .bind(upload_id)
    .bind(&multipart_upload_id)
    .bind(token)
    .fetch_optional(pool)
    .await?;
    match updated {
        Some(session) => Ok(session),
        None => {
            // Abort/expire/lease-loss raced the external multipart creation.
            let _ = storage
                .abort_multipart_upload(&object_key, &multipart_upload_id)
                .await;
            let _ = storage.delete_object(&object_key).await;
            Err(UploadError::StateConflict(
                "upload session changed while preparing multipart upload".to_owned(),
            ))
        }
    }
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

/// Expire active upload sessions past their absolute or idle deadline, fail
/// stale `preparing` sessions (aborting any orphan multipart upload), and
/// recover expired leases on `uploading`/`committing` sessions. Used by the
/// background worker; every transition is short and CAS-guarded.
pub async fn expire_stale_uploads(
    pool: &PgPool,
    storage: &S3Storage,
    limit: i64,
) -> Result<usize, UploadError> {
    let limit = limit.clamp(1, 1000);
    let mut expired = 0usize;
    let candidates: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM upload_session \
         WHERE status IN ('preparing', 'created', 'uploading', 'verifying', 'committing') \
           AND (expires_at <= now() OR idle_expires_at <= now()) \
         ORDER BY expires_at ASC, id ASC \
         LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    for upload_id in candidates {
        let mut tx = pool.begin().await?;
        let Some(mut session) = fetch_session_in_tx(&mut tx, upload_id).await? else {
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
            tx.commit().await?;
            cleanup_terminated_storage(storage, &session).await;
            cancel_active_upload(upload_id);
            expired += 1;
        } else {
            tx.commit().await?;
        }
    }

    // Stale multipart preparation whose lease expired (process crash between DB
    // insert and S3 create/CAS update).
    let stale_preparing: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM upload_session \
         WHERE status = 'preparing' \
           AND (control_lease_expires_at IS NULL OR control_lease_expires_at <= now()) \
         ORDER BY id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    for upload_id in stale_preparing {
        let mut tx = pool.begin().await?;
        let Some(mut session) = fetch_session_in_tx(&mut tx, upload_id).await? else {
            tx.rollback().await?;
            continue;
        };
        if session.status == "preparing"
            && !session
                .control_lease_expires_at
                .is_some_and(|expires_at| expires_at > Utc::now())
        {
            let actor_id = session.created_by;
            transition_terminal(
                &mut tx,
                &mut session,
                "failed",
                "multipart upload preparation expired",
                actor_id,
            )
            .await?;
            tx.commit().await?;
            cleanup_terminated_storage(storage, &session).await;
            cancel_active_upload(upload_id);
        } else {
            tx.commit().await?;
        }
    }

    // Stale upload control leases: recover to a retryable state while keeping
    // quota reserved. The old writer's heartbeat/final CAS will lose.
    let stale_uploading: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM upload_session \
         WHERE status = 'uploading' AND control_token IS NOT NULL \
           AND control_lease_expires_at <= now() \
           AND expires_at > now() AND idle_expires_at > now() \
         ORDER BY id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    for upload_id in stale_uploading {
        let updated = sqlx::query(
            "UPDATE upload_session \
             SET status = 'created', control_token = NULL, \
                 control_lease_expires_at = NULL, control_started_at = NULL, \
                 last_error = 'upload control lease expired; retry allowed', updated_at = now() \
             WHERE id = $1 AND status = 'uploading' \
               AND control_token IS NOT NULL AND control_lease_expires_at <= now()",
        )
        .bind(upload_id)
        .execute(pool)
        .await?
        .rows_affected();
        if updated == 1 {
            cancel_active_upload(upload_id);
        }
    }
    let stale_committing: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM upload_session \
         WHERE status = 'committing' AND control_token IS NOT NULL \
           AND control_lease_expires_at <= now() \
           AND expires_at > now() AND idle_expires_at > now() \
         ORDER BY id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    for upload_id in stale_committing {
        let updated = sqlx::query(
            "UPDATE upload_session \
             SET status = 'verifying', control_token = NULL, \
                 control_lease_expires_at = NULL, control_started_at = NULL, \
                 last_error = 'upload commit lease expired; retry allowed', updated_at = now() \
             WHERE id = $1 AND status = 'committing' \
               AND control_token IS NOT NULL AND control_lease_expires_at <= now()",
        )
        .bind(upload_id)
        .execute(pool)
        .await?
        .rows_affected();
        if updated == 1 {
            cancel_active_upload(upload_id);
        }
    }
    Ok(expired)
}

async fn abort_orphan_multipart_best_effort(storage: &S3Storage, object_key: &str) {
    match storage.abort_multipart_uploads_for_key(object_key).await {
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(
                object_key = %object_key,
                error = %error,
                "failed to list/abort orphan multipart uploads"
            );
        }
    }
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
        cancel_active_upload(upload_id);
        return Err(UploadError::StateConflict(
            "upload session expired".to_owned(),
        ));
    }
    if !allowed_statuses.contains(&session.status.as_str()) {
        return Err(UploadError::StateConflict(format!(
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
    session = sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
        "UPDATE upload_session \
         SET status = CASE WHEN status = 'created' THEN 'uploading' ELSE status END, \
             idle_expires_at = $2, updated_at = now() \
         WHERE id = $1 \
         RETURNING {SESSION_COLUMNS}"
    )))
    .bind(upload_id)
    .bind(idle)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(session)
}

// ---------------------------------------------------------------------------
// Data plane: streaming single upload
// ---------------------------------------------------------------------------

enum StreamClaim {
    AlreadyReceived(UploadSession),
    Writer { session: UploadSession, token: Uuid },
}

async fn claim_single_stream(
    pool: &PgPool,
    actor_id: Uuid,
    upload_id: Uuid,
    content_length: u64,
    settings: UploadSettings,
) -> Result<StreamClaim, UploadError> {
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
        cancel_active_upload(upload_id);
        return Err(UploadError::StateConflict(
            "upload session expired".to_owned(),
        ));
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
    match session.status.as_str() {
        "verifying" => {
            tx.commit().await?;
            return Ok(StreamClaim::AlreadyReceived(session));
        }
        "created" => {}
        "uploading" => {
            if session.control_lease_active_at(Utc::now()) {
                return Err(UploadError::InProgress(
                    "another upload request is already in progress for this session".to_owned(),
                ));
            }
        }
        "preparing" | "committing" => {
            return Err(UploadError::StateConflict(format!(
                "upload session is {} and cannot accept data",
                session.status
            )));
        }
        other => {
            return Err(UploadError::StateConflict(format!(
                "upload session is {other} and cannot accept data"
            )));
        }
    }
    let now = Utc::now();
    let token = Uuid::now_v7();
    let lease_expires = now + Duration::seconds(settings.control_lease_seconds);
    let idle = (now + Duration::hours(settings.idle_ttl_hours)).min(session.expires_at);
    session = sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
        "UPDATE upload_session \
         SET status = 'uploading', control_token = $2, \
             control_lease_expires_at = $3, control_started_at = $4, \
             idle_expires_at = $5, last_error = NULL, updated_at = now() \
         WHERE id = $1 \
         RETURNING {SESSION_COLUMNS}"
    )))
    .bind(upload_id)
    .bind(token)
    .bind(lease_expires)
    .bind(now)
    .bind(idle)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StreamClaim::Writer { session, token })
}

async fn cleanup_if_session_terminal(
    pool: &PgPool,
    storage: &S3Storage,
    upload_id: Uuid,
    session: &UploadSession,
) {
    let status: Option<String> =
        match sqlx::query_scalar("SELECT status FROM upload_session WHERE id = $1")
            .bind(upload_id)
            .fetch_optional(pool)
            .await
        {
            Ok(status) => status,
            Err(error) => {
                tracing::warn!(
                    upload_id = %upload_id,
                    error = %error,
                    "failed to check upload status after lost control token"
                );
                return;
            }
        };
    if status.is_some_and(|value| matches!(value.as_str(), "failed" | "aborted" | "expired"))
        && let Err(error) = cleanup_storage_objects(
            storage,
            &session.bucket,
            &session.object_key,
            session.multipart_upload_id.as_deref(),
        )
        .await
    {
        tracing::warn!(
            upload_id = %upload_id,
            error = %error,
            "failed to clean up terminal upload after late writer completion"
        );
    }
}

async fn fail_attempt_and_cleanup(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
    token: Uuid,
    session: &UploadSession,
    reason: &str,
) {
    match fail_attempt_with_token(pool, actor_id, upload_id, token, reason).await {
        Ok(Some(failed)) => cleanup_terminated_storage(storage, &failed).await,
        Ok(None) => cleanup_if_session_terminal(pool, storage, upload_id, session).await,
        Err(error) => {
            tracing::warn!(
                upload_id = %upload_id,
                error = %error,
                "failed to record terminal upload failure"
            );
        }
    }
}

/// Stream the whole object for a single-PUT proxy upload. The session row is
/// claimed with a short CAS/lease transaction; the request body then streams
/// to S3 with no database connection, transaction or row lock held.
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
    let (session, token) =
        match claim_single_stream(pool, actor_id, upload_id, content_length, settings).await? {
            StreamClaim::AlreadyReceived(session) => return Ok(session),
            StreamClaim::Writer { session, token } => (session, token),
        };
    let expected = u64::try_from(session.size_bytes)
        .map_err(|_| UploadError::Validation("invalid upload size".to_owned()))?;

    let (_cancel_guard, cancel_rx) = register_cancel(upload_id, token);
    let state = Arc::new(StreamState::new());
    let remaining = (session.expires_at - Utc::now())
        .to_std()
        .unwrap_or(StdDuration::ZERO);
    let total_timeout = StdDuration::from_secs(settings.stream_timeout_seconds).min(remaining);
    if total_timeout.is_zero() {
        if let Some(expired) = expire_attempt_if_due(pool, upload_id).await? {
            cleanup_terminated_storage(storage, &expired).await;
        }
        return Err(UploadError::StateConflict(
            "upload session expired".to_owned(),
        ));
    }
    let idle_timeout = StdDuration::from_secs(settings.stream_idle_timeout_seconds);
    let watchdog = spawn_stream_watchdog(cancel_rx, state.clone(), idle_timeout, total_timeout);
    let heartbeat = spawn_heartbeat(
        pool.clone(),
        upload_id,
        token,
        "uploading",
        settings.control_lease_seconds,
        state.clone(),
    );

    let body = GuardedBody::new(body, state.clone());
    let put_result = storage
        .put_object_stream(&session.object_key, body, Some(expected))
        .await;
    heartbeat.abort();
    watchdog.abort();

    match put_result {
        Ok(_) => {
            if state.cancelled.load(Ordering::SeqCst) {
                cleanup_if_session_terminal(pool, storage, upload_id, &session).await;
                return Err(UploadError::StateConflict(
                    "upload was cancelled before verification completed".to_owned(),
                ));
            }
            let bytes_read = state.bytes_read.load(Ordering::SeqCst);
            if bytes_read != expected {
                let reason =
                    format!("stored size {bytes_read} does not match declared size {expected}");
                fail_attempt_and_cleanup(
                    pool, storage, actor_id, upload_id, token, &session, &reason,
                )
                .await;
                return Err(UploadError::Validation(reason));
            }
            let now = Utc::now();
            let idle = (now + Duration::hours(settings.idle_ttl_hours)).min(session.expires_at);
            let updated = sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
                "UPDATE upload_session \
                 SET status = 'verifying', control_token = NULL, \
                     control_lease_expires_at = NULL, control_started_at = NULL, \
                     last_error = NULL, idle_expires_at = $3, updated_at = now() \
                 WHERE id = $1 AND status = 'uploading' AND control_token = $2 \
                 RETURNING {SESSION_COLUMNS}"
            )))
            .bind(upload_id)
            .bind(token)
            .bind(idle)
            .fetch_optional(pool)
            .await?;
            match updated {
                Some(session) => Ok(session),
                None => {
                    cleanup_if_session_terminal(pool, storage, upload_id, &session).await;
                    Err(UploadError::StateConflict(
                        "upload session changed before content verification completed".to_owned(),
                    ))
                }
            }
        }
        Err(error) => {
            if let Some(reason) = state.failure() {
                if state.total_timed_out.load(Ordering::SeqCst)
                    || state.idle_timed_out.load(Ordering::SeqCst)
                {
                    if let Some(expired) = expire_attempt_if_due(pool, upload_id).await? {
                        cleanup_terminated_storage(storage, &expired).await;
                        return Err(UploadError::StateConflict(
                            "upload session expired".to_owned(),
                        ));
                    }
                    reset_attempt(pool, upload_id, token, "created", &reason).await?;
                    return Err(UploadError::RequestTimeout(reason));
                }
                return Err(UploadError::StateConflict(reason));
            }
            let reason = format!("upload transfer failed: {error}");
            reset_attempt(pool, upload_id, token, "created", &reason).await?;
            Err(UploadError::Storage(error))
        }
    }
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
    let settings = settings.sanitized();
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
    let multipart_upload_id = session.multipart_upload_id.as_deref().ok_or_else(|| {
        UploadError::StateConflict("multipart upload is not initialized".to_owned())
    })?;
    let state = Arc::new(StreamState::new());
    let remaining = (session.expires_at - Utc::now())
        .to_std()
        .unwrap_or(StdDuration::ZERO);
    let total_timeout = StdDuration::from_secs(settings.stream_timeout_seconds).min(remaining);
    if total_timeout.is_zero() {
        return Err(UploadError::RequestTimeout(
            "upload session expired".to_owned(),
        ));
    }
    let (_tx, cancel_rx) = watch::channel(false);
    let watchdog = spawn_stream_watchdog(
        cancel_rx,
        state.clone(),
        StdDuration::from_secs(settings.stream_idle_timeout_seconds),
        total_timeout,
    );
    let body = GuardedBody::new(body, state.clone());
    let part_result = storage
        .upload_part_stream(
            &session.object_key,
            multipart_upload_id,
            part_number,
            body,
            expected,
        )
        .await;
    watchdog.abort();
    match part_result {
        Ok(part) => {
            if state.bytes_read.load(Ordering::SeqCst) != expected {
                return Err(UploadError::Validation(format!(
                    "part {part_number} body length does not match declared size {expected}"
                )));
            }
            Ok(part)
        }
        Err(error) => {
            if let Some(reason) = state.failure()
                && (state.total_timed_out.load(Ordering::SeqCst)
                    || state.idle_timed_out.load(Ordering::SeqCst))
            {
                return Err(UploadError::RequestTimeout(reason));
            }
            Err(UploadError::Storage(error))
        }
    }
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
        cancel_active_upload(upload_id);
        return Err(UploadError::StateConflict(
            "upload session expired".to_owned(),
        ));
    }
    if !matches!(session.status.as_str(), "created" | "uploading") {
        if session.status == "verifying" {
            return Err(UploadError::Conflict(
                "upload content has already been received".to_owned(),
            ));
        }
        return Err(UploadError::StateConflict(format!(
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
        cancel_active_upload(upload_id);
        return Err(UploadError::StateConflict(
            "upload session expired".to_owned(),
        ));
    }
    if !matches!(session.status.as_str(), "created" | "uploading") {
        if session.status == "verifying" {
            return Err(UploadError::Conflict(
                "upload content has already been received".to_owned(),
            ));
        }
        return Err(UploadError::StateConflict(format!(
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
    expected_part_size(&session, part_number)?;
    let multipart_upload_id = session.multipart_upload_id.clone().ok_or_else(|| {
        UploadError::StateConflict("multipart upload is not initialized".to_owned())
    })?;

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
    let Some(multipart_upload_id) = session.multipart_upload_id.as_deref() else {
        if session.status == "preparing" {
            return Ok(UploadParts {
                session,
                parts: Vec::new(),
            });
        }
        return Err(UploadError::StateConflict(
            "multipart upload is not initialized".to_owned(),
        ));
    };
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

// ---------------------------------------------------------------------------
// Final commit: claim -> data plane verification -> short finalize transaction
// ---------------------------------------------------------------------------

enum CommitClaim {
    AlreadyCommitted {
        session: UploadSession,
        file: File,
    },
    Claimed {
        session: UploadSession,
        token: Uuid,
        previous_status: String,
    },
}

async fn claim_commit(
    pool: &PgPool,
    actor_id: Uuid,
    upload_id: Uuid,
    settings: UploadSettings,
) -> Result<CommitClaim, UploadError> {
    let mut tx = pool.begin().await?;
    let mut session = fetch_owned_in_tx(&mut tx, actor_id, upload_id).await?;
    let target_file_id: Option<Uuid> =
        sqlx::query_scalar("SELECT node_id FROM upload_version_target WHERE upload_id = $1")
            .bind(upload_id)
            .fetch_optional(&mut *tx)
            .await?;
    if session.status == "committed" {
        let file = if let Some(target_file_id) = target_file_id {
            sqlx::query_as::<_, File>(
                "SELECT id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                        content_type, blob_id, created_by, created_at, updated_at \
                 FROM node WHERE id = $1 AND tenant_id = $2 AND kind = 'file' AND deleted_at IS NULL",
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
        return Ok(CommitClaim::AlreadyCommitted { session, file });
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
        cancel_active_upload(upload_id);
        return Err(UploadError::StateConflict(
            "upload session expired".to_owned(),
        ));
    }
    if !session.is_active() {
        return Err(UploadError::StateConflict(format!(
            "upload session is {} and cannot be completed",
            session.status
        )));
    }
    if session.mode == "proxy"
        && session.strategy == "single"
        && matches!(session.status.as_str(), "created" | "uploading")
    {
        return Err(UploadError::StateConflict(
            "upload content has not been received".to_owned(),
        ));
    }
    let previous_status = match session.status.as_str() {
        "committing" => {
            if session.control_lease_active_at(Utc::now()) {
                return Err(UploadError::InProgress(
                    "upload completion is already in progress for this session".to_owned(),
                ));
            }
            "verifying".to_owned()
        }
        "created" | "uploading" | "verifying" => session.status.clone(),
        "preparing" => {
            return Err(UploadError::StateConflict(
                "multipart upload is not initialized".to_owned(),
            ));
        }
        other => {
            return Err(UploadError::StateConflict(format!(
                "upload session is {other} and cannot be completed"
            )));
        }
    };
    if session.strategy == "multipart" && session.multipart_upload_id.is_none() {
        return Err(UploadError::StateConflict(
            "multipart upload is not initialized".to_owned(),
        ));
    }
    let now = Utc::now();
    let token = Uuid::now_v7();
    let lease_expires = now + Duration::seconds(settings.control_lease_seconds);
    session = sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
        "UPDATE upload_session \
         SET status = 'committing', control_token = $2, \
             control_lease_expires_at = $3, control_started_at = $4, updated_at = now() \
         WHERE id = $1 \
         RETURNING {SESSION_COLUMNS}"
    )))
    .bind(upload_id)
    .bind(token)
    .bind(lease_expires)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(CommitClaim::Claimed {
        session,
        token,
        previous_status,
    })
}

#[derive(FromRow)]
struct FileRequestFinalizeRow {
    revoked_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    max_files: i32,
    max_total_bytes: i64,
    uploaded_files: i32,
    uploaded_bytes: i64,
}

#[allow(clippy::too_many_arguments)]
async fn finalize_commit_in_tx(
    conn: &mut PgConnection,
    actor_id: Uuid,
    upload_id: Uuid,
    token: Uuid,
    session: &UploadSession,
    checksum_algorithm: &str,
    checksum_value: Option<&str>,
) -> Result<(UploadSession, File), UploadError> {
    let locked = fetch_session_in_tx(conn, upload_id)
        .await?
        .ok_or(UploadError::NotFound)?;
    if locked.status != "committing" || !locked.owns_control_token(token) {
        return Err(UploadError::InProgress(
            "upload session changed while committing".to_owned(),
        ));
    }
    let target_file_id: Option<Uuid> =
        sqlx::query_scalar("SELECT node_id FROM upload_version_target WHERE upload_id = $1")
            .bind(upload_id)
            .fetch_optional(&mut *conn)
            .await?;

    sqlx::query(
        "UPDATE blob \
         SET status = 'committed', size_bytes = $2, checksum_algorithm = $3, \
             checksum_value = $4, updated_at = now() \
         WHERE id = $1",
    )
    .bind(session.blob_id)
    .bind(session.size_bytes)
    .bind(checksum_algorithm)
    .bind(checksum_value)
    .execute(&mut *conn)
    .await?;

    let file = if let Some(target_file_id) = target_file_id {
        version::commit_upload_version(
            conn,
            actor_id,
            target_file_id,
            session.tenant_id,
            session.space_id,
            session.blob_id,
            session.size_bytes,
            session.content_type.as_deref(),
            checksum_algorithm,
            checksum_value,
        )
        .await
        .map(|(file, _)| file)
        .map_err(UploadError::from)?
    } else {
        metadata::create_file_in_transaction(
            conn,
            actor_id,
            session.space_id,
            session.parent_id,
            &session.name,
            session.content_type.as_deref(),
            session.size_bytes,
            Some(session.blob_id),
        )
        .await
        .map_err(UploadError::Metadata)?
    };

    // Public file-request submissions reserve capacity through their linked
    // active upload session; commit the file metadata and request counters in
    // the same transaction so retries/crashes cannot drift either side.
    let file_request_id: Option<Uuid> =
        sqlx::query_scalar("SELECT request_id FROM file_request_upload WHERE upload_id = $1")
            .bind(upload_id)
            .fetch_optional(&mut *conn)
            .await?;
    if let Some(request_id) = file_request_id {
        let request_state = sqlx::query_as::<_, FileRequestFinalizeRow>(
            "SELECT revoked_at, expires_at, max_files, max_total_bytes, \
                    uploaded_files, uploaded_bytes \
             FROM file_request WHERE id = $1 AND tenant_id = $2 FOR UPDATE",
        )
        .bind(request_id)
        .bind(session.tenant_id)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(request_state) = request_state else {
            return Err(UploadError::Conflict(
                "file request is no longer available".to_owned(),
            ));
        };
        if request_state.revoked_at.is_some()
            || request_state
                .expires_at
                .is_some_and(|value| value <= Utc::now())
        {
            return Err(UploadError::Conflict(
                "file request is no longer available".to_owned(),
            ));
        }
        if request_state.uploaded_files >= request_state.max_files
            || request_state
                .uploaded_bytes
                .saturating_add(session.size_bytes)
                > request_state.max_total_bytes
        {
            return Err(UploadError::Conflict(
                "file request limits have been reached".to_owned(),
            ));
        }
        sqlx::query(
            "UPDATE file_request \
             SET uploaded_files = uploaded_files + 1, uploaded_bytes = uploaded_bytes + $2, \
                 last_used_at = now(), updated_at = now() \
             WHERE id = $1",
        )
        .bind(request_id)
        .bind(session.size_bytes)
        .execute(&mut *conn)
        .await?;
        audit::record(
            &mut *conn,
            &AuditEntry::new("file_request.uploaded")
                .tenant(session.tenant_id)
                .target("file", file.id)
                .metadata(json!({
                    "requestId": request_id,
                    "uploadId": upload_id,
                    "fileName": file.name,
                    "sizeBytes": file.size_bytes,
                })),
        )
        .await?;
    }

    let committed = sqlx::query_as::<_, UploadSession>(sqlx::AssertSqlSafe(format!(
        "UPDATE upload_session \
         SET status = 'committed', completed_at = now(), updated_at = now(), last_error = NULL, \
             control_token = NULL, control_lease_expires_at = NULL, \
             control_started_at = NULL \
         WHERE id = $1 \
         RETURNING {SESSION_COLUMNS}"
    )))
    .bind(upload_id)
    .fetch_one(&mut *conn)
    .await?;
    settle_quota(
        conn,
        committed.tenant_id,
        committed.space_id,
        committed.id,
        committed.size_bytes,
    )
    .await?;
    audit::record(
        conn,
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
        conn,
        committed.tenant_id,
        committed.blob_id,
        committed.content_type.as_deref(),
        &committed.name,
    )
    .await?;
    Ok((committed, file))
}

/// Verify uploaded data and atomically commit file metadata, blob status and
/// quota settlement. Calling complete again after commit is idempotent.
pub async fn complete_upload(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
) -> Result<CompletedUpload, UploadError> {
    complete_upload_with_settings(
        pool,
        storage,
        actor_id,
        upload_id,
        UploadSettings::default(),
    )
    .await
}

/// `complete_upload` with explicit control-lease/timeout settings.
pub async fn complete_upload_with_settings(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    upload_id: Uuid,
    settings: UploadSettings,
) -> Result<CompletedUpload, UploadError> {
    let settings = settings.sanitized();
    let (session, token, previous_status) =
        match claim_commit(pool, actor_id, upload_id, settings).await? {
            CommitClaim::AlreadyCommitted { session, file } => {
                return Ok(CompletedUpload { session, file });
            }
            CommitClaim::Claimed {
                session,
                token,
                previous_status,
            } => (session, token, previous_status),
        };
    let expected_size = u64::try_from(session.size_bytes)
        .map_err(|_| UploadError::Validation("invalid upload size".to_owned()))?;
    let state = Arc::new(StreamState::new());
    let heartbeat = spawn_heartbeat(
        pool.clone(),
        upload_id,
        token,
        "committing",
        settings.control_lease_seconds,
        state.clone(),
    );

    let data_result: Result<(ObjectMetadata, Option<CompleteResult>), UploadError> = async {
        let mut completed_result: Option<CompleteResult> = None;
        if session.strategy == "multipart" {
            let multipart_upload_id = session.multipart_upload_id.clone().ok_or_else(|| {
                UploadError::StateConflict("multipart upload is not initialized".to_owned())
            })?;
            match storage
                .list_parts(&session.object_key, &multipart_upload_id)
                .await
            {
                Ok(mut parts) => {
                    parts.sort_by_key(|part| part.part_number);
                    let expected_numbers: Vec<i32> = (1..=session.part_count).collect();
                    let actual_numbers: Vec<i32> =
                        parts.iter().map(|part| part.part_number).collect();
                    if actual_numbers != expected_numbers {
                        let missing: Vec<i32> = expected_numbers
                            .into_iter()
                            .filter(|number| !actual_numbers.contains(number))
                            .collect();
                        let reason = format!("upload is incomplete; missing parts: {missing:?}");
                        reset_attempt(pool, upload_id, token, &previous_status, &reason).await?;
                        return Err(UploadError::Conflict(reason));
                    }
                    for part in &parts {
                        let expected = expected_part_size(&session, part.part_number)?;
                        if let Some(size) = part.size
                            && size != expected
                        {
                            return Err(UploadError::Validation(format!(
                                "part {} size {} does not match expected {}",
                                part.part_number, size, expected
                            )));
                        }
                    }
                    match storage
                        .complete_multipart_upload(
                            &session.object_key,
                            &multipart_upload_id,
                            &parts,
                            None,
                            Some(expected_size),
                        )
                        .await
                    {
                        Ok(result) => completed_result = Some(result),
                        Err(StorageError::NoSuchUpload(_)) => {
                            // The multipart upload may already have been
                            // completed before a crash; HEAD below decides.
                            completed_result = None;
                        }
                        Err(error) => {
                            let reason = format!("complete multipart upload failed: {error}");
                            reset_attempt(pool, upload_id, token, &previous_status, &reason)
                                .await?;
                            return Err(UploadError::Storage(error));
                        }
                    }
                }
                Err(StorageError::NoSuchUpload(_)) => {
                    // Treat as possibly already completed and verify via HEAD.
                }
                Err(error) => {
                    let reason = format!("list parts failed: {error}");
                    reset_attempt(pool, upload_id, token, &previous_status, &reason).await?;
                    return Err(UploadError::Storage(error));
                }
            }
        }
        if state.cancelled.load(Ordering::SeqCst) {
            return Err(UploadError::StateConflict(
                "upload completion was cancelled after losing its lease".to_owned(),
            ));
        }
        let head = match storage.head_object(&session.object_key).await {
            Ok(head) => head,
            Err(StorageError::NotFound(_)) => {
                return Err(UploadError::Conflict(
                    "uploaded object is missing from storage".to_owned(),
                ));
            }
            Err(error) => {
                let reason = format!("verify uploaded object failed: {error}");
                reset_attempt(pool, upload_id, token, &previous_status, &reason).await?;
                return Err(UploadError::Storage(error));
            }
        };
        if head.content_length != expected_size {
            return Err(UploadError::Validation(format!(
                "stored size {} does not match declared size {}",
                head.content_length, expected_size
            )));
        }
        Ok((head, completed_result))
    }
    .await;
    heartbeat.abort();

    let (head, completed_result) = match data_result {
        Ok(result) => {
            if state.cancelled.load(Ordering::SeqCst) {
                return Err(UploadError::StateConflict(
                    "upload completion was cancelled after losing its lease".to_owned(),
                ));
            }
            result
        }
        Err(UploadError::Conflict(message)) if message.contains("missing from storage") => {
            fail_attempt_and_cleanup(
                pool, storage, actor_id, upload_id, token, &session, &message,
            )
            .await;
            return Err(UploadError::Conflict(message));
        }
        Err(UploadError::Validation(message)) => {
            fail_attempt_and_cleanup(
                pool, storage, actor_id, upload_id, token, &session, &message,
            )
            .await;
            return Err(UploadError::Validation(message));
        }
        Err(error) => {
            if state.cancelled.load(Ordering::SeqCst)
                && !matches!(error, UploadError::Conflict(_) | UploadError::Validation(_))
            {
                return Err(UploadError::StateConflict(
                    "upload completion was cancelled after losing its lease".to_owned(),
                ));
            }
            return Err(error);
        }
    };
    let checksum = checksum_for(&session.checksum_algorithm, &head).or_else(|| {
        completed_result
            .as_ref()
            .and_then(|result| checksum_for_complete(&session.checksum_algorithm, result))
    });
    let (checksum_algorithm, checksum_value) = match checksum {
        Some((algorithm, value)) => (algorithm, Some(value)),
        None => (session.checksum_algorithm.clone(), None),
    };

    let mut tx = pool.begin().await?;
    let finalize_result = finalize_commit_in_tx(
        &mut tx,
        actor_id,
        upload_id,
        token,
        &session,
        &checksum_algorithm,
        checksum_value.as_deref(),
    )
    .await;
    match finalize_result {
        Ok((committed, file)) => {
            tx.commit().await?;
            Ok(CompletedUpload {
                session: committed,
                file,
            })
        }
        Err(error) => {
            tx.rollback().await?;
            let reason = format!("metadata commit failed: {error}");
            fail_attempt_and_cleanup(pool, storage, actor_id, upload_id, token, &session, &reason)
                .await;
            Err(error)
        }
    }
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
        cancel_active_upload(upload_id);
        return Err(UploadError::StateConflict(
            "upload session expired".to_owned(),
        ));
    }
    if session.status == "committing" {
        return Err(UploadError::StateConflict(
            "upload completion is in progress and cannot be aborted".to_owned(),
        ));
    }
    if !session.is_active() {
        return Err(UploadError::StateConflict(format!(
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
    cancel_active_upload(upload_id);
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
    if session.strategy == "multipart" && session.multipart_upload_id.is_none() {
        abort_orphan_multipart_best_effort(storage, &session.object_key).await;
    }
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
            ..UploadSettings::default()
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
        assert_eq!(settings.control_lease_seconds, 60);
        assert_eq!(settings.stream_idle_timeout_seconds, 30);
        assert_eq!(settings.stream_timeout_seconds, 3600);
        assert_eq!(settings.max_concurrent_streams, 32);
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
            control_token: None,
            control_lease_expires_at: None,
            control_started_at: None,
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
