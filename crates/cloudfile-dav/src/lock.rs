use std::collections::BTreeSet;

use axum::http::HeaderMap;
use chrono::{DateTime, Duration, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use cloudfile::identity::hash_token;

use crate::error::DavError;

#[derive(Debug, Clone, FromRow)]
pub struct ActiveLock {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub node_path: String,
    pub node_type: String,
    pub node_id: Option<Uuid>,
    pub lock_token_hash: String,
    pub owner_user_id: Uuid,
    pub owner_xml: Option<String>,
    pub scope: String,
    pub depth: String,
    pub timeout_seconds: i32,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

pub fn normalize_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    }
}

fn is_descendant(path: &str, ancestor: &str) -> bool {
    if ancestor == "/" {
        return path != "/";
    }
    path.strip_prefix(ancestor)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn is_same_or_descendant(path: &str, ancestor: &str) -> bool {
    path == ancestor || is_descendant(path, ancestor)
}

/// Whether an active lock covers a request path (direct or inherited from an
/// infinity-depth collection lock).
pub fn lock_covers(lock: &ActiveLock, path: &str) -> bool {
    lock.node_path == path || (lock.depth == "infinity" && is_descendant(path, &lock.node_path))
}

/// Whether a lock overlaps a new lock operation (for conflict detection,
/// collection locks also cover descendants and a new depth-infinity lock
/// covers existing descendant locks).
pub fn locks_overlap(existing: &ActiveLock, path: &str, depth: &str) -> bool {
    if existing.node_path == path {
        return true;
    }
    if existing.depth == "infinity" && is_descendant(path, &existing.node_path) {
        return true;
    }
    depth == "infinity" && is_descendant(&existing.node_path, path)
}

pub fn extract_lock_tokens(headers: &HeaderMap) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    for name in ["if", "lock-token"] {
        for value in headers.get_all(name) {
            let Ok(text) = value.to_str() else {
                continue;
            };
            let mut rest = text;
            while let Some(start) = rest.find('<') {
                let after = &rest[start + 1..];
                let Some(end) = after.find('>') else {
                    break;
                };
                let candidate = after[..end].trim();
                if !candidate.is_empty() {
                    tokens.insert(hash_token(candidate));
                }
                rest = &after[end + 1..];
            }
        }
    }
    tokens
}

pub async fn cleanup_expired(pool: &PgPool, space_id: Uuid) -> Result<(), DavError> {
    sqlx::query("DELETE FROM dav_lock WHERE space_id = $1 AND expires_at <= now()")
        .bind(space_id)
        .execute(pool)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "dav lock cleanup failed");
            DavError::new(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal server error",
            )
        })?;
    Ok(())
}

pub async fn active_locks(pool: &PgPool, space_id: Uuid) -> Result<Vec<ActiveLock>, DavError> {
    cleanup_expired(pool, space_id).await?;
    sqlx::query_as::<_, ActiveLock>(
        "SELECT id, tenant_id, space_id, node_path, node_type, node_id, lock_token_hash, \
                owner_user_id, owner_xml, scope, depth, timeout_seconds, expires_at, created_at \
         FROM dav_lock WHERE space_id = $1 AND expires_at > now() \
         ORDER BY node_path, created_at",
    )
    .bind(space_id)
    .fetch_all(pool)
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "dav lock query failed");
        DavError::new(
            http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal server error",
        )
    })
}

/// Ensure no active lock blocks a write. A matching submitted lock token
/// satisfies a lock; otherwise returns 423 Locked.
pub async fn require_unlocked(
    pool: &PgPool,
    space_id: Uuid,
    path: &str,
    headers: &HeaderMap,
    include_descendants: bool,
) -> Result<(), DavError> {
    let path = normalize_path(path);
    let locks = active_locks(pool, space_id).await?;
    let candidates: Vec<&ActiveLock> = locks
        .iter()
        .filter(|lock| {
            lock_covers(lock, &path)
                || (include_descendants && is_same_or_descendant(&lock.node_path, &path))
        })
        .collect();
    if candidates.is_empty() {
        return Ok(());
    }
    let submitted = extract_lock_tokens(headers);
    if candidates
        .iter()
        .any(|lock| submitted.contains(&lock.lock_token_hash))
    {
        return Ok(());
    }
    Err(DavError::locked("resource is locked"))
}

