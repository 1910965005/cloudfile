//! Persistent per-space change feed and incremental synchronization support
//! (architecture v0.7 / stage 10).
//!
//! The durable `sync_change` table is the source of truth for clients. The
//! PostgreSQL NOTIFY + SSE hub is only a wake-up hint; clients always pull by
//! cursor and can recover from missed notifications via reconnect/polling.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration as StdDuration, Instant};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::postgres::PgListener;
use sqlx::{FromRow, PgConnection, PgPool};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;
use uuid::Uuid;

use crate::{
    metadata::{File, Folder, MetadataError, Node},
    spaces::{self, SpaceError},
};

pub const SYNC_NOTIFY_CHANNEL: &str = "cloudfile_sync";
pub const SYNC_DEFAULT_PAGE_LIMIT: i64 = 500;
pub const SYNC_MAX_PAGE_LIMIT: i64 = 1000;
const DEFAULT_RETENTION_DAYS: i64 = 30;
const DEFAULT_COMPACT_ROWS: i64 = 100_000;
const DEFAULT_COMPACT_AFTER_HOURS: i64 = 24;

#[derive(Debug)]
pub enum SyncError {
    Database(sqlx::Error),
    Metadata(MetadataError),
    Space(SpaceError),
    Validation(String),
    InvalidCursor,
    InvalidPageToken,
    ResetRequired,
}

impl From<sqlx::Error> for SyncError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<MetadataError> for SyncError {
    fn from(error: MetadataError) -> Self {
        match error {
            MetadataError::Database(error) => Self::Database(error),
            MetadataError::Validation(message) => Self::Validation(message),
            MetadataError::NotFound => Self::Space(SpaceError::NotFound),
            MetadataError::Forbidden => Self::Space(SpaceError::Forbidden),
            MetadataError::Conflict(message) => Self::Validation(message),
        }
    }
}

impl From<SpaceError> for SyncError {
    fn from(error: SpaceError) -> Self {
        Self::Space(error)
    }
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "sync database error: {error}"),
            Self::Metadata(error) => write!(f, "sync metadata error: {error}"),
            Self::Space(error) => write!(f, "sync space error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::InvalidCursor => f.write_str("invalid sync cursor"),
            Self::InvalidPageToken => f.write_str("invalid snapshot page token"),
            Self::ResetRequired => f.write_str("sync reset required"),
        }
    }
}

impl std::error::Error for SyncError {}

/// Opaque per-space cursor: `v2:<generation>:<seq>`, base64url encoded.
/// Legacy `v1` cursors require a full snapshot resync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncCursor {
    pub generation: i64,
    pub seq: i64,
}

impl SyncCursor {
    pub fn encode(self) -> String {
        URL_SAFE_NO_PAD.encode(format!("v2:{}:{}", self.generation, self.seq))
    }

    pub fn decode(value: &str) -> Result<Self, SyncError> {
        let decoded = URL_SAFE_NO_PAD
            .decode(value.trim())
            .map_err(|_| SyncError::InvalidCursor)?;
        let text = String::from_utf8(decoded).map_err(|_| SyncError::InvalidCursor)?;
        let mut parts = text.split(':');
        let version = parts.next().ok_or(SyncError::InvalidCursor)?;
        let generation = parts
            .next()
            .ok_or(SyncError::InvalidCursor)?
            .parse::<i64>()
            .map_err(|_| SyncError::InvalidCursor)?;
        let seq = parts
            .next()
            .ok_or(SyncError::InvalidCursor)?
            .parse::<i64>()
            .map_err(|_| SyncError::InvalidCursor)?;
        if parts.next().is_some() || generation <= 0 || seq < 0 {
            return Err(SyncError::InvalidCursor);
        }
        match version {
            "v2" => Ok(Self { generation, seq }),
            "v1" => Err(SyncError::ResetRequired),
            _ => Err(SyncError::InvalidCursor),
        }
    }
}

/// Compact node snapshot carried by upsert change events and snapshot pages.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncNodePayload {
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
}

impl SyncNodePayload {
    pub fn from_node(node: &Node) -> Self {
        Self {
            name: node.name.clone(),
            parent_id: node.parent_id,
            size_bytes: node.size_bytes,
            content_type: node.content_type.clone(),
            blob_id: node.blob_id,
            updated_at: node.updated_at,
        }
    }

