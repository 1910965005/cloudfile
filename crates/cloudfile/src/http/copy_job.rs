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
    copy_job::{self, CopyJob, CreateCopyJobInput},
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    state::AppState,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFolderCopyRequest {
    pub target_space_id: Option<Uuid>,
    pub target_parent_id: Option<Uuid>,
    pub name: Option<String>,
    /// `fail` (default) or `rename`.
    pub conflict_policy: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CopyJobDto {
    pub id: Uuid,
    pub source_space_id: Uuid,
    pub target_space_id: Uuid,
    pub source_folder_id: Uuid,
    pub target_parent_id: Option<Uuid>,
    pub target_name: String,
    pub conflict_policy: String,
    pub target_node_id: Option<Uuid>,
    pub status: String,
    pub total_files: i64,
    pub total_bytes: i64,
    pub copied_files: i64,
    pub copied_bytes: i64,
    pub quota_reserved_bytes: i64,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl From<CopyJob> for CopyJobDto {
    fn from(job: CopyJob) -> Self {
        Self {
            id: job.id,
            source_space_id: job.space_id,
            target_space_id: job.target_space_id,
            source_folder_id: job.source_folder_id,
            target_parent_id: job.target_parent_id,
            target_name: job.target_name,
            conflict_policy: job.conflict_policy,
            target_node_id: job.target_node_id,
            status: job.status,
            total_files: job.total_files,
            total_bytes: job.total_bytes,
            copied_files: job.copied_files,
            copied_bytes: job.copied_bytes,
            quota_reserved_bytes: job.quota_reserved_bytes,
            error: job.error,
            created_at: job.created_at,
            updated_at: job.updated_at,
            started_at: job.started_at,
            finished_at: job.finished_at,
        }
    }
}

/// Start an asynchronous copy of a folder and its active subtree.
#[utoipa::path(
    post,
    path = "/api/v1/folders/{folder_id}/copy",
    tag = "copy-jobs",
    operation_id = "copyFolder",
    params(("folder_id" = Uuid, Path, description = "Source folder ID")),
    request_body = CreateFolderCopyRequest,
    responses(
        (status = 202, description = "Copy job accepted", body = CopyJobDto),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Source or target not found", body = ErrorResponse),
        (status = 409, description = "Name conflict or quota exceeded", body = ErrorResponse)
    )
)]
pub async fn copy_folder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(folder_id): Path<Uuid>,
    Json(request): Json<CreateFolderCopyRequest>,
) -> Result<(StatusCode, Json<CopyJobDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let job = copy_job::create_copy_job(
        db,
        context.user.id,
        folder_id,
        CreateCopyJobInput {
            target_space_id: request.target_space_id,
            target_parent_id: request.target_parent_id,
            name: request.name,
            conflict_policy: request.conflict_policy,
        },
        state.config().copy_max_files,
        state.config().upload.default_space_quota_bytes,
    )
    .await?;
    Ok((StatusCode::ACCEPTED, Json(CopyJobDto::from(job))))
}

/// Query a folder copy job's status, progress and final target node.
#[utoipa::path(
    get,
    path = "/api/v1/copy-jobs/{job_id}",
    tag = "copy-jobs",
    operation_id = "getCopyJob",
    params(("job_id" = Uuid, Path, description = "Copy job ID")),
    responses(
        (status = 200, description = "Copy job status", body = CopyJobDto),
        (status = 404, description = "Copy job not found", body = ErrorResponse)
    )
)]
pub async fn get_copy_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(job_id): Path<Uuid>,
) -> Result<Json<CopyJobDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let job = copy_job::get_copy_job(db, context.user.id, job_id).await?;
    Ok(Json(CopyJobDto::from(job)))
}

/// Request cancellation of a pending/running copy job (best effort at batch
/// boundaries; copied staging data and quota are cleaned up by the worker).
#[utoipa::path(
    post,
    path = "/api/v1/copy-jobs/{job_id}/cancel",
    tag = "copy-jobs",
    operation_id = "cancelCopyJob",
    params(("job_id" = Uuid, Path, description = "Copy job ID")),
    responses(
        (status = 200, description = "Cancellation requested", body = CopyJobDto),
        (status = 409, description = "Job already completed", body = ErrorResponse),
        (status = 404, description = "Copy job not found", body = ErrorResponse)
    )
)]
pub async fn cancel_copy_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(job_id): Path<Uuid>,
) -> Result<Json<CopyJobDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let job = copy_job::cancel_copy_job(db, context.user.id, job_id).await?;
    Ok(Json(CopyJobDto::from(job)))
}
