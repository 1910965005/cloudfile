//! Space quota accounting helpers and reconciliation (architecture section 11.3).

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::audit::{self, AuditEntry};

#[derive(Debug)]
pub enum QuotaError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
}

impl From<sqlx::Error> for QuotaError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl std::fmt::Display for QuotaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("space not found"),
        }
    }
}

impl std::error::Error for QuotaError {}

#[derive(Debug, Clone, FromRow)]
pub struct SpaceQuota {
    pub space_id: Uuid,
    pub tenant_id: Uuid,
    pub quota_bytes: i64,
    pub used_bytes: i64,
    pub reserved_bytes: i64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PersonalStorage {
    pub space_id: Uuid,
    pub space_name: String,
    pub quota: SpaceQuota,
    pub file_count: i64,
    pub folder_count: i64,
}

/// Personal-space quota, usage and active item counts for the current user.
pub async fn personal_storage(
    pool: &PgPool,
    user_id: Uuid,
    default_quota_bytes: i64,
) -> Result<PersonalStorage, QuotaError> {
    let space: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, name FROM space WHERE owner_user_id = $1 AND kind = 'personal'")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    let Some((space_id, space_name)) = space else {
        return Err(QuotaError::NotFound);
    };
    let quota = ensure_space_quota(pool, space_id, default_quota_bytes).await?;
    let (file_count, folder_count): (i64, i64) = sqlx::query_as(
        "SELECT \
             (SELECT COUNT(*) FROM node \
              WHERE tenant_id = $1 AND space_id = $2 AND kind = 'file' \
                AND deleted_at IS NULL)::bigint, \
             (SELECT COUNT(*) FROM node \
              WHERE tenant_id = $1 AND space_id = $2 AND kind = 'folder' \
                AND deleted_at IS NULL AND staging_job_id IS NULL)::bigint",
    )
    .bind(quota.tenant_id)
    .bind(space_id)
    .fetch_one(pool)
    .await?;
    Ok(PersonalStorage {
        space_id,
        space_name,
        quota,
        file_count,
        folder_count,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaDrift {
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub previous_used_bytes: i64,
    pub actual_used_bytes: i64,
    pub previous_reserved_bytes: i64,
    pub actual_reserved_bytes: i64,
}

/// Release quota used by a soft-deleted file. If the space has no quota row
/// (for example metadata-only fixtures), there is nothing to adjust.
pub(crate) async fn release_file_quota(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    bytes: i64,
) -> Result<(), sqlx::Error> {
    if bytes <= 0 {
        return Ok(());
    }
    let result = sqlx::query(
        "UPDATE space_quota \
         SET used_bytes = GREATEST(0, used_bytes - $2), updated_at = now() \
         WHERE space_id = $1 AND tenant_id = $3",
    )
    .bind(space_id)
    .bind(bytes)
    .bind(tenant_id)
    .execute(&mut *conn)
    .await?;
    if result.rows_affected() == 0 {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO quota_ledger \
         (id, tenant_id, space_id, upload_session_id, kind, delta_bytes) \
         VALUES ($1, $2, $3, NULL, 'release', $4)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(space_id)
    .bind(-bytes)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Recompute `used_bytes` and `reserved_bytes` from authoritative file and
/// upload-session rows, repairing any drift and recording an audit entry.
pub async fn reconcile_quotas(pool: &PgPool) -> Result<Vec<QuotaDrift>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT tenant_id, space_id FROM space_quota ORDER BY space_id",
    )
    .fetch_all(pool)
    .await?;
    let mut drifts = Vec::new();
    for (tenant_id, space_id) in rows {
        let mut tx = pool.begin().await?;
        let current = sqlx::query_as::<_, (i64, i64)>(
            "SELECT used_bytes, reserved_bytes FROM space_quota \
             WHERE space_id = $1 AND tenant_id = $2 FOR UPDATE",
        )
        .bind(space_id)
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((previous_used_bytes, previous_reserved_bytes)) = current else {
            tx.rollback().await?;
            continue;
        };
        let actual_used_bytes = sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(SUM( \
                 COALESCE((SELECT SUM(v.size_bytes) FROM file_version v \
                           WHERE v.tenant_id = f.tenant_id AND v.node_id = f.id), \
                          COALESCE(f.size_bytes, 0)) \
             ), 0)::bigint \
             FROM node f \
             WHERE f.tenant_id = $1 AND f.space_id = $2 AND f.kind = 'file' \
               AND (f.deleted_at IS NULL OR f.trash_batch IS NOT NULL)",
        )
        .bind(tenant_id)
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
        let actual_reserved_bytes = sqlx::query_scalar::<_, i64>(
            "SELECT ( \
                 COALESCE((SELECT SUM(size_bytes) FROM upload_session \
                     WHERE tenant_id = $1 AND space_id = $2 \
                       AND status IN ('preparing', 'created', 'uploading', 'verifying', 'committing')), 0) \
                 + COALESCE((SELECT SUM(quota_reserved_bytes) FROM copy_job \
                     WHERE tenant_id = $1 AND target_space_id = $2), 0) \
             )::bigint",
        )
        .bind(tenant_id)
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
        if previous_used_bytes == actual_used_bytes
            && previous_reserved_bytes == actual_reserved_bytes
        {
            tx.commit().await?;
            continue;
        }
        sqlx::query(
            "UPDATE space_quota \
             SET used_bytes = $2, reserved_bytes = $3, updated_at = now() \
             WHERE space_id = $1 AND tenant_id = $4",
        )
        .bind(space_id)
        .bind(actual_used_bytes)
        .bind(actual_reserved_bytes)
        .bind(tenant_id)
        .execute(&mut *tx)
        .await?;
        audit::record(
            &mut tx,
            &AuditEntry::new("quota.reconciled")
                .tenant(tenant_id)
                .target("space", space_id)
                .metadata(json!({
                    "previousUsedBytes": previous_used_bytes,
                    "actualUsedBytes": actual_used_bytes,
                    "previousReservedBytes": previous_reserved_bytes,
                    "actualReservedBytes": actual_reserved_bytes,
                })),
        )
        .await?;
        tx.commit().await?;
        drifts.push(QuotaDrift {
            tenant_id,
            space_id,
            previous_used_bytes,
            actual_used_bytes,
            previous_reserved_bytes,
            actual_reserved_bytes,
        });
    }
    Ok(drifts)
}

/// Return the quota ledger row for a space, creating it from current usage
/// and the deployment default when the space has not uploaded anything yet.
pub async fn ensure_space_quota(
    pool: &PgPool,
    space_id: Uuid,
    default_quota_bytes: i64,
) -> Result<SpaceQuota, QuotaError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO space_quota \
         (space_id, tenant_id, quota_bytes, used_bytes, reserved_bytes) \
         SELECT s.id, s.tenant_id, $2, \
             (SELECT COALESCE(SUM(COALESCE(f.size_bytes, 0)), 0)::bigint FROM node f \
              WHERE f.tenant_id = s.tenant_id AND f.space_id = s.id AND f.kind = 'file' \
                AND f.deleted_at IS NULL), \
             (SELECT COALESCE(SUM(u.size_bytes), 0)::bigint FROM upload_session u \
              WHERE u.tenant_id = s.tenant_id AND u.space_id = s.id \
                AND u.status IN ('preparing', 'created', 'uploading', 'verifying', 'committing')) \
         FROM space s WHERE s.id = $1 \
         ON CONFLICT (space_id) DO NOTHING",
    )
    .bind(space_id)
    .bind(default_quota_bytes.max(1))
    .execute(&mut *tx)
    .await?;
    let quota = sqlx::query_as::<_, SpaceQuota>(
        "SELECT space_id, tenant_id, quota_bytes, used_bytes, reserved_bytes, updated_at \
         FROM space_quota WHERE space_id = $1",
    )
    .bind(space_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(QuotaError::NotFound)?;
    tx.commit().await?;
    Ok(quota)
}

/// Update a space quota as a platform administrator and record an audit row
/// describing the previous and new limit.
pub async fn update_space_quota(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    quota_bytes: i64,
    default_quota_bytes: i64,
) -> Result<SpaceQuota, QuotaError> {
    if quota_bytes < 0 {
        return Err(QuotaError::Validation(
            "quotaBytes must be non-negative".to_owned(),
        ));
    }
    ensure_space_quota(pool, space_id, default_quota_bytes).await?;
    let mut tx = pool.begin().await?;
    let previous: Option<i64> =
        sqlx::query_scalar("SELECT quota_bytes FROM space_quota WHERE space_id = $1 FOR UPDATE")
            .bind(space_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(previous_quota_bytes) = previous else {
        return Err(QuotaError::NotFound);
    };
    let updated = sqlx::query_as::<_, SpaceQuota>(
        "UPDATE space_quota \
         SET quota_bytes = $2, updated_at = now() \
         WHERE space_id = $1 \
         RETURNING space_id, tenant_id, quota_bytes, used_bytes, reserved_bytes, updated_at",
    )
    .bind(space_id)
    .bind(quota_bytes)
    .fetch_one(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("quota.updated")
            .tenant(updated.tenant_id)
            .actor(actor_id)
            .target("space", updated.space_id)
            .metadata(json!({
                "previousQuotaBytes": previous_quota_bytes,
                "quotaBytes": quota_bytes,
                "usedBytes": updated.used_bytes,
                "reservedBytes": updated.reserved_bytes,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(updated)
}

#[derive(Debug, Clone)]
pub struct AdminSpaceQuota {
    pub space_id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub kind: String,
    pub owner_user_id: Option<Uuid>,
    pub quota: SpaceQuota,
}

/// Admin-only listing of spaces with their quota ledger, lazily initializing
/// missing quota rows from current usage and the deployment default.
pub async fn list_admin_space_quotas(
    pool: &PgPool,
    default_quota_bytes: i64,
    search: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<AdminSpaceQuota>, QuotaError> {
    let search = search.map(str::trim).filter(|value| !value.is_empty());
    let rows = sqlx::query_as::<_, (Uuid, Uuid, String, String, Option<Uuid>)>(
        "SELECT id, tenant_id, name, kind, owner_user_id \
         FROM space \
         WHERE ($1::text IS NULL OR name ILIKE '%' || $1 || '%') \
         ORDER BY created_at DESC, id DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(search)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    let mut results = Vec::with_capacity(rows.len());
    for (space_id, tenant_id, name, kind, owner_user_id) in rows {
        let quota = ensure_space_quota(pool, space_id, default_quota_bytes).await?;
        results.push(AdminSpaceQuota {
            space_id,
            tenant_id,
            name,
            kind,
            owner_user_id,
            quota,
        });
    }
    Ok(results)
}
