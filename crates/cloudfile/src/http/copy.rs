use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    copy::{self, CopyError},
    http::{
        error::{ApiError, ErrorResponse},
        metadata::{EntryDto, FileDto},
        session::{authenticate, database, require_scope},
        spaces::SCOPE_SPACES_WRITE,
    },
    state::AppState,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CopyFileRequest {
    /// Target space; defaults to the source file's space.
    pub target_space_id: Option<Uuid>,
    /// Target folder; null copies into the target space root.
    pub target_parent_id: Option<Uuid>,
    /// Optional new name; defaults to the source name.
    pub name: Option<String>,
}

/// Copy a file to another folder (same tenant, editor permission required on target).
#[utoipa::path(
    post,
    path = "/api/v1/files/{file_id}/copy",
    tag = "metadata",
    operation_id = "copyFile",
    params(("file_id" = Uuid, Path, description = "Source file ID")),
    request_body = CopyFileRequest,
    responses(
        (status = 201, description = "Copied file metadata", body = FileDto),
        (status = 400, description = "Invalid copy request", body = ErrorResponse),
        (status = 404, description = "Source or target not found", body = ErrorResponse),
        (status = 409, description = "Name conflict or quota exceeded", body = ErrorResponse)
    )
)]
pub async fn copy_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
    Json(request): Json<CopyFileRequest>,
) -> Result<(StatusCode, Json<FileDto>), ApiError> {
    let db = database(&state)?;
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let file = copy::copy_file(
        db,
        storage,
        context.user.id,
        file_id,
        request.target_space_id,
        request.target_parent_id,
        request.name.as_deref(),
        state.upload_settings().default_space_quota_bytes,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(FileDto::from(file))))
}

impl From<CopyError> for ApiError {
    fn from(error: CopyError) -> Self {
        match error {
            CopyError::Database(error) => {
                tracing::error!(error = %error, "copy database operation failed");
                Self::internal("internal server error")
            }
            CopyError::Storage(error) => match error {
                cloudfile_storage::StorageError::NotFound(_) => {
                    Self::not_found("file content not found")
                }
                cloudfile_storage::StorageError::InvalidConfig(message) => {
                    tracing::error!(error = %message, "storage configuration is invalid");
                    Self::internal("storage is not configured correctly")
                }
                _ => Self::bad_gateway("object storage request failed"),
            },
            CopyError::Metadata(error) => Self::from(error),
            CopyError::Space(error) => Self::from(error),
            CopyError::Quota(error) => Self::from(error),
            CopyError::Validation(message) => Self::bad_request(message),
            CopyError::NotFound => Self::not_found("resource not found"),
            CopyError::Forbidden => Self::forbidden("permission denied"),
            CopyError::Conflict(message) => Self::conflict(message),
            CopyError::QuotaExceeded(message) => {
                Self::new(StatusCode::CONFLICT, "quota_exceeded", message)
            }
        }
    }
}

#[allow(dead_code)]
fn _entry_marker(_: EntryDto) {}
