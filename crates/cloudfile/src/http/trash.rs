use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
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
    trash::{self, TrashEntry, TrashSettings},
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntryDto {
    pub node_type: String,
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
            node_type: entry.node_type,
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
    let settings = TrashSettings::from_env();
    let entries = trash::list_trash(db, context.user.id, settings.retention_days).await?;
    Ok(Json(entries.into_iter().map(TrashEntryDto::from).collect()))
}

/// Restore a trashed file or folder subtree.
#[utoipa::path(
    post,
    path = "/api/v1/trash/{node_type}/{node_id}/restore",
    tag = "trash",
    operation_id = "restoreTrashEntry",
    params(
        ("node_type" = String, Path, description = "Node type: file or folder"),
        ("node_id" = Uuid, Path, description = "Trashed node ID")
    ),
    responses(
        (status = 204, description = "Restored"),
        (status = 409, description = "Parent deleted or name conflict", body = ErrorResponse),
        (status = 404, description = "Trash entry not found", body = ErrorResponse)
    )
)]
pub async fn restore_trash_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_type, node_id)): Path<(String, Uuid)>,
) -> Result<axum::http::StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    match node_type.as_str() {
        "file" => trash::restore_file(db, context.user.id, node_id).await?,
        "folder" => trash::restore_folder(db, context.user.id, node_id).await?,
        other => {
            return Err(ApiError::bad_request(format!(
                "node type must be file or folder, got {other}"
            )));
        }
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Permanently delete a trashed file or folder subtree.
#[utoipa::path(
    delete,
    path = "/api/v1/trash/{node_type}/{node_id}",
    tag = "trash",
    operation_id = "purgeTrashEntry",
    params(
        ("node_type" = String, Path, description = "Node type: file or folder"),
        ("node_id" = Uuid, Path, description = "Trashed node ID")
    ),
    responses(
        (status = 204, description = "Permanently deleted"),
        (status = 404, description = "Trash entry not found", body = ErrorResponse)
    )
)]
pub async fn purge_trash_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_type, node_id)): Path<(String, Uuid)>,
) -> Result<axum::http::StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    trash::purge_trash(db, context.user.id, &node_type, node_id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
