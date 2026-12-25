use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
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
pub struct SearchQuery {
    pub q: Option<String>,
    pub space_id: Option<Uuid>,
    /// `file` or `folder`.
    pub kind: Option<String>,
    pub owner_id: Option<Uuid>,
    pub updated_after: Option<DateTime<Utc>>,
    pub updated_before: Option<DateTime<Utc>>,
    pub min_size: Option<i64>,
    pub max_size: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchHitDto {
    pub node_type: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<SearchHitDto>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

#[derive(FromRow)]
struct SearchRow {
    node_type: String,
    node_id: Uuid,
    name: String,
    space_id: Uuid,
    space_name: String,
    parent_id: Option<Uuid>,
    size_bytes: Option<i64>,
    content_type: Option<String>,
    created_by: Option<Uuid>,
    created_by_name: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    total_count: i64,
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Search active file/folder metadata in spaces the caller belongs to.
#[utoipa::path(
    get,
    path = "/api/v1/search",
    tag = "search",
    operation_id = "searchFiles",
    params(
        ("q" = Option<String>, Query, description = "Name keyword (required, 1-200 chars)"),
        ("spaceId" = Option<Uuid>, Query, description = "Restrict to one space"),
        ("kind" = Option<String>, Query, description = "file or folder"),
        ("ownerId" = Option<Uuid>, Query, description = "Creator user ID"),
        ("updatedAfter" = Option<DateTime<Utc>>, Query, description = "ISO8601 lower bound"),
        ("updatedBefore" = Option<DateTime<Utc>>, Query, description = "ISO8601 upper bound"),
        ("minSize" = Option<i64>, Query, description = "Minimum file size"),
        ("maxSize" = Option<i64>, Query, description = "Maximum file size"),
        ("limit" = Option<i64>, Query, description = "Page size (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)")
    ),
    responses(
        (status = 200, description = "Matching metadata entries", body = SearchResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 404, description = "Requested space not accessible", body = ErrorResponse)
    )
)]
pub async fn search_metadata(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let raw_q = query.q.unwrap_or_default();
    let keyword = raw_q.trim();
    if keyword.is_empty() || keyword.chars().count() > 200 {
        return Err(ApiError::bad_request(
            "q is required and must be 1-200 characters".to_owned(),
        ));
    }
    let kind = match query.kind.as_deref().map(str::trim) {
        None | Some("") => None,
        Some("file") => Some("file"),
        Some("folder") => Some("folder"),
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "kind must be file or folder, got {other}"
            )));
        }
    };
    if let (Some(min), Some(max)) = (query.min_size, query.max_size)
        && min > max
    {
        return Err(ApiError::bad_request(
            "minSize must not exceed maxSize".to_owned(),
        ));
    }
    if let (Some(after), Some(before)) = (query.updated_after, query.updated_before)
        && after > before
    {
        return Err(ApiError::bad_request(
            "updatedAfter must not be after updatedBefore".to_owned(),
        ));
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);

    let space_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT sm.space_id FROM space_member sm \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND sm.tenant_id = $2 AND u.status = 'active'",
    )
    .bind(context.user.id)
    .bind(context.user.tenant_id)
    .fetch_all(db)
    .await
    .map_err(db_error)?;
    if let Some(space_id) = query.space_id
        && !space_ids.contains(&space_id)
    {
        return Err(ApiError::not_found("space not found"));
    }
    if space_ids.is_empty() {
        return Ok(Json(SearchResponse {
            items: Vec::new(),
            total: 0,
            limit,
            offset,
        }));
    }
    let pattern = format!("%{}%", escape_like(&keyword.to_lowercase()));
    let rows = sqlx::query_as::<_, SearchRow>(
        "WITH hits AS ( \
             SELECT 'file'::text AS node_type, f.id AS node_id, f.name, f.space_id, \
                    s.name AS space_name, f.parent_id, f.size_bytes, f.content_type, \
                    f.created_by, u.display_name AS created_by_name, f.created_at, f.updated_at \
             FROM file f \
             JOIN space s ON s.id = f.space_id AND s.tenant_id = f.tenant_id \
             LEFT JOIN app_user u ON u.id = f.created_by AND u.tenant_id = f.tenant_id \
             WHERE f.tenant_id = $1 AND f.deleted_at IS NULL \
               AND f.space_id = ANY($2::uuid[]) \
               AND lower(f.name) LIKE $3 ESCAPE '\\' \
               AND ($4::text IS NULL OR $4 = 'file') \
               AND ($5::uuid IS NULL OR f.space_id = $5) \
               AND ($6::uuid IS NULL OR f.created_by = $6) \
               AND ($7::timestamptz IS NULL OR f.updated_at >= $7) \
               AND ($8::timestamptz IS NULL OR f.updated_at <= $8) \
               AND ($9::bigint IS NULL OR f.size_bytes >= $9) \
               AND ($10::bigint IS NULL OR f.size_bytes <= $10) \
             UNION ALL \
             SELECT 'folder'::text, fo.id, fo.name, fo.space_id, s.name, fo.parent_id, \
                    NULL::bigint, NULL::text, fo.created_by, u.display_name, \
                    fo.created_at, fo.updated_at \
             FROM folder fo \
             JOIN space s ON s.id = fo.space_id AND s.tenant_id = fo.tenant_id \
             LEFT JOIN app_user u ON u.id = fo.created_by AND u.tenant_id = fo.tenant_id \
             WHERE fo.tenant_id = $1 AND fo.deleted_at IS NULL \
               AND fo.staging_job_id IS NULL \
               AND fo.space_id = ANY($2::uuid[]) \
               AND lower(fo.name) LIKE $3 ESCAPE '\\' \
               AND ($4::text IS NULL OR $4 = 'folder') \
               AND ($5::uuid IS NULL OR fo.space_id = $5) \
               AND ($6::uuid IS NULL OR fo.created_by = $6) \
               AND ($7::timestamptz IS NULL OR fo.updated_at >= $7) \
               AND ($8::timestamptz IS NULL OR fo.updated_at <= $8) \
               AND $9::bigint IS NULL AND $10::bigint IS NULL \
         ) \
         SELECT node_type, node_id, name, space_id, space_name, parent_id, size_bytes, \
                content_type, created_by, created_by_name, created_at, updated_at, \
                count(*) OVER() AS total_count \
         FROM hits ORDER BY updated_at DESC, node_id DESC LIMIT $11 OFFSET $12",
    )
    .bind(context.user.tenant_id)
    .bind(&space_ids)
    .bind(&pattern)
    .bind(kind)
    .bind(query.space_id)
    .bind(query.owner_id)
    .bind(query.updated_after)
    .bind(query.updated_before)
    .bind(query.min_size)
    .bind(query.max_size)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
    .map_err(db_error)?;
    let total = rows.first().map(|row| row.total_count).unwrap_or(0);
    let items = rows
        .into_iter()
        .map(|row| SearchHitDto {
            node_type: row.node_type,
            node_id: row.node_id,
            name: row.name,
            space_id: row.space_id,
            space_name: row.space_name,
            parent_id: row.parent_id,
            size_bytes: row.size_bytes,
            content_type: row.content_type,
            created_by: row.created_by,
            created_by_name: row.created_by_name,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
        .collect();
    Ok(Json(SearchResponse {
        items,
        total,
        limit,
        offset,
    }))
}
