use std::collections::HashMap;

use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::SCOPE_SPACES_READ,
        tags::TagDto,
    },
    state::AppState,
    tags::{self, NodeTags},
};

fn db_error(error: sqlx::Error) -> ApiError {
    tracing::error!(error = %error, "search/activity database query failed");
    ApiError::internal("internal server error")
}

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
    /// `all` (default), `id`, `name`, `tag`, `comment` or `favorite`.
    pub scope: Option<String>,
    /// Comma-separated tag UUID filter (all listed tags must match).
    pub tag_ids: Option<String>,
    pub favorite: Option<bool>,
    pub has_comments: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchHitDto {
    pub kind: String,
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
    pub tags: Vec<TagDto>,
    pub favorite: bool,
    pub comment_count: i64,
    pub matched_fields: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_snippet: Option<String>,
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
    kind: String,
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
    id_match: bool,
    name_match: bool,
    space_tag_match: bool,
    personal_tag_match: bool,
    comment_match: bool,
    matched_comment_body: Option<String>,
    comment_count: i64,
    favorited: bool,
    total_count: i64,
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn parse_tag_ids(raw: Option<&str>) -> Result<Vec<Uuid>, ApiError> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(Vec::new());
    };
    let mut ids = Vec::new();
    for piece in raw.split(',') {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        let id = Uuid::parse_str(piece).map_err(|_| {
            ApiError::bad_request(format!("tagIds contains an invalid UUID: {piece}"))
        })?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > 20 {
        return Err(ApiError::bad_request(
            "tagIds supports at most 20 tag IDs".to_owned(),
        ));
    }
    Ok(ids)
}

fn comment_snippet(body: &str, keyword: &str) -> String {
    const MAX_CHARS: usize = 160;
    let chars: Vec<char> = body.chars().collect();
    if chars.len() <= MAX_CHARS {
        return body.to_owned();
    }
    let lower: Vec<char> = chars.iter().map(|ch| ch.to_ascii_lowercase()).collect();
    let needle: Vec<char> = keyword.chars().map(|ch| ch.to_ascii_lowercase()).collect();
    let position = if needle.is_empty() || needle.len() > lower.len() {
        0
    } else {
        lower
            .windows(needle.len())
            .position(|window| window == needle.as_slice())
            .unwrap_or(0)
    };
    let start = position.saturating_sub(MAX_CHARS / 3);
    let end = (start + MAX_CHARS).min(chars.len());
    let excerpt: String = chars[start..end].iter().collect();
    if start > 0 {
        format!("…{excerpt}")
    } else if end < chars.len() {
        format!("{excerpt}…")
    } else {
        excerpt
    }
}

