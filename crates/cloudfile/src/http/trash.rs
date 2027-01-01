use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    state::AppState,
    trash::{self, TrashDetail, TrashEntry, TrashPathNode},
    trash_batch::{self, TrashBatch, TrashBatchItem},
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntryDto {
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub deleted_at: DateTime<Utc>,
    pub purge_after: DateTime<Utc>,
}

impl From<TrashEntry> for TrashEntryDto {
    fn from(entry: TrashEntry) -> Self {
        Self {
            kind: entry.kind,
            node_id: entry.node_id,
            name: entry.name,
            space_id: entry.space_id,
            space_name: entry.space_name,
            parent_id: entry.parent_id,
            size_bytes: entry.size_bytes,
            content_type: entry.content_type,
            deleted_at: entry.deleted_at,
            purge_after: entry.purge_after,
        }
    }
}

/// List recycle-bin roots visible to the current user.
#[utoipa::path(
    get,
    path = "/api/v1/trash",
    tag = "trash",
    operation_id = "listTrash",
    responses(
        (status = 200, description = "Trash entries", body = Vec<TrashEntryDto>),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse)
    )
)]
pub async fn list_trash(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<TrashEntryDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let entries =
        trash::list_trash(db, context.user.id, state.config().trash.retention_days).await?;
    Ok(Json(entries.into_iter().map(TrashEntryDto::from).collect()))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashPathNodeDto {
    pub node_id: Uuid,
    pub name: String,
    pub kind: String,
}

impl From<TrashPathNode> for TrashPathNodeDto {
    fn from(node: TrashPathNode) -> Self {
        Self {
            node_id: node.node_id,
            name: node.name,
            kind: node.kind,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashDetailDto {
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub deleted_at: DateTime<Utc>,
    pub purge_after: DateTime<Utc>,
    pub original_path: Option<String>,
    pub deleted_by: Option<Uuid>,
    pub deleted_by_name: Option<String>,
    pub ancestors: Vec<TrashPathNodeDto>,
}

impl From<TrashDetail> for TrashDetailDto {
    fn from(entry: TrashDetail) -> Self {
        Self {
            kind: entry.kind,
            node_id: entry.node_id,
            name: entry.name,
            space_id: entry.space_id,
            space_name: entry.space_name,
            parent_id: entry.parent_id,
            size_bytes: entry.size_bytes,
            content_type: entry.content_type,
            deleted_at: entry.deleted_at,
            purge_after: entry.purge_after,
            original_path: entry.original_path,
            deleted_by: entry.deleted_by,
            deleted_by_name: entry.deleted_by_name,
            ancestors: entry
                .ancestors
                .into_iter()
                .map(TrashPathNodeDto::from)
                .collect(),
        }
    }
}

/// Fetch read-only metadata for one trashed node.
#[utoipa::path(
    get,
    path = "/api/v1/trash/{node_id}",
    tag = "trash",
    operation_id = "getTrashEntry",
    params(("node_id" = Uuid, Path, description = "Trashed node ID")),
    responses(
        (status = 200, description = "Trash entry details", body = TrashDetailDto),
        (status = 404, description = "Trash entry not found", body = ErrorResponse)
    )
)]
pub async fn get_trash_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<Json<TrashDetailDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let detail = trash::get_trash_detail(
        db,
        context.user.id,
        node_id,
        state.config().trash.retention_days,
    )
    .await?;
    Ok(Json(TrashDetailDto::from(detail)))
}

/// List direct trashed children of a trashed folder for read-only browsing.
#[utoipa::path(
    get,
    path = "/api/v1/trash/{node_id}/entries",
    tag = "trash",
    operation_id = "listTrashChildren",
    params(("node_id" = Uuid, Path, description = "Trashed folder ID")),
    responses(
        (status = 200, description = "Trashed child entries", body = Vec<TrashEntryDto>),
        (status = 400, description = "Trash entry is not a folder", body = ErrorResponse),
        (status = 404, description = "Trash folder not found", body = ErrorResponse)
    )
)]
pub async fn list_trash_children(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<Json<Vec<TrashEntryDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = trash::list_trash_children(
        db,
        context.user.id,
        node_id,
        state.config().trash.retention_days,
    )
    .await?;
    Ok(Json(rows.into_iter().map(TrashEntryDto::from).collect()))
}

