//! Prometheus scrape endpoint backed by in-process counters and a bounded
//! scrape-time PostgreSQL snapshot.

use axum::{
    extract::State,
    http::header,
    response::{IntoResponse, Response},
};
use sqlx::PgPool;

use crate::{metrics::DbMetrics, state::AppState};

pub async fn get_metrics(State(state): State<AppState>) -> Response {
    let mut snapshot = DbMetrics::default();
    if let Some(pool) = state.db() {
        match collect_db_metrics(pool).await {
            Ok(mut metrics) => {
                metrics.db_available = true;
                snapshot = metrics;
            }
            Err(error) => {
                tracing::warn!(error = %error, "metrics database snapshot failed");
            }
        }
    }
    let body = state.metrics().render(&snapshot);
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

async fn collect_db_metrics(pool: &PgPool) -> Result<DbMetrics, sqlx::Error> {
    let tasks: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT queue, status::text, count(*)::bigint FROM task \
         GROUP BY queue, status ORDER BY queue, status",
    )
    .fetch_all(pool)
    .await?;
    let upload_sessions: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*)::bigint FROM upload_session \
         GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;
    let preview_assets: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*)::bigint FROM preview_asset \
         GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;
    let preview_packs: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*)::bigint FROM preview_pack \
         GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;
    let sync_changes: i64 = sqlx::query_scalar("SELECT count(*)::bigint FROM sync_change")
        .fetch_one(pool)
        .await?;
    let copy_jobs: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*)::bigint FROM copy_job GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;
    let trash_batches: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*)::bigint FROM trash_batch GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;
    let trash_entries: i64 = sqlx::query_scalar(
        "SELECT ((SELECT count(*) FROM file WHERE deleted_at IS NOT NULL) \
                 + (SELECT count(*) FROM folder WHERE deleted_at IS NOT NULL))::bigint",
    )
    .fetch_one(pool)
    .await?;
    let trash_purged_bytes: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(released_bytes), 0)::bigint FROM trash_batch \
         WHERE kind IN ('purge', 'clear') AND status IN ('succeeded', 'partial')",
    )
    .fetch_one(pool)
    .await?;
    let (quota_bytes, quota_used_bytes, quota_reserved_bytes): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(quota_bytes), 0)::bigint, \
                COALESCE(SUM(used_bytes), 0)::bigint, \
                COALESCE(SUM(reserved_bytes), 0)::bigint \
         FROM space_quota",
    )
    .fetch_one(pool)
    .await?;
    Ok(DbMetrics {
        db_available: true,
        tasks,
        upload_sessions,
        preview_assets,
        preview_packs,
        sync_changes,
        quota_bytes,
        quota_used_bytes,
        quota_reserved_bytes,
        copy_jobs,
        trash_batches,
        trash_entries,
        trash_purged_bytes,
    })
}
