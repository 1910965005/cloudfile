//! Space quota accounting helpers and reconciliation (architecture section 11.3).

use serde_json::json;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::audit::{self, AuditEntry};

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
            "SELECT COALESCE(SUM(size_bytes), 0)::bigint FROM file \
             WHERE tenant_id = $1 AND space_id = $2 AND deleted_at IS NULL",
        )
        .bind(tenant_id)
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
        let actual_reserved_bytes = sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(SUM(size_bytes), 0)::bigint FROM upload_session \
             WHERE tenant_id = $1 AND space_id = $2 \
               AND status IN ('created', 'uploading', 'verifying')",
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
