use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

fn db_error(error: sqlx::Error) -> ApiError {
    tracing::error!(error = %error, "search/activity database query failed");
    ApiError::internal("internal server error")
}

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::SCOPE_SPACES_READ,
    },
    state::AppState,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActivityQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub action: Option<String>,
    pub space_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEventDto {
    pub id: Uuid,
    pub action: String,
    pub actor_user_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub target_type: Option<String>,
    pub target_id: Option<Uuid>,
    pub metadata: Value,
    pub created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct ActivityRow {
    id: Uuid,
    action: String,
    actor_user_id: Option<Uuid>,
    actor_name: Option<String>,
    target_type: Option<String>,
    target_id: Option<Uuid>,
    metadata: Value,
    created_at: DateTime<Utc>,
}

/// Activity timeline derived from the append-only audit log, filtered by
/// tenant and the caller's accessible spaces (platform admins see all tenant
/// events).
#[utoipa::path(
    get,
    path = "/api/v1/activity",
    tag = "activity",
    operation_id = "listActivity",
    params(
        ("limit" = Option<i64>, Query, description = "Limit (1-200, default 100)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)"),
        ("action" = Option<String>, Query, description = "Exact audit action filter"),
        ("spaceId" = Option<Uuid>, Query, description = "Filter by metadata.spaceId")
    ),
    responses(
        (status = 200, description = "Recent activity events", body = Vec<ActivityEventDto>),
        (status = 400, description = "Invalid query", body = ErrorResponse)
    )
)]
pub async fn list_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ActivityQuery>,
) -> Result<Json<Vec<ActivityEventDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let limit = query.limit.unwrap_or(100).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let action = query
        .action
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let space_ids: Vec<String> = sqlx::query_scalar(
        "SELECT sm.space_id::text FROM space_member sm \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND sm.tenant_id = $2 AND u.status = 'active'",
    )
    .bind(context.user.id)
    .bind(context.user.tenant_id)
    .fetch_all(db)
    .await
    .map_err(db_error)?;
    let is_admin = context.is_platform_admin();
    let space_filter = query.space_id.map(|id| id.to_string());
    let rows = sqlx::query_as::<_, ActivityRow>(
        "SELECT a.id, a.action, a.actor_user_id, u.display_name AS actor_name, \
                a.target_type, a.target_id, a.metadata, a.created_at \
         FROM audit_log a \
         LEFT JOIN app_user u ON u.id = a.actor_user_id AND u.tenant_id = a.tenant_id \
         WHERE a.tenant_id = $1 \
           AND ($2::boolean OR a.actor_user_id = $3 OR a.metadata->>'spaceId' = ANY($4::text[])) \
           AND ($5::text IS NULL OR a.action = $5) \
           AND ($6::text IS NULL OR a.metadata->>'spaceId' = $6) \
           AND a.action NOT IN ('webhook.created', 'webhook.deleted') \
         ORDER BY a.created_at DESC, a.id DESC LIMIT $7 OFFSET $8",
    )
    .bind(context.user.tenant_id)
    .bind(is_admin)
    .bind(context.user.id)
    .bind(&space_ids)
    .bind(&action)
    .bind(&space_filter)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
    .map_err(db_error)?;
    Ok(Json(
        rows.into_iter()
            .map(|row| ActivityEventDto {
                id: row.id,
                action: row.action,
                actor_user_id: row.actor_user_id,
                actor_name: row.actor_name,
                target_type: row.target_type,
                target_id: row.target_id,
                metadata: row.metadata,
                created_at: row.created_at,
            })
            .collect(),
    ))
}
