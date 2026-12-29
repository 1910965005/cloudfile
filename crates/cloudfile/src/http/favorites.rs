use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    favorites::{self, FavoriteItem},
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    state::AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteDto {
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub favorited_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<FavoriteItem> for FavoriteDto {
    fn from(item: FavoriteItem) -> Self {
        Self {
            kind: item.kind,
            node_id: item.node_id,
            name: item.name,
            space_id: item.space_id,
            space_name: item.space_name,
            parent_id: item.parent_id,
            size_bytes: item.size_bytes,
            content_type: item.content_type,
            favorited_at: item.favorited_at,
            updated_at: item.updated_at,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteListResponse {
    pub items: Vec<FavoriteDto>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

#[utoipa::path(
    get,
    path = "/api/v1/favorites",
    tag = "favorites",
    operation_id = "listFavorites",
    params(
        ("limit" = Option<i64>, Query, description = "Page size (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)")
    ),
    responses(
        (status = 200, description = "Current user's favorites", body = FavoriteListResponse),
        (status = 403, description = "Permission denied", body = ErrorResponse)
    )
)]
pub async fn list_favorites(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FavoriteListQuery>,
) -> Result<Json<FavoriteListResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let page = favorites::list_favorites(db, context.user.id, limit, offset).await?;
    Ok(Json(FavoriteListResponse {
        items: page.items.into_iter().map(FavoriteDto::from).collect(),
        total: page.total,
        limit,
        offset,
    }))
}

#[utoipa::path(
    put,
    path = "/api/v1/nodes/{node_id}/favorite",
    tag = "favorites",
    operation_id = "setFavorite",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    responses(
        (status = 204, description = "Node favorited"),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn set_favorite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    favorites::set_favorite(db, context.user.id, node_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/api/v1/nodes/{node_id}/favorite",
    tag = "favorites",
    operation_id = "removeFavorite",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    responses(
        (status = 204, description = "Node removed from favorites"),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Node or favorite not found", body = ErrorResponse)
    )
)]
pub async fn remove_favorite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    favorites::remove_favorite(db, context.user.id, node_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
