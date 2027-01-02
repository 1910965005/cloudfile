use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
        session::{authenticate, database, require_platform_admin, require_scope},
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

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditExportQuery {
    pub format: Option<String>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub action: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditExportResponse {
    pub exported_at: DateTime<Utc>,
    pub count: usize,
    pub events: Vec<ActivityEventDto>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminAuditListQuery {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub action: Option<String>,
    pub actor_user_id: Option<Uuid>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminAuditListResponse {
    pub items: Vec<ActivityEventDto>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

fn csv_escape(value: &str) -> String {
    // Neutralize spreadsheet formula injection (e.g. user display names).
    let mut value = value.to_owned();
    if value
        .chars()
        .next()
        .is_some_and(|ch| matches!(ch, '=' | '+' | '-' | '@' | '\t' | '\r'))
    {
        value.insert(0, '\'');
    }
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// List tenant audit events for platform administrators (read-only; does not
/// record `audit.exported`).
#[utoipa::path(
    get,
    path = "/api/v1/admin/audit",
    tag = "activity",
    operation_id = "listAdminAudit",
    params(
        ("from" = Option<DateTime<Utc>>, Query, description = "Inclusive start time"),
        ("to" = Option<DateTime<Utc>>, Query, description = "Inclusive end time"),
        ("action" = Option<String>, Query, description = "Exact audit action filter"),
        ("actorUserId" = Option<Uuid>, Query, description = "Exact actor user ID filter"),
        ("limit" = Option<i64>, Query, description = "Limit (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)")
    ),
    responses(
        (status = 200, description = "Paginated tenant audit events", body = AdminAuditListResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse)
    )
)]
pub async fn list_admin_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminAuditListQuery>,
) -> Result<Json<AdminAuditListResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    if let (Some(from), Some(to)) = (query.from, query.to)
        && from > to
    {
        return Err(ApiError::bad_request("from must not be after to"));
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let action = query
        .action
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) \
         FROM audit_log a \
         WHERE a.tenant_id = $1 \
           AND ($2::text IS NULL OR a.action = $2) \
           AND ($3::timestamptz IS NULL OR a.created_at >= $3) \
           AND ($4::timestamptz IS NULL OR a.created_at <= $4) \
           AND ($5::uuid IS NULL OR a.actor_user_id = $5) \
           AND a.action NOT IN ('webhook.created', 'webhook.deleted')",
    )
    .bind(context.user.tenant_id)
    .bind(&action)
    .bind(query.from)
    .bind(query.to)
    .bind(query.actor_user_id)
    .fetch_one(db)
    .await
    .map_err(db_error)?;
    let rows = sqlx::query_as::<_, ActivityRow>(
        "SELECT a.id, a.action, a.actor_user_id, u.display_name AS actor_name, \
                a.target_type, a.target_id, a.metadata, a.created_at \
         FROM audit_log a \
         LEFT JOIN app_user u ON u.id = a.actor_user_id AND u.tenant_id = a.tenant_id \
         WHERE a.tenant_id = $1 \
           AND ($2::text IS NULL OR a.action = $2) \
           AND ($3::timestamptz IS NULL OR a.created_at >= $3) \
           AND ($4::timestamptz IS NULL OR a.created_at <= $4) \
           AND ($5::uuid IS NULL OR a.actor_user_id = $5) \
           AND a.action NOT IN ('webhook.created', 'webhook.deleted') \
         ORDER BY a.created_at DESC, a.id DESC LIMIT $6 OFFSET $7",
    )
    .bind(context.user.tenant_id)
    .bind(&action)
    .bind(query.from)
    .bind(query.to)
    .bind(query.actor_user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
    .map_err(db_error)?;
    let items = rows
        .into_iter()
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
        .collect();
    Ok(Json(AdminAuditListResponse {
        items,
        total,
        limit,
        offset,
    }))
}

/// Export tenant audit events for platform administrators (JSON or CSV).
#[utoipa::path(
    get,
    path = "/api/v1/admin/audit/export",
    tag = "activity",
    operation_id = "exportAudit",
    params(
        ("format" = Option<String>, Query, description = "json (default) or csv"),
        ("from" = Option<DateTime<Utc>>, Query, description = "Inclusive start time"),
        ("to" = Option<DateTime<Utc>>, Query, description = "Inclusive end time"),
        ("action" = Option<String>, Query, description = "Exact audit action filter"),
        ("limit" = Option<i64>, Query, description = "Maximum rows (1-20000, default 1000)")
    ),
    responses(
        (status = 200, description = "Audit export (JSON wrapper or CSV text)", body = AuditExportResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse)
    )
)]
pub async fn export_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditExportQuery>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    let format = query
        .format
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("json")
        .to_ascii_lowercase();
    if !matches!(format.as_str(), "json" | "csv") {
        return Err(ApiError::bad_request("format must be json or csv"));
    }
    if let (Some(from), Some(to)) = (query.from, query.to)
        && from > to
    {
        return Err(ApiError::bad_request("from must not be after to"));
    }
    let limit = query.limit.unwrap_or(1000).clamp(1, 20_000);
    let action = query
        .action
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let rows = sqlx::query_as::<_, ActivityRow>(
        "SELECT a.id, a.action, a.actor_user_id, u.display_name AS actor_name, \
                a.target_type, a.target_id, a.metadata, a.created_at \
         FROM audit_log a \
         LEFT JOIN app_user u ON u.id = a.actor_user_id AND u.tenant_id = a.tenant_id \
         WHERE a.tenant_id = $1 \
           AND ($2::text IS NULL OR a.action = $2) \
           AND ($3::timestamptz IS NULL OR a.created_at >= $3) \
           AND ($4::timestamptz IS NULL OR a.created_at <= $4) \
           AND a.action NOT IN ('webhook.created', 'webhook.deleted') \
         ORDER BY a.created_at DESC, a.id DESC LIMIT $5",
    )
    .bind(context.user.tenant_id)
    .bind(&action)
    .bind(query.from)
    .bind(query.to)
    .bind(limit)
    .fetch_all(db)
    .await
    .map_err(db_error)?;
    let events: Vec<ActivityEventDto> = rows
        .into_iter()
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
        .collect();
    let mut conn = db.acquire().await.map_err(|error| {
        tracing::error!(error = %error, "audit export connection failed");
        ApiError::internal("internal server error")
    })?;
    crate::audit::record(
        &mut conn,
        &crate::audit::AuditEntry::new("audit.exported")
            .tenant(context.user.tenant_id)
            .actor(context.user.id)
            .metadata(json!({
                "format": format,
                "count": events.len(),
                "action": action,
                "from": query.from,
                "to": query.to,
            })),
    )
    .await
    .map_err(|error| {
        tracing::error!(error = %error, "audit export record failed");
        ApiError::internal("internal server error")
    })?;
    if format == "csv" {
        let mut body = String::from(
            "id,createdAt,action,actorUserId,actorName,targetType,targetId,metadata\n",
        );
        for event in events {
            let metadata = serde_json::to_string(&event.metadata).unwrap_or_default();
            let fields = [
                event.id.to_string(),
                event.created_at.to_rfc3339(),
                event.action,
                event
                    .actor_user_id
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
                event.actor_name.unwrap_or_default(),
                event.target_type.unwrap_or_default(),
                event
                    .target_id
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
                metadata,
            ];
            let line = fields
                .iter()
                .map(|field| csv_escape(field))
                .collect::<Vec<_>>()
                .join(",");
            body.push_str(&line);
            body.push('\n');
        }
        let filename = format!("cloudfile-audit-{}.csv", Utc::now().format("%Y%m%d-%H%M%S"));
        Ok((
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{filename}\""),
                ),
            ],
            body,
        )
            .into_response())
    } else {
        Ok(Json(AuditExportResponse {
            exported_at: Utc::now(),
            count: events.len(),
            events,
        })
        .into_response())
    }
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
