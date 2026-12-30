use axum::{Json, extract::State, http::HeaderMap};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_platform_admin},
    },
    state::AppState,
    task::{Task, TaskQueue},
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct TaskStatusCounts {
    pub available: i64,
    pub leased: i64,
    pub completed: i64,
    pub dead: i64,
    pub cancelled: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeadTaskDto {
    pub id: Uuid,
    pub kind: String,
    pub queue: String,
    pub reference_type: Option<String>,
    pub reference_id: Option<Uuid>,
    pub attempts: i32,
    pub max_attempts: i32,
    pub last_error: Option<String>,
    pub completed_at: Option<DateTime<Utc>>,
}

impl From<Task> for DeadTaskDto {
    fn from(task: Task) -> Self {
        Self {
            id: task.id,
            kind: task.kind,
            queue: task.queue,
            reference_type: task.reference_type,
            reference_id: task.reference_id,
            attempts: task.attempts,
            max_attempts: task.max_attempts,
            last_error: task.last_error,
            completed_at: task.completed_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpsSummaryResponse {
    pub tasks: TaskStatusCounts,
    pub dead_tasks: Vec<DeadTaskDto>,
    pub active_upload_sessions: i64,
    pub stale_upload_sessions: i64,
    pub generated_at: DateTime<Utc>,
}

/// Operational summary for monitoring: queue backlog, dead-letter tasks and
/// upload session lifecycle counters. Platform administrators only.
#[utoipa::path(
    get,
    path = "/api/v1/admin/ops/summary",
    tag = "admin",
    operation_id = "getOpsSummary",
    responses(
        (status = 200, description = "Operational summary", body = OpsSummaryResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse)
    )
)]
pub async fn get_ops_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<OpsSummaryResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;

    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT status::text, count(*)::bigint FROM task GROUP BY status")
            .fetch_all(db)
            .await
            .map_err(|error| {
                tracing::error!(error = %error, "ops summary task query failed");
                ApiError::internal("internal server error")
            })?;
    let mut tasks = TaskStatusCounts::default();
    for (status, count) in rows {
        match status.as_str() {
            "available" => tasks.available = count,
            "leased" => tasks.leased = count,
            "completed" => tasks.completed = count,
            "dead" => tasks.dead = count,
            "cancelled" => tasks.cancelled = count,
            _ => {}
        }
    }
    let dead_tasks = TaskQueue::new(db.clone())
        .dead_tasks(10)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "ops summary dead task query failed");
            ApiError::internal("internal server error")
        })?
        .into_iter()
        .map(DeadTaskDto::from)
        .collect();
    let (active_upload_sessions, stale_upload_sessions): (i64, i64) = sqlx::query_as(
        "SELECT \
             count(*) FILTER (WHERE status IN ('preparing', 'created', 'uploading', 'verifying', 'committing'))::bigint, \
             count(*) FILTER ( \
                 WHERE status IN ('preparing', 'created', 'uploading', 'verifying', 'committing') \
                   AND (expires_at <= now() OR idle_expires_at <= now()) \
             )::bigint \
         FROM upload_session",
    )
    .fetch_one(db)
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "ops summary upload query failed");
        ApiError::internal("internal server error")
    })?;
    Ok(Json(OpsSummaryResponse {
        tasks,
        dead_tasks,
        active_upload_sessions,
        stale_upload_sessions,
        generated_at: Utc::now(),
    }))
}
