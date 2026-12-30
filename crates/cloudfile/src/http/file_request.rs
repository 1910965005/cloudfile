use axum::{
    Json,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    file_request::{self, FileRequest},
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    state::AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileRequestRequest {
    pub folder_id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub max_files: Option<i32>,
    pub max_total_bytes: Option<i64>,
    pub max_file_bytes: Option<i64>,
    pub allowed_content_types: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileRequestDto {
    pub id: Uuid,
    pub space_id: Uuid,
    pub folder_id: Option<Uuid>,
    pub token_prefix: String,
    pub title: String,
    pub description: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub max_files: i32,
    pub max_total_bytes: i64,
    pub max_file_bytes: i64,
    pub allowed_content_types: Option<Vec<String>>,
    pub uploaded_files: i32,
    pub uploaded_bytes: i64,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

impl From<FileRequest> for FileRequestDto {
    fn from(request: FileRequest) -> Self {
        Self {
            id: request.id,
            space_id: request.space_id,
            folder_id: request.node_id,
            token_prefix: request.token_prefix,
            title: request.title,
            description: request.description,
            expires_at: request.expires_at,
            revoked_at: request.revoked_at,
            max_files: request.max_files,
            max_total_bytes: request.max_total_bytes,
            max_file_bytes: request.max_file_bytes,
            allowed_content_types: request.allowed_content_types,
            uploaded_files: request.uploaded_files,
            uploaded_bytes: request.uploaded_bytes,
            created_by: request.created_by,
            created_at: request.created_at,
            updated_at: request.updated_at,
            last_used_at: request.last_used_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedFileRequestResponse {
    pub request: FileRequestDto,
    /// Plaintext token, returned once at creation.
    pub token: String,
    /// Public page path (`/r/{token}`).
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicFileRequestDto {
    pub title: String,
    pub description: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub max_files: i32,
    pub max_total_bytes: i64,
    pub max_file_bytes: i64,
    pub allowed_content_types: Option<Vec<String>>,
    pub uploaded_files: i32,
    pub uploaded_bytes: i64,
}

impl From<FileRequest> for PublicFileRequestDto {
    fn from(request: FileRequest) -> Self {
        Self {
            title: request.title,
            description: request.description,
            expires_at: request.expires_at,
            max_files: request.max_files,
            max_total_bytes: request.max_total_bytes,
            max_file_bytes: request.max_file_bytes,
            allowed_content_types: request.allowed_content_types,
            uploaded_files: request.uploaded_files,
            uploaded_bytes: request.uploaded_bytes,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicFileRequestUploadRequest {
    pub name: String,
    pub content_type: Option<String>,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicFileRequestUploadSessionDto {
    pub upload_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicFileRequestUploadResultDto {
    pub file_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub uploaded_files: i32,
    pub uploaded_bytes: i64,
}

#[utoipa::path(
    post,
    path = "/api/v1/spaces/{space_id}/file-requests",
    tag = "file-requests",
    operation_id = "createFileRequest",
    params(("space_id" = Uuid, Path, description = "Target space ID")),
    request_body = CreateFileRequestRequest,
    responses(
        (status = 201, description = "File request created", body = CreatedFileRequestResponse),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Editor permission required", body = ErrorResponse)
    )
)]
pub async fn create_file_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Json(request): Json<CreateFileRequestRequest>,
) -> Result<(StatusCode, Json<CreatedFileRequestResponse>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let (created, token) = file_request::create_file_request(
        db,
        context.user.id,
        space_id,
        file_request::CreateFileRequestInput {
            folder_id: request.folder_id,
            title: request.title,
            description: request.description,
            expires_at: request.expires_at,
            max_files: request.max_files,
            max_total_bytes: request.max_total_bytes,
            max_file_bytes: request.max_file_bytes,
            allowed_content_types: request.allowed_content_types,
        },
        state.config().web.file_request_max_file_bytes,
    )
    .await?;
    let path = format!("/r/{token}");
    Ok((
        StatusCode::CREATED,
        Json(CreatedFileRequestResponse {
            request: created.into(),
            token,
            path,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}/file-requests",
    tag = "file-requests",
    operation_id = "listFileRequests",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    responses(
        (status = 200, description = "File requests in space", body = Vec<FileRequestDto>),
        (status = 403, description = "Permission denied", body = ErrorResponse)
    )
)]
pub async fn list_file_requests(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
) -> Result<Json<Vec<FileRequestDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let requests = file_request::list_file_requests(db, context.user.id, space_id).await?;
    Ok(Json(
        requests.into_iter().map(FileRequestDto::from).collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/file-requests/{request_id}",
    tag = "file-requests",
    operation_id = "getFileRequest",
    params(("request_id" = Uuid, Path, description = "File request ID")),
    responses(
        (status = 200, description = "File request", body = FileRequestDto),
        (status = 404, description = "Not found", body = ErrorResponse)
    )
)]
pub async fn get_file_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(request_id): Path<Uuid>,
) -> Result<Json<FileRequestDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let request = file_request::get_file_request(db, context.user.id, request_id).await?;
    Ok(Json(request.into()))
}

#[utoipa::path(
    delete,
    path = "/api/v1/file-requests/{request_id}",
    tag = "file-requests",
    operation_id = "revokeFileRequest",
    params(("request_id" = Uuid, Path, description = "File request ID")),
    responses(
        (status = 200, description = "File request revoked", body = FileRequestDto),
        (status = 404, description = "Not found", body = ErrorResponse)
    )
)]
pub async fn revoke_file_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(request_id): Path<Uuid>,
) -> Result<Json<FileRequestDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let request = file_request::revoke_file_request(db, context.user.id, request_id).await?;
    Ok(Json(request.into()))
}

#[utoipa::path(
    get,
    path = "/api/v1/public/file-requests/{token}",
    tag = "file-requests",
    operation_id = "getPublicFileRequest",
    params(("token" = String, Path, description = "File request token")),
    responses(
        (status = 200, description = "Public file request metadata", body = PublicFileRequestDto),
        (status = 404, description = "Unavailable, expired or revoked", body = ErrorResponse)
    )
)]
pub async fn get_public_file_request(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<PublicFileRequestDto>, ApiError> {
    let db = database(&state)?;
    let request = file_request::public_file_request(db, &token).await?;
    Ok(Json(request.into()))
}

#[utoipa::path(
    post,
    path = "/api/v1/public/file-requests/{token}/uploads",
    tag = "file-requests",
    operation_id = "createPublicFileRequestUpload",
    params(("token" = String, Path, description = "File request token")),
    request_body = PublicFileRequestUploadRequest,
    responses(
        (status = 201, description = "Upload session created", body = PublicFileRequestUploadSessionDto),
        (status = 400, description = "Invalid request or content type", body = ErrorResponse),
        (status = 404, description = "File request unavailable", body = ErrorResponse),
        (status = 413, description = "Limit exceeded", body = ErrorResponse)
    )
)]
pub async fn create_public_file_request_upload(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Json(request): Json<PublicFileRequestUploadRequest>,
) -> Result<(StatusCode, Json<PublicFileRequestUploadSessionDto>), ApiError> {
    let db = database(&state)?;
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let session = file_request::create_public_upload(
        db,
        storage,
        &token,
        &request.name,
        request.content_type.as_deref(),
        request.size_bytes,
        state.upload_settings(),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(PublicFileRequestUploadSessionDto {
            upload_id: session.upload_id,
            name: session.name,
            size_bytes: session.size_bytes,
            expires_at: session.expires_at,
        }),
    ))
}

#[utoipa::path(
    put,
    path = "/api/v1/public/file-requests/{token}/uploads/{upload_id}/content",
    tag = "file-requests",
    operation_id = "uploadPublicFileRequestContent",
    params(
        ("token" = String, Path, description = "File request token"),
        ("upload_id" = Uuid, Path, description = "Upload session ID")
    ),
    responses(
        (status = 200, description = "File submitted", body = PublicFileRequestUploadResultDto),
        (status = 404, description = "File request or upload not found", body = ErrorResponse),
        (status = 409, description = "Name conflict or limits reached", body = ErrorResponse)
    )
)]
pub async fn upload_public_file_request_content(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((token, upload_id)): Path<(String, Uuid)>,
    body: Body,
) -> Result<Json<PublicFileRequestUploadResultDto>, ApiError> {
    let db = database(&state)?;
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let content_length = crate::http::upload::declared_content_length(&headers)?;
    let _stream_permit = crate::http::upload::acquire_upload_stream(&state)?;
    let result = file_request::complete_public_upload(
        db,
        storage,
        &token,
        upload_id,
        crate::http::upload::streaming_body(body),
        content_length,
        state.upload_settings(),
    )
    .await?;
    Ok(Json(PublicFileRequestUploadResultDto {
        file_id: result.file_id,
        name: result.name,
        size_bytes: result.size_bytes,
        uploaded_files: result.uploaded_files,
        uploaded_bytes: result.uploaded_bytes,
    }))
}
