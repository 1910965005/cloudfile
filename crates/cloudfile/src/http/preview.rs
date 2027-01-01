use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::Response,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::SCOPE_SPACES_READ,
    },
    preview::{self, PreviewAsset, PreviewVariant},
    state::AppState,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviewStatusQuery {
    /// Retry a failed or stale preview by resetting it to pending.
    pub retry: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviewStatusDto {
    pub file_id: Uuid,
    pub variant: String,
    pub status: String,
    pub content_type: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub byte_length: Option<i64>,
    pub updated_at: DateTime<Utc>,
    pub error: Option<String>,
}

impl From<(Uuid, PreviewAsset)> for PreviewStatusDto {
    fn from((file_id, asset): (Uuid, PreviewAsset)) -> Self {
        Self {
            file_id,
            variant: asset.variant,
            status: asset.status,
            content_type: asset.content_type,
            width: asset.width,
            height: asset.height,
            byte_length: asset.byte_length,
            updated_at: asset.updated_at,
            error: asset.error,
        }
    }
}

/// Return preview generation status, enqueueing the requested variant on
/// demand when its metadata row does not exist yet.
#[utoipa::path(
    get,
    path = "/api/v1/files/{file_id}/preview/{variant}/status",
    tag = "previews",
    operation_id = "getFilePreviewStatus",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("variant" = String, Path, description = "Preview variant: sm or md"),
        ("retry" = Option<bool>, Query, description = "Reset failed/stale preview to pending")
    ),
    responses(
        (status = 200, description = "Preview status", body = PreviewStatusDto),
        (status = 400, description = "Invalid variant", body = ErrorResponse),
        (status = 404, description = "File not found or preview unsupported", body = ErrorResponse)
    )
)]
pub async fn get_file_preview_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((file_id, variant)): Path<(Uuid, String)>,
    Query(query): Query<PreviewStatusQuery>,
) -> Result<Json<PreviewStatusDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let variant = PreviewVariant::parse(&variant)?;
    let (file, asset) = preview::get_preview_for_file(
        db,
        context.user.id,
        file_id,
        variant,
        query.retry.unwrap_or(false),
    )
    .await?;
    Ok(Json(PreviewStatusDto::from((file.id, asset))))
}

/// Return a ready preview/thumbnail image. Missing or not-yet-generated
/// previews return 404 with a stable error code while status polling or an
/// upload-triggered task completes.
#[utoipa::path(
    get,
    path = "/api/v1/files/{file_id}/preview/{variant}",
    tag = "previews",
    operation_id = "getFilePreview",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("variant" = String, Path, description = "Preview variant: sm or md")
    ),
    responses(
        (status = 200, description = "Preview image bytes", body = Vec<u8>, content_type = "image/webp"),
        (status = 400, description = "Invalid variant", body = ErrorResponse),
        (status = 404, description = "File not found, unsupported or preview not ready", body = ErrorResponse)
    )
)]
pub async fn get_file_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((file_id, variant)): Path<(Uuid, String)>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let variant = PreviewVariant::parse(&variant)?;
    let content = preview::preview_bytes(
        db,
        storage,
        Some(state.preview_cache()),
        context.user.id,
        file_id,
        variant,
    )
    .await?;
    let content_type = content
        .asset
        .content_type
        .clone()
        .unwrap_or_else(|| "image/webp".to_owned());
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, content.bytes.len().to_string())
        .header(
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        )
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(checksum) = content.asset.checksum_value.as_deref() {
        builder = builder.header(header::ETAG, format!("\"preview-{checksum}\""));
    }
    builder
        .body(Body::from(content.bytes))
        .map_err(|_| ApiError::internal("failed to build preview response"))
}

/// Return read-only preview status for a trashed file.
#[utoipa::path(
    get,
    path = "/api/v1/trash/{node_id}/preview/{variant}/status",
    tag = "trash",
    operation_id = "getTrashPreviewStatus",
    params(
        ("node_id" = Uuid, Path, description = "Trashed file ID"),
        ("variant" = String, Path, description = "Preview variant: sm or md"),
        ("retry" = Option<bool>, Query, description = "Reset failed/stale preview to pending")
    ),
    responses(
        (status = 200, description = "Trash preview status", body = PreviewStatusDto),
        (status = 400, description = "Invalid variant", body = ErrorResponse),
        (status = 404, description = "Trashed file not found or preview unsupported", body = ErrorResponse)
    )
)]
pub async fn get_trash_preview_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_id, variant)): Path<(Uuid, String)>,
    Query(query): Query<PreviewStatusQuery>,
) -> Result<Json<PreviewStatusDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let variant = PreviewVariant::parse(&variant)?;
    let (file, asset) = preview::get_trash_preview_for_file(
        db,
        context.user.id,
        node_id,
        variant,
        query.retry.unwrap_or(false),
    )
    .await?;
    Ok(Json(PreviewStatusDto::from((file.id, asset))))
}

/// Return a ready preview/thumbnail image for a trashed file.
#[utoipa::path(
    get,
    path = "/api/v1/trash/{node_id}/preview/{variant}",
    tag = "trash",
    operation_id = "getTrashPreview",
    params(
        ("node_id" = Uuid, Path, description = "Trashed file ID"),
        ("variant" = String, Path, description = "Preview variant: sm or md")
    ),
    responses(
        (status = 200, description = "Trash preview image bytes", body = Vec<u8>, content_type = "image/webp"),
        (status = 400, description = "Invalid variant", body = ErrorResponse),
        (status = 404, description = "Trashed file not found, unsupported or preview not ready", body = ErrorResponse)
    )
)]
pub async fn get_trash_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_id, variant)): Path<(Uuid, String)>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let variant = PreviewVariant::parse(&variant)?;
    let content = preview::trash_preview_bytes(
        db,
        storage,
        Some(state.preview_cache()),
        context.user.id,
        node_id,
        variant,
    )
    .await?;
    let content_type = content
        .asset
        .content_type
        .clone()
        .unwrap_or_else(|| "image/webp".to_owned());
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, content.bytes.len().to_string())
        .header(
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        )
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(checksum) = content.asset.checksum_value.as_deref() {
        builder = builder.header(header::ETAG, format!("\"preview-{checksum}\""));
    }
    builder
        .body(Body::from(content.bytes))
        .map_err(|_| ApiError::internal("failed to build preview response"))
}