    pub fn from_folder(folder: &Folder) -> Self {
        Self {
            name: folder.name.clone(),
            parent_id: folder.parent_id,
            size_bytes: None,
            content_type: None,
            blob_id: None,
            updated_at: folder.updated_at,
        }
    }

    pub fn from_file(file: &File) -> Self {
        Self {
            name: file.name.clone(),
            parent_id: file.parent_id,
            size_bytes: Some(file.size_bytes),
            content_type: file.content_type.clone(),
            blob_id: file.blob_id,
            updated_at: file.updated_at,
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct SyncChange {
    pub space_id: Uuid,
    pub seq: i64,
    pub generation: i64,
    pub tenant_id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub operation: String,
    pub payload: Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct SyncSnapshotEntry {
    pub kind: String,
    pub node_id: Uuid,
    pub payload: SyncNodePayload,
}

#[derive(Debug, Clone)]
pub struct SyncSnapshotPage {
    pub space_id: Uuid,
    pub generation: i64,
    pub cursor: SyncCursor,
    pub entries: Vec<SyncSnapshotEntry>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SyncChangesPage {
    pub space_id: Uuid,
    pub generation: i64,
    pub changes: Vec<SyncChange>,
    pub next_cursor: SyncCursor,
    pub has_more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncMaintenanceSummary {
    pub compacted_spaces: usize,
    pub pruned_changes: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SyncMaintenanceSettings {
    pub retention_days: i64,
    pub compact_rows: i64,
    pub compact_after_hours: i64,
}

impl Default for SyncMaintenanceSettings {
    fn default() -> Self {
        Self {
            retention_days: DEFAULT_RETENTION_DAYS,
            compact_rows: DEFAULT_COMPACT_ROWS,
            compact_after_hours: DEFAULT_COMPACT_AFTER_HOURS,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotPageToken {
    generation: i64,
    seq: i64,
    after_kind: Option<String>,
    after_id: Option<Uuid>,
}

fn encode_page_token(token: &SnapshotPageToken) -> Result<String, SyncError> {
    let value = serde_json::to_vec(token)
        .map_err(|_| SyncError::Validation("failed to encode page token".to_owned()))?;
    Ok(URL_SAFE_NO_PAD.encode(value))
}

fn decode_page_token(value: &str) -> Result<SnapshotPageToken, SyncError> {
    let decoded = URL_SAFE_NO_PAD
        .decode(value.trim())
        .map_err(|_| SyncError::InvalidPageToken)?;
    let token: SnapshotPageToken =
        serde_json::from_slice(&decoded).map_err(|_| SyncError::InvalidPageToken)?;
    if token.generation <= 0 || token.seq < 0 {
        return Err(SyncError::InvalidPageToken);
    }
    Ok(token)
}

/// Append one node change inside the caller's business transaction. The
/// `space_sync_state` row lock serializes seq allocation per space so commit
/// order and seq order match (no cursor gaps). NOTIFY is transactional and is
/// delivered only after commit.
#[allow(clippy::too_many_arguments)]
pub async fn append_space_change(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    kind: &str,
    node_id: Uuid,
    operation: &str,
    payload: &SyncNodePayload,
) -> Result<SyncCursor, SyncError> {
    let payload_value = if operation == "delete" {
        Value::Object(Default::default())
    } else {
        serde_json::to_value(payload)
            .map_err(|error| SyncError::Validation(format!("invalid sync payload: {error}")))?
    };
    sqlx::query(
        "INSERT INTO space_sync_state (space_id) VALUES ($1) \
         ON CONFLICT (space_id) DO NOTHING",
    )
    .bind(space_id)
    .execute(&mut *conn)
    .await?;
    let (generation, seq): (i64, i64) = sqlx::query_as(
        "UPDATE space_sync_state \
         SET last_seq = last_seq + 1, updated_at = now() \
         WHERE space_id = $1 RETURNING generation, last_seq",
    )
    .bind(space_id)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO sync_change \
         (space_id, seq, generation, tenant_id, kind, node_id, operation, payload) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(space_id)
    .bind(seq)
    .bind(generation)
    .bind(tenant_id)
    .bind(kind)
    .bind(node_id)
    .bind(operation)
    .bind(payload_value)
    .execute(&mut *conn)
    .await?;
    let notice = serde_json::to_string(&json!({
        "spaceId": space_id,
        "seq": seq,
        "resetRequired": false,
    }))
    .map_err(|_| SyncError::Validation("failed to encode sync notification".to_owned()))?;
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(SYNC_NOTIFY_CHANNEL)
        .bind(notice)
        .execute(&mut *conn)
        .await?;
    Ok(SyncCursor { generation, seq })
}

pub async fn append_folder_upsert(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    folder: &Folder,
) -> Result<SyncCursor, SyncError> {
    append_space_change(
        conn,
        tenant_id,
        folder.space_id,
        "folder",
        folder.id,
        "upsert",
        &SyncNodePayload::from_folder(folder),
    )
    .await
}

pub async fn append_folder_delete(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    folder_id: Uuid,
) -> Result<SyncCursor, SyncError> {
    append_space_change(
        conn,
        tenant_id,
        space_id,
        "folder",
        folder_id,
        "delete",
        &SyncNodePayload {
            name: String::new(),
            parent_id: None,
            size_bytes: None,
            content_type: None,
            blob_id: None,
            updated_at: Utc::now(),
        },
    )
    .await
}

pub async fn append_file_upsert(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    file: &File,
) -> Result<SyncCursor, SyncError> {
    append_space_change(
        conn,
        tenant_id,
        file.space_id,
        "file",
        file.id,
        "upsert",
        &SyncNodePayload::from_file(file),
    )
    .await
}

pub async fn append_file_delete(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    file_id: Uuid,
) -> Result<SyncCursor, SyncError> {
    append_space_change(
        conn,
        tenant_id,
        space_id,
        "file",
        file_id,
        "delete",
        &SyncNodePayload {
            name: String::new(),
            parent_id: None,
            size_bytes: None,
            content_type: None,
            blob_id: None,
            updated_at: Utc::now(),
        },
    )
    .await
}

pub async fn append_node_upsert(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    node: &Node,
) -> Result<SyncCursor, SyncError> {
    append_space_change(
        conn,
        tenant_id,
        node.space_id,
        &node.kind,
        node.id,
        "upsert",
        &SyncNodePayload::from_node(node),
    )
    .await
}

pub async fn append_node_delete(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    kind: &str,
    node_id: Uuid,
) -> Result<SyncCursor, SyncError> {
    append_space_change(
        conn,
        tenant_id,
        space_id,
        kind,
        node_id,
        "delete",
        &SyncNodePayload {
            name: String::new(),
            parent_id: None,
            size_bytes: None,
            content_type: None,
            blob_id: None,
            updated_at: Utc::now(),
        },
    )
    .await
}

/// Broadcast a lightweight access-changed hint after membership/grant
/// changes. It carries no node metadata; clients refresh `/api/v1/spaces`.
pub async fn notify_access_changed(conn: &mut PgConnection) -> Result<(), SyncError> {
    let notice = serde_json::to_string(&json!({ "accessChanged": true }))
        .map_err(|_| SyncError::Validation("failed to encode access notification".to_owned()))?;
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(SYNC_NOTIFY_CHANNEL)
        .bind(notice)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn sync_state_for_space(
    conn: &mut PgConnection,
    space_id: Uuid,
) -> Result<(i64, i64, i64, i64), SyncError> {
    let row = sqlx::query_as::<_, (i64, i64, i64, i64)>(
        "SELECT generation, base_seq, last_seq, pruned_through_seq \
         FROM space_sync_state WHERE space_id = $1",
    )
    .bind(space_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.unwrap_or((1, 0, 0, 0)))
}

#[derive(FromRow)]
struct SnapshotRow {
    kind: String,
    node_id: Uuid,
    name: String,
    parent_id: Option<Uuid>,
    size_bytes: Option<i64>,
    content_type: Option<String>,
    blob_id: Option<Uuid>,
    updated_at: DateTime<Utc>,
}

/// Return one consistent snapshot page for a space. The cursor is fixed at the
/// space's current generation/last_seq; any concurrent mutations after that
/// point are covered by subsequent change pulls, so paginated pages converge.
pub async fn snapshot_space(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    limit: Option<i64>,
    page_token: Option<&str>,
) -> Result<SyncSnapshotPage, SyncError> {
    let (space, _) = spaces::get_space(pool, actor_id, space_id).await?;
    let limit = limit
        .unwrap_or(SYNC_DEFAULT_PAGE_LIMIT)
        .clamp(1, SYNC_MAX_PAGE_LIMIT);
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let (current_generation, _base_seq, current_last_seq, pruned_through_seq) =
        sync_state_for_space(&mut tx, space_id).await?;
    let token = match page_token.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => decode_page_token(value)?,
        None => SnapshotPageToken {
            generation: current_generation,
            seq: current_last_seq,
            after_kind: None,
            after_id: None,
        },
    };
    if token.generation != current_generation || token.seq < pruned_through_seq {
        return Err(SyncError::ResetRequired);
    }
    let after_kind = token.after_kind.as_deref();
    let after_id = token.after_id;
    let rows = sqlx::query_as::<_, SnapshotRow>(
        "SELECT kind, id AS node_id, name, parent_id, size_bytes, content_type, blob_id, updated_at \
         FROM node \
         WHERE tenant_id = $1 AND space_id = $2 AND deleted_at IS NULL \
           AND ($3::text IS NULL \
                OR kind > $3::text \
                OR (kind = $3::text AND $4::uuid IS NOT NULL AND id > $4::uuid)) \
         ORDER BY kind ASC, id ASC \
         LIMIT $5",
    )
    .bind(space.tenant_id)
    .bind(space_id)
    .bind(after_kind)
    .bind(after_id)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let has_more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
    let mut rows = rows;
    if has_more {
        rows.truncate(usize::try_from(limit).unwrap_or(rows.len()));
    }
    let next_page_token = if has_more {
        rows.last().map(|last| {
            encode_page_token(&SnapshotPageToken {
                generation: token.generation,
                seq: token.seq,
                after_kind: Some(last.kind.clone()),
                after_id: Some(last.node_id),
            })
        })
    } else {
        None
    }
    .transpose()?;
    let entries = rows
        .into_iter()
        .map(|row| SyncSnapshotEntry {
            kind: row.kind,
            node_id: row.node_id,
            payload: SyncNodePayload {
                name: row.name,
                parent_id: row.parent_id,
                size_bytes: row.size_bytes,
                content_type: row.content_type,
                blob_id: row.blob_id,
                updated_at: row.updated_at,
            },
        })
        .collect();
    Ok(SyncSnapshotPage {
        space_id,
        generation: token.generation,
        cursor: SyncCursor {
            generation: token.generation,
            seq: token.seq,
        },
        entries,
        next_page_token,
    })
}

pub async fn pull_changes(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    cursor_text: &str,
    limit: Option<i64>,
) -> Result<SyncChangesPage, SyncError> {
    let _ = spaces::get_space(pool, actor_id, space_id).await?;
    let cursor = SyncCursor::decode(cursor_text)?;
    let limit = limit
        .unwrap_or(SYNC_DEFAULT_PAGE_LIMIT)
        .clamp(1, SYNC_MAX_PAGE_LIMIT);
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let (generation, _base_seq, last_seq, pruned_through_seq) =
        sync_state_for_space(&mut tx, space_id).await?;
    if cursor.generation != generation || cursor.seq > last_seq || cursor.seq < pruned_through_seq {
        return Err(SyncError::ResetRequired);
    }
    let rows = sqlx::query_as::<_, SyncChange>(
        "SELECT space_id, seq, generation, tenant_id, kind, node_id, operation, \
                payload, created_at \
         FROM sync_change \
         WHERE space_id = $1 AND generation = $2 AND seq > $3 \
         ORDER BY seq ASC LIMIT $4",
    )
    .bind(space_id)
    .bind(generation)
    .bind(cursor.seq)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let has_more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
    let mut changes = rows;
    if has_more {
        changes.truncate(usize::try_from(limit).unwrap_or(changes.len()));
    }
    let next_seq = changes
        .last()
        .map(|change| change.seq)
        .unwrap_or(cursor.seq);
    Ok(SyncChangesPage {
        space_id,
        generation,
        changes,
        next_cursor: SyncCursor {
            generation,
            seq: next_seq,
        },
        has_more,
    })
}

/// Fold all current change rows of a space into a new generation checkpoint
/// and delete the old log rows. Old cursors receive `ResetRequired`.
pub async fn compact_space(pool: &PgPool, space_id: Uuid) -> Result<bool, SyncError> {
    let mut tx = pool.begin().await?;
    let state = sqlx::query_as::<_, (i64, i64)>(
        "SELECT generation, last_seq FROM space_sync_state \
         WHERE space_id = $1 FOR UPDATE",
    )
    .bind(space_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((generation, last_seq)) = state else {
        tx.commit().await?;
        return Ok(false);
    };
    let has_changes: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sync_change WHERE space_id = $1 AND generation = $2)",
    )
    .bind(space_id)
    .bind(generation)
    .fetch_one(&mut *tx)
    .await?;
    if !has_changes {
        tx.commit().await?;
        return Ok(false);
    }
    let (new_generation, base_seq): (i64, i64) = sqlx::query_as(
        "UPDATE space_sync_state \
         SET generation = generation + 1, base_seq = last_seq, \
             pruned_through_seq = GREATEST(pruned_through_seq, last_seq), \
             snapshot_ready_at = now(), updated_at = now() \
         WHERE space_id = $1 \
         RETURNING generation, base_seq",
    )
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM sync_change WHERE space_id = $1 AND generation = $2")
        .bind(space_id)
        .bind(generation)
        .execute(&mut *tx)
        .await?;
    let notice = serde_json::to_string(&json!({
        "spaceId": space_id,
        "seq": base_seq,
        "resetRequired": true,
    }))
    .map_err(|_| SyncError::Validation("failed to encode sync reset notification".to_owned()))?;
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(SYNC_NOTIFY_CHANNEL)
        .bind(notice)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(
        space_id = %space_id,
        generation = new_generation,
        base_seq,
        last_seq,
        "space sync log compacted into new generation"
    );
    Ok(true)
}

/// Delete change rows older than the retention window and advance
/// `pruned_through_seq` so clients with older cursors receive 410 reset.
pub async fn prune_expired_changes(pool: &PgPool, retention_days: i64) -> Result<usize, SyncError> {
    let cutoff = Utc::now() - chrono::Duration::days(retention_days.max(1));
    let space_ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT DISTINCT space_id FROM sync_change WHERE created_at < $1")
            .bind(cutoff)
            .fetch_all(pool)
            .await?;
    let mut total = 0usize;
    for space_id in space_ids {
        let mut tx = pool.begin().await?;
        let deleted: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM sync_change WHERE space_id = $1 AND created_at < $2 RETURNING seq",
        )
        .bind(space_id)
        .bind(cutoff)
        .fetch_all(&mut *tx)
        .await?;
        if let Some(max_seq) = deleted.iter().max() {
            sqlx::query(
                "UPDATE space_sync_state \
                 SET pruned_through_seq = GREATEST(pruned_through_seq, $2), updated_at = now() \
                 WHERE space_id = $1",
            )
            .bind(space_id)
            .bind(*max_seq)
            .execute(&mut *tx)
            .await?;
            total += deleted.len();
        }
        tx.commit().await?;
    }
    Ok(total)
}

/// Find spaces whose log exceeds row or age thresholds and compact them.
pub async fn run_maintenance(
    pool: &PgPool,
    settings: SyncMaintenanceSettings,
) -> Result<SyncMaintenanceSummary, SyncError> {
    let pruned_changes = prune_expired_changes(pool, settings.retention_days).await?;
    let spaces: Vec<Uuid> = sqlx::query_scalar(
        "SELECT s.space_id FROM space_sync_state s \
         WHERE EXISTS (SELECT 1 FROM sync_change c WHERE c.space_id = s.space_id) \
           AND ( \
             (SELECT count(*) FROM sync_change c WHERE c.space_id = s.space_id) >= $1 \
             OR EXISTS ( \
                 SELECT 1 FROM sync_change c \
                 WHERE c.space_id = s.space_id \
                   AND c.created_at < now() - ($2::bigint * interval '1 hour') \
             ) \
           )",
    )
    .bind(settings.compact_rows)
    .bind(settings.compact_after_hours)
    .fetch_all(pool)
    .await?;
    let mut compacted_spaces = 0usize;
    for space_id in spaces {
        if compact_space(pool, space_id).await? {
            compacted_spaces += 1;
        }
    }
    Ok(SyncMaintenanceSummary {
        compacted_spaces,
        pruned_changes,
    })
}

/// Lightweight wake-up notice delivered by PostgreSQL LISTEN/NOTIFY and
/// forwarded to SSE subscribers. It never carries node metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncNotice {
    pub space_id: Option<Uuid>,
    pub seq: Option<i64>,
    pub reset_required: bool,
    pub access_changed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncNoticePayload {
    space_id: Option<Uuid>,
    seq: Option<i64>,
    #[serde(default)]
    reset_required: bool,
    #[serde(default)]
    access_changed: bool,
}

/// In-process broadcast hub listening to PostgreSQL NOTIFY. Every API
/// instance listens independently; LISTEN/NOTIFY fans out across instances.
#[derive(Clone)]
pub struct SyncHub {
    inner: Arc<SyncHubInner>,
}

struct SyncHubInner {
    sender: broadcast::Sender<SyncNotice>,
    abort: AbortHandle,
    ready: Arc<AtomicBool>,
}

impl Drop for SyncHubInner {
    fn drop(&mut self) {
        // Stop the listener task when the last AppState/hub clone is dropped so
        // tests and graceful shutdown release the dedicated DB connection.
        self.abort.abort();
    }
}

impl std::fmt::Debug for SyncHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncHub")
            .field("subscribers", &self.inner.sender.receiver_count())
            .finish()
    }
}

impl SyncHub {
    pub fn start(pool: PgPool) -> Self {
        let (sender, _) = broadcast::channel(512);
        let listener_sender = sender.clone();
        let listener_ready = Arc::new(AtomicBool::new(false));
        let task_ready = Arc::clone(&listener_ready);
        let handle = tokio::spawn(async move {
            loop {
                let mut listener = match PgListener::connect_with(&pool).await {
                    Ok(listener) => listener,
                    Err(error) => {
                        tracing::warn!(error = %error, "sync listener connect failed; retrying");
                        tokio::time::sleep(StdDuration::from_secs(5)).await;
                        continue;
                    }
                };
                if let Err(error) = listener.listen(SYNC_NOTIFY_CHANNEL).await {
                    tracing::warn!(error = %error, "sync listener subscribe failed; retrying");
                    tokio::time::sleep(StdDuration::from_secs(5)).await;
                    continue;
                }
                task_ready.store(true, Ordering::SeqCst);
                loop {
                    match listener.recv().await {
                        Ok(notification) => {
                            let payload = notification.payload();
                            match serde_json::from_str::<SyncNoticePayload>(payload) {
                                Ok(parsed) => {
                                    let _ = listener_sender.send(SyncNotice {
                                        space_id: parsed.space_id,
                                        seq: parsed.seq,
                                        reset_required: parsed.reset_required,
                                        access_changed: parsed.access_changed,
                                    });
                                }
                                Err(error) => {
                                    tracing::warn!(
                                        error = %error,
                                        payload,
                                        "ignored malformed sync notification"
                                    );
                                }
                            }
                        }
                        Err(error) => {
                            tracing::warn!(error = %error, "sync listener disconnected; reconnecting");
                            break;
                        }
                    }
                }
            }
        });
        Self {
            inner: Arc::new(SyncHubInner {
                sender,
                abort: handle.abort_handle(),
                ready: listener_ready,
            }),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SyncNotice> {
        self.inner.sender.subscribe()
    }

    pub fn publish(&self, notice: SyncNotice) {
        let _ = self.inner.sender.send(notice);
    }

    /// Wait until the PostgreSQL LISTEN connection is ready (useful for
    /// startup coordination and integration tests).
    pub async fn wait_until_ready(&self, timeout: StdDuration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.inner.ready.load(Ordering::SeqCst) {
                return true;
            }
            tokio::time::sleep(StdDuration::from_millis(10)).await;
        }
        self.inner.ready.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trip_and_validation() {
        let cursor = SyncCursor {
            generation: 3,
            seq: 421,
        };
        let encoded = cursor.encode();
        assert_eq!(SyncCursor::decode(&encoded).expect("decodes"), cursor);
        assert!(matches!(
            SyncCursor::decode("not-base64"),
            Err(SyncError::InvalidCursor)
        ));
        let bad = URL_SAFE_NO_PAD.encode("v3:1:2");
        assert!(matches!(
            SyncCursor::decode(&bad),
            Err(SyncError::InvalidCursor)
        ));
        let legacy = URL_SAFE_NO_PAD.encode("v1:1:2");
        assert!(matches!(
            SyncCursor::decode(&legacy),
            Err(SyncError::ResetRequired)
        ));
    }
}