/// Search active file/folder metadata, tags and comments using unified node
/// authorization (space membership plus inherited/non-expired node grants).
#[utoipa::path(
    get,
    path = "/api/v1/search",
    tag = "search",
    operation_id = "searchFiles",
    params(
        ("q" = Option<String>, Query, description = "Keyword or node UUID matched against visible IDs, names, tags and comments (required, 1-200 chars)"),
        ("spaceId" = Option<Uuid>, Query, description = "Restrict to one space"),
        ("kind" = Option<String>, Query, description = "file or folder"),
        ("ownerId" = Option<Uuid>, Query, description = "Creator user ID"),
        ("updatedAfter" = Option<DateTime<Utc>>, Query, description = "ISO8601 lower bound"),
        ("updatedBefore" = Option<DateTime<Utc>>, Query, description = "ISO8601 upper bound"),
        ("minSize" = Option<i64>, Query, description = "Minimum file size"),
        ("maxSize" = Option<i64>, Query, description = "Maximum file size"),
        ("scope" = Option<String>, Query, description = "all, id, name, tag, comment or favorite"),
        ("tagIds" = Option<String>, Query, description = "Comma-separated tag IDs; all must match"),
        ("favorite" = Option<bool>, Query, description = "Filter by caller favorite state"),
        ("hasComments" = Option<bool>, Query, description = "Filter nodes with or without comments"),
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
    let scope = match query.scope.as_deref().map(str::trim) {
        None | Some("") | Some("all") => "all",
        Some("id") => "id",
        Some("name") => "name",
        Some("tag") => "tag",
        Some("comment") => "comment",
        Some("favorite") => "favorite",
        Some(other) => {
            return Err(ApiError::bad_request(format!(
                "scope must be all, id, name, tag, comment or favorite, got {other}"
            )));
        }
    };
    let keyword_uuid = Uuid::parse_str(keyword).ok();
    let (match_id, match_name, match_space_tag, match_personal_tag, match_comment) = match scope {
        "id" => (true, false, false, false, false),
        "name" => (false, true, false, false, false),
        "tag" => (false, false, true, true, false),
        "comment" => (false, false, false, false, true),
        _ => (true, true, true, true, true),
    };
    let favorite_filter = match (scope, query.favorite) {
        ("favorite", Some(false)) => {
            return Err(ApiError::bad_request(
                "favorite=false conflicts with scope=favorite".to_owned(),
            ));
        }
        ("favorite", _) => Some(true),
        (_, value) => value,
    };
    let tag_ids = parse_tag_ids(query.tag_ids.as_deref())?;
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

    if let Some(space_id) = query.space_id {
        let sql = format!(
            "{} SELECT EXISTS(SELECT 1 FROM accessible n WHERE n.space_id = $3) \
             OR EXISTS(SELECT 1 FROM space_member sm \
                       WHERE sm.space_id = $3 AND sm.user_id = $1 AND sm.tenant_id = $2)",
            crate::authz::ACCESSIBLE_NODES_CTE
        );
        let exists: bool = sqlx::query_scalar::<_, bool>(AssertSqlSafe(sql))
            .bind(context.user.id)
            .bind(context.user.tenant_id)
            .bind(space_id)
            .fetch_one(db)
            .await
            .map_err(db_error)?;
        if !exists {
            return Err(ApiError::not_found("space not found"));
        }
    }
    let pattern = format!("%{}%", escape_like(&keyword.to_lowercase()));
    let sql = format!(
        "{}, candidates AS ( \
             SELECT n.id, n.kind, n.name, n.space_id, s.name AS space_name, \
                    n.parent_id, n.size_bytes, n.content_type, n.created_by, \
                    u.display_name AS created_by_name, n.created_at, n.updated_at, \
                    ($18::boolean AND $19::uuid IS NOT NULL AND n.id = $19) AS id_match, \
                    ($14::boolean AND lower(n.name) LIKE $3 ESCAPE '\\') AS name_match, \
                    ($15::boolean AND EXISTS ( \
                        SELECT 1 FROM node_tag nt \
                        JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
                        WHERE nt.tenant_id = $2 AND nt.node_id = n.id \
                          AND t.space_id IS NOT NULL \
                          AND lower(t.name) LIKE $3 ESCAPE '\\' \
                    )) AS space_tag_match, \
                    ($16::boolean AND EXISTS ( \
                        SELECT 1 FROM node_tag nt \
                        JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
                        WHERE nt.tenant_id = $2 AND nt.node_id = n.id \
                          AND t.space_id IS NULL AND t.owner_user_id = $1 \
                          AND lower(t.name) LIKE $3 ESCAPE '\\' \
                    )) AS personal_tag_match, \
                    ($17::boolean AND EXISTS ( \
                        SELECT 1 FROM node_comment c \
                        WHERE c.tenant_id = $2 AND c.node_id = n.id \
                          AND lower(c.body) LIKE $3 ESCAPE '\\' \
                    )) AS comment_match, \
                    CASE WHEN $17::boolean THEN ( \
                        SELECT c.body FROM node_comment c \
                        WHERE c.tenant_id = $2 AND c.node_id = n.id \
                          AND lower(c.body) LIKE $3 ESCAPE '\\' \
                        ORDER BY c.created_at ASC, c.id ASC LIMIT 1 \
                    ) END AS matched_comment_body, \
                    (SELECT count(*)::bigint FROM node_comment c \
                     WHERE c.tenant_id = $2 AND c.node_id = n.id) AS comment_count, \
                    EXISTS ( \
                        SELECT 1 FROM favorite fav \
                        WHERE fav.tenant_id = $2 AND fav.user_id = $1 \
                          AND fav.node_id = n.id \
                    ) AS favorited \
             FROM accessible n \
             JOIN space s ON s.id = n.space_id AND s.tenant_id = n.tenant_id \
             LEFT JOIN app_user u ON u.id = n.created_by AND u.tenant_id = n.tenant_id \
             WHERE n.kind IN ('file', 'folder') \
               AND n.staging_job_id IS NULL \
               AND ($4::text IS NULL OR $4 = n.kind) \
               AND ($5::uuid IS NULL OR n.space_id = $5) \
               AND ($6::uuid IS NULL OR n.created_by = $6) \
               AND ($7::timestamptz IS NULL OR n.updated_at >= $7) \
               AND ($8::timestamptz IS NULL OR n.updated_at <= $8) \
               AND ($9::bigint IS NULL OR (n.kind = 'file' AND n.size_bytes >= $9)) \
               AND ($10::bigint IS NULL OR (n.kind = 'file' AND n.size_bytes <= $10)) \
               AND (cardinality($11::uuid[]) = 0 OR NOT EXISTS ( \
                   SELECT 1 FROM unnest($11::uuid[]) AS wanted(tag_id) \
                   WHERE NOT EXISTS ( \
                       SELECT 1 FROM node_tag nt \
                       JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
                       WHERE nt.tenant_id = $2 AND nt.node_id = n.id \
                         AND nt.tag_id = wanted.tag_id \
                         AND (t.space_id IS NOT NULL OR t.owner_user_id = $1) \
                   ) \
               )) \
               AND ($12::boolean IS NULL OR EXISTS ( \
                   SELECT 1 FROM favorite fav \
                   WHERE fav.tenant_id = $2 AND fav.user_id = $1 AND fav.node_id = n.id \
               ) = $12::boolean) \
               AND ($13::boolean IS NULL OR EXISTS ( \
                   SELECT 1 FROM node_comment c \
                   WHERE c.tenant_id = $2 AND c.node_id = n.id \
               ) = $13::boolean) \
         ), filtered AS ( \
             SELECT * FROM candidates \
             WHERE id_match OR name_match OR space_tag_match OR personal_tag_match OR comment_match \
         ) \
         SELECT id AS node_id, kind, name, space_id, space_name, parent_id, size_bytes, \
                content_type, created_by, created_by_name, created_at, updated_at, \
                id_match, name_match, space_tag_match, personal_tag_match, comment_match, \
                matched_comment_body, comment_count, favorited, \
                count(*) OVER() AS total_count \
         FROM filtered \
         ORDER BY CASE \
             WHEN id_match THEN 0 \
             WHEN name_match THEN 1 \
             WHEN (space_tag_match OR personal_tag_match) THEN 2 \
             ELSE 3 \
         END, updated_at DESC, node_id DESC \
         LIMIT $20 OFFSET $21",
        crate::authz::ACCESSIBLE_NODES_CTE
    );
    let mut conn = db.acquire().await.map_err(db_error)?;
    let rows = sqlx::query_as::<_, SearchRow>(AssertSqlSafe(sql))
        .bind(context.user.id)
        .bind(context.user.tenant_id)
        .bind(&pattern)
        .bind(kind)
        .bind(query.space_id)
        .bind(query.owner_id)
        .bind(query.updated_after)
        .bind(query.updated_before)
        .bind(query.min_size)
        .bind(query.max_size)
        .bind(&tag_ids)
        .bind(favorite_filter)
        .bind(query.has_comments)
        .bind(match_name)
        .bind(match_space_tag)
        .bind(match_personal_tag)
        .bind(match_comment)
        .bind(match_id)
        .bind(keyword_uuid)
        .bind(limit)
        .bind(offset)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_error)?;
    let total = rows.first().map(|row| row.total_count).unwrap_or(0);
    let node_ids: Vec<Uuid> = rows.iter().map(|row| row.node_id).collect();
    let tag_map: HashMap<Uuid, NodeTags> = tags::visible_tags_for_nodes_conn(
        &mut conn,
        context.user.id,
        context.user.tenant_id,
        &node_ids,
    )
    .await
    .map_err(db_error)?;
    let items = rows
        .into_iter()
        .map(|row| {
            let mut matched_fields = Vec::new();
            if row.id_match {
                matched_fields.push("id".to_owned());
            }
            if row.name_match {
                matched_fields.push("name".to_owned());
            }
            if row.space_tag_match {
                matched_fields.push("spaceTag".to_owned());
            }
            if row.personal_tag_match {
                matched_fields.push("personalTag".to_owned());
            }
            if row.comment_match {
                matched_fields.push("comment".to_owned());
            }
            let node_tags = tag_map.get(&row.node_id).cloned().unwrap_or_default();
            let tags = node_tags
                .space
                .into_iter()
                .chain(node_tags.personal)
                .map(TagDto::from)
                .collect();
            let comment_snippet = if row.comment_match {
                row.matched_comment_body
                    .map(|body| comment_snippet(&body, keyword))
            } else {
                None
            };
            SearchHitDto {
                kind: row.kind,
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
                tags,
                favorite: row.favorited,
                comment_count: row.comment_count,
                matched_fields,
                comment_snippet,
            }
        })
        .collect();
    Ok(Json(SearchResponse {
        items,
        total,
        limit,
        offset,
    }))
}