/// Restore a trashed file or folder subtree.
#[utoipa::path(
    post,
    path = "/api/v1/trash/{node_id}/restore",
    tag = "trash",
    operation_id = "restoreTrashEntry",
    params(("node_id" = Uuid, Path, description = "Trashed node ID")),
    responses(
        (status = 204, description = "Restored"),
        (status = 409, description = "Parent deleted or name conflict", body = ErrorResponse),
        (status = 404, description = "Trash entry not found", body = ErrorResponse)
    )
)]
pub async fn restore_trash_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<axum::http::StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    trash::restore_node(db, context.user.id, node_id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Permanently delete a trashed file or folder subtree.
#[utoipa::path(
    delete,
    path = "/api/v1/trash/{node_id}",
    tag = "trash",
    operation_id = "purgeTrashEntry",
    params(("node_id" = Uuid, Path, description = "Trashed node ID")),
    responses(
        (status = 204, description = "Permanently deleted"),
        (status = 404, description = "Trash entry not found", body = ErrorResponse)
    )
)]
pub async fn purge_trash_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<axum::http::StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    trash::purge_node(db, context.user.id, node_id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntryRef {
    pub kind: String,
    pub node_id: Uuid,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashBatchRequest {
    pub entries: Vec<TrashEntryRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashBatchItemDto {
    pub position: i32,
    pub kind: String,
    pub node_id: Uuid,
    pub status: String,
    pub error: Option<String>,
    pub released_bytes: i64,
    pub updated_at: DateTime<Utc>,
}

impl From<TrashBatchItem> for TrashBatchItemDto {
    fn from(item: TrashBatchItem) -> Self {
        Self {
            position: item.position,
            kind: item.kind,
            node_id: item.node_id,
            status: item.status,
            error: item.error,
            released_bytes: item.released_bytes,
            updated_at: item.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashBatchDto {
    pub id: Uuid,
    pub kind: String,
    pub status: String,
    pub total: i32,
    pub processed: i32,
    pub succeeded: i32,
    pub failed: i32,
    pub released_bytes: i64,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub items: Vec<TrashBatchItemDto>,
}

impl TrashBatchDto {
    fn from_parts(batch: TrashBatch, items: Vec<TrashBatchItem>) -> Self {
        Self {
            id: batch.id,
            kind: batch.kind,
            status: batch.status,
            total: batch.total,
            processed: batch.processed,
            succeeded: batch.succeeded,
            failed: batch.failed,
            released_bytes: batch.released_bytes,
            error: batch.error,
            created_at: batch.created_at,
            updated_at: batch.updated_at,
            started_at: batch.started_at,
            finished_at: batch.finished_at,
            items: items.into_iter().map(TrashBatchItemDto::from).collect(),
        }
    }
}

/// Permanently delete multiple recycle-bin roots asynchronously.
#[utoipa::path(
    post,
    path = "/api/v1/trash/purge",
    tag = "trash",
    operation_id = "purgeTrashBatch",
    request_body = TrashBatchRequest,
    responses(
        (status = 202, description = "Purge batch accepted", body = TrashBatchDto),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 404, description = "Entry is not a visible recycle-bin root", body = ErrorResponse)
    )
)]
pub async fn purge_trash_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<TrashBatchRequest>,
) -> Result<(StatusCode, Json<TrashBatchDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let entries = request
        .entries
        .into_iter()
        .map(|entry| (entry.kind, entry.node_id))
        .collect();
    let (batch, items) = trash_batch::create_batch(
        db,
        context.user.id,
        "purge",
        entries,
        state.config().trash.retention_days,
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(TrashBatchDto::from_parts(batch, items)),
    ))
}

/// Restore multiple recycle-bin roots asynchronously with per-item results.
#[utoipa::path(
    post,
    path = "/api/v1/trash/restore",
    tag = "trash",
    operation_id = "restoreTrashBatch",
    request_body = TrashBatchRequest,
    responses(
        (status = 202, description = "Restore batch accepted", body = TrashBatchDto),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 404, description = "Entry is not a visible recycle-bin root", body = ErrorResponse)
    )
)]
pub async fn restore_trash_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<TrashBatchRequest>,
) -> Result<(StatusCode, Json<TrashBatchDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let entries = request
        .entries
        .into_iter()
        .map(|entry| (entry.kind, entry.node_id))
        .collect();
    let (batch, items) = trash_batch::create_batch(
        db,
        context.user.id,
        "restore",
        entries,
        state.config().trash.retention_days,
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(TrashBatchDto::from_parts(batch, items)),
    ))
}

/// Clear all recycle-bin roots visible to the current user asynchronously.
#[utoipa::path(
    delete,
    path = "/api/v1/trash",
    tag = "trash",
    operation_id = "clearTrash",
    responses(
        (status = 202, description = "Clear batch accepted", body = TrashBatchDto),
        (status = 403, description = "API token lacks spaces:write", body = ErrorResponse)
    )
)]
pub async fn clear_trash(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<TrashBatchDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let roots = trash::list_trash(db, context.user.id, state.config().trash.retention_days).await?;
    let entries = roots
        .into_iter()
        .map(|entry| (entry.kind, entry.node_id))
        .collect();
    let (batch, items) = trash_batch::create_batch(
        db,
        context.user.id,
        "clear",
        entries,
        state.config().trash.retention_days,
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(TrashBatchDto::from_parts(batch, items)),
    ))
}

/// Query progress and per-item results for a trash batch.
#[utoipa::path(
    get,
    path = "/api/v1/trash/batches/{batch_id}",
    tag = "trash",
    operation_id = "getTrashBatch",
    params(("batch_id" = Uuid, Path, description = "Trash batch ID")),
    responses(
        (status = 200, description = "Trash batch status and items", body = TrashBatchDto),
        (status = 404, description = "Batch not found", body = ErrorResponse)
    )
)]
pub async fn get_trash_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(batch_id): Path<Uuid>,
) -> Result<Json<TrashBatchDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let (batch, items) = trash_batch::get_batch_detail(db, context.user.id, batch_id).await?;
    Ok(Json(TrashBatchDto::from_parts(batch, items)))
}