pub struct NewLock<'a> {
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub path: &'a str,
    pub node_type: &'a str,
    pub node_id: Option<Uuid>,
    pub owner_user_id: Uuid,
    pub owner_xml: Option<&'a str>,
    pub scope: &'a str,
    pub depth: &'a str,
    pub timeout_seconds: i64,
}

/// Create a lock transactionally. Locks in a space serialize on the space row
/// so overlapping lock requests cannot race.
pub async fn create_lock(
    pool: &PgPool,
    input: NewLock<'_>,
) -> Result<(ActiveLock, String), DavError> {
    let path = normalize_path(input.path);
    let timeout_seconds = i32::try_from(input.timeout_seconds)
        .map_err(|_| DavError::bad_request("invalid lock timeout"))?;
    let expires_at = Utc::now() + Duration::seconds(i64::from(timeout_seconds));
    let token = format!("urn:uuid:{}", Uuid::now_v7());
    let token_hash = hash_token(&token);
    let id = Uuid::now_v7();

    let mut tx = pool.begin().await.map_err(dav_db_error)?;
    sqlx::query("SELECT id FROM space WHERE id = $1 FOR UPDATE")
        .bind(input.space_id)
        .execute(&mut *tx)
        .await
        .map_err(dav_db_error)?;
    sqlx::query("DELETE FROM dav_lock WHERE space_id = $1 AND expires_at <= now()")
        .bind(input.space_id)
        .execute(&mut *tx)
        .await
        .map_err(dav_db_error)?;
    let existing = sqlx::query_as::<_, ActiveLock>(
        "SELECT id, tenant_id, space_id, node_path, node_type, node_id, lock_token_hash, \
                owner_user_id, owner_xml, scope, depth, timeout_seconds, expires_at, created_at \
         FROM dav_lock WHERE space_id = $1 AND expires_at > now() FOR UPDATE",
    )
    .bind(input.space_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(dav_db_error)?;
    for lock in &existing {
        if !locks_overlap(lock, &path, input.depth) {
            continue;
        }
        let compatible = input.scope == "shared" && lock.scope == "shared";
        if !compatible {
            tx.rollback().await.map_err(dav_db_error)?;
            return Err(DavError::locked("resource is already locked"));
        }
    }
    let lock = sqlx::query_as::<_, ActiveLock>(
        "INSERT INTO dav_lock \
         (id, tenant_id, space_id, node_path, node_type, node_id, lock_token_hash, \
          owner_user_id, owner_xml, scope, depth, timeout_seconds, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
         RETURNING id, tenant_id, space_id, node_path, node_type, node_id, lock_token_hash, \
                   owner_user_id, owner_xml, scope, depth, timeout_seconds, expires_at, created_at",
    )
    .bind(id)
    .bind(input.tenant_id)
    .bind(input.space_id)
    .bind(&path)
    .bind(input.node_type)
    .bind(input.node_id)
    .bind(&token_hash)
    .bind(input.owner_user_id)
    .bind(input.owner_xml)
    .bind(input.scope)
    .bind(input.depth)
    .bind(timeout_seconds)
    .bind(expires_at)
    .fetch_one(&mut *tx)
    .await
    .map_err(dav_db_error)?;
    tx.commit().await.map_err(dav_db_error)?;
    Ok((lock, token))
}

/// Refresh an existing lock when its token is submitted with If/Lock-Token.
pub async fn refresh_lock(
    pool: &PgPool,
    space_id: Uuid,
    path: &str,
    headers: &HeaderMap,
    timeout_seconds: i64,
) -> Result<Option<ActiveLock>, DavError> {
    let path = normalize_path(path);
    let submitted = extract_lock_tokens(headers);
    if submitted.is_empty() {
        return Ok(None);
    }
    let timeout_seconds = i32::try_from(timeout_seconds)
        .map_err(|_| DavError::bad_request("invalid lock timeout"))?;
    let expires_at = Utc::now() + Duration::seconds(i64::from(timeout_seconds));
    for token_hash in submitted {
        let updated = sqlx::query_as::<_, ActiveLock>(
            "UPDATE dav_lock \
             SET timeout_seconds = $4, expires_at = $5 \
             WHERE space_id = $1 AND node_path = $2 AND lock_token_hash = $3 AND expires_at > now() \
             RETURNING id, tenant_id, space_id, node_path, node_type, node_id, lock_token_hash, \
                       owner_user_id, owner_xml, scope, depth, timeout_seconds, expires_at, created_at",
        )
        .bind(space_id)
        .bind(&path)
        .bind(&token_hash)
        .bind(timeout_seconds)
        .bind(expires_at)
        .fetch_optional(pool)
        .await
        .map_err(dav_db_error)?;
        if let Some(lock) = updated {
            return Ok(Some(lock));
        }
    }
    Ok(None)
}

pub async fn unlock(
    pool: &PgPool,
    space_id: Uuid,
    path: &str,
    headers: &HeaderMap,
) -> Result<(), DavError> {
    let path = normalize_path(path);
    let submitted = extract_lock_tokens(headers);
    if submitted.is_empty() {
        return Err(DavError::new(
            http::StatusCode::BAD_REQUEST,
            "Lock-Token header is required",
        ));
    }
    for token_hash in submitted {
        let deleted = sqlx::query(
            "DELETE FROM dav_lock WHERE space_id = $1 AND node_path = $2 AND lock_token_hash = $3 \
             RETURNING id",
        )
        .bind(space_id)
        .bind(&path)
        .bind(&token_hash)
        .fetch_optional(pool)
        .await
        .map_err(dav_db_error)?;
        if deleted.is_some() {
            return Ok(());
        }
    }
    Err(DavError::condition(
        http::StatusCode::CONFLICT,
        "lock-token-matches-request-uri",
        "lock token does not match an active lock",
    ))
}

/// Keep locks attached to resources after a successful MOVE.
pub async fn rewrite_paths_on_move(
    pool: &PgPool,
    space_id: Uuid,
    from: &str,
    to: &str,
) -> Result<(), DavError> {
    let from = normalize_path(from);
    let to = normalize_path(to);
    if from == to || from == "/" {
        return Ok(());
    }
    let locks = active_locks(pool, space_id).await?;
    for lock in locks {
        let new_path = if lock.node_path == from {
            Some(to.clone())
        } else if is_descendant(&lock.node_path, &from) {
            let suffix = lock.node_path.strip_prefix(&from).unwrap_or("");
            Some(format!("{to}{suffix}"))
        } else {
            None
        };
        if let Some(new_path) = new_path {
            sqlx::query("UPDATE dav_lock SET node_path = $2 WHERE id = $1")
                .bind(lock.id)
                .bind(new_path)
                .execute(pool)
                .await
                .map_err(dav_db_error)?;
        }
    }
    Ok(())
}

fn dav_db_error(error: sqlx::Error) -> DavError {
    tracing::error!(error = %error, "dav lock database error");
    DavError::new(
        http::StatusCode::INTERNAL_SERVER_ERROR,
        "internal server error",
    )
}

/// Raw token strings from If/Lock-Token headers (used for refresh responses).
pub fn raw_lock_tokens(headers: &HeaderMap) -> Vec<String> {
    let mut tokens = Vec::new();
    for name in ["if", "lock-token"] {
        for value in headers.get_all(name) {
            let Ok(text) = value.to_str() else {
                continue;
            };
            let mut rest = text;
            while let Some(start) = rest.find('<') {
                let after = &rest[start + 1..];
                let Some(end) = after.find('>') else {
                    break;
                };
                let candidate = after[..end].trim();
                if !candidate.is_empty() {
                    tokens.push(candidate.to_owned());
                }
                rest = &after[end + 1..];
            }
        }
    }
    tokens
}
