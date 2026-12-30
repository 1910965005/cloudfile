use std::{
    collections::BTreeMap,
    pin::Pin,
    task::{Context, Poll},
};

use axum::{
    Json,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use http_body::{Body as HttpBody, Frame};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        metadata::FileDto,
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    state::AppState,
    upload::{self, CreateUpload, PresignedUpload, UploadSession},
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UploadSessionDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub content_type: Option<String>,
    pub size_bytes: i64,
    pub mode: String,
    pub requested_mode: Option<String>,
    pub fallback_used: bool,
    pub status: String,
    pub strategy: String,
    pub blob_id: Uuid,
    pub part_size_bytes: i64,
    pub part_count: i32,
    pub checksum_algorithm: String,
    pub expires_at: DateTime<Utc>,
    pub idle_expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

impl From<UploadSession> for UploadSessionDto {
    fn from(session: UploadSession) -> Self {
        Self {
            id: session.id,
            tenant_id: session.tenant_id,
            space_id: session.space_id,
            parent_id: session.parent_id,
            name: session.name,
            content_type: session.content_type,
            size_bytes: session.size_bytes,
            mode: session.mode,
            requested_mode: session.requested_mode,
            fallback_used: session.fallback_used,
            status: session.status,
            strategy: session.strategy,
            blob_id: session.blob_id,
            part_size_bytes: session.part_size_bytes,
            part_count: session.part_count,
            checksum_algorithm: session.checksum_algorithm,
            expires_at: session.expires_at,
            idle_expires_at: session.idle_expires_at,
            created_at: session.created_at,
            updated_at: session.updated_at,
            completed_at: session.completed_at,
            last_error: session.last_error,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateUploadRequest {
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub content_type: Option<String>,
    pub size_bytes: i64,
    pub preferred_mode: Option<String>,
    pub allow_fallback: Option<bool>,
    /// Upload a new version of an existing file instead of creating a new file.
    pub target_file_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UploadPartDto {
    pub part_number: i32,
    pub etag: String,
    pub size_bytes: Option<i64>,
    pub checksum_crc64_nvme: Option<String>,
}

impl From<cloudfile_storage::UploadedPart> for UploadPartDto {
    fn from(part: cloudfile_storage::UploadedPart) -> Self {
        Self {
            part_number: part.part_number,
            etag: part.etag,
            size_bytes: part.size.and_then(|size| i64::try_from(size).ok()),
            checksum_crc64_nvme: part.checksum_crc64_nvme,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UploadPartsResponse {
    pub upload: UploadSessionDto,
    pub parts: Vec<UploadPartDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CompleteUploadResponse {
    pub upload: UploadSessionDto,
    pub file: FileDto,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresignContentRequest {
    /// Optional base64 checksum bound into the signed request header.
    pub checksum_value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresignPartRequest {
    /// Base64 checksum of the part, bound into the signed request header.
    pub checksum_value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresignedUploadDto {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

impl From<PresignedUpload> for PresignedUploadDto {
    fn from(upload: PresignedUpload) -> Self {
        Self {
            method: upload.method.to_owned(),
            url: upload.url,
            headers: upload.headers,
            expires_at: upload.expires_at,
        }
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Adapter from axum's non-`Sync` request body to the `Sync` streaming body
/// required by the object storage client. A bounded channel preserves
/// backpressure and never buffers the whole object in memory.
pub(crate) struct StreamingBody {
    rx: tokio::sync::mpsc::Receiver<Result<Bytes, BoxError>>,
}

impl HttpBody for StreamingBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(Ok(bytes))) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(error))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

pub(crate) fn streaming_body(mut body: Body) -> StreamingBody {
    use http_body_util::BodyExt;
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = tx.closed() => break,
                frame = body.frame() => {
                    match frame {
                        Some(Ok(frame)) => {
                            if let Ok(data) = frame.into_data()
                                && tx.send(Ok(data)).await.is_err()
                            {
                                break;
                            }
                        }
                        Some(Err(error)) => {
                            let _ = tx.send(Err(Box::new(error) as BoxError)).await;
                            break;
                        }
                        None => break,
                    }
                }
            }
        }
    });
    StreamingBody { rx }
}

fn storage(state: &AppState) -> Result<&cloudfile_storage::S3Storage, ApiError> {
    state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))
}

pub(crate) fn acquire_upload_stream(
    state: &AppState,
) -> Result<tokio::sync::OwnedSemaphorePermit, ApiError> {
    state.try_acquire_upload_stream().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "server_busy",
            "server is handling too many concurrent upload streams",
        )
        .with_retry_after(1)
    })
}

pub(crate) fn declared_content_length(headers: &HeaderMap) -> Result<u64, ApiError> {
    let raw = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::LENGTH_REQUIRED,
                "length_required",
                "Content-Length is required for proxy uploads",
            )
        })?;
    raw.parse::<u64>()
        .map_err(|_| ApiError::bad_request("Content-Length must be a non-negative integer"))
}

/// Create an upload session and reserve quota for its declared size.
#[utoipa::path(
    post,
    path = "/api/v1/spaces/{space_id}/uploads",
    tag = "uploads",
    operation_id = "createUpload",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    request_body = CreateUploadRequest,
    responses(
        (status = 201, description = "Upload session created", body = UploadSessionDto),
        (status = 403, description = "Editor permission required", body = ErrorResponse),
        (status = 409, description = "Name conflict or quota exceeded", body = ErrorResponse)
    )
)]
pub async fn create_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Json(request): Json<CreateUploadRequest>,
) -> Result<(StatusCode, Json<UploadSessionDto>), ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let session = upload::create_upload(
        db,
        storage,
        context.user.id,
        CreateUpload {
            space_id,
            parent_id: request.parent_id,
            name: request.name,
            content_type: request.content_type,
            size_bytes: request.size_bytes,
            preferred_mode: request.preferred_mode,
            allow_fallback: request.allow_fallback.unwrap_or(false),
            target_file_id: request.target_file_id,
        },
        state.upload_settings(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(UploadSessionDto::from(session))))
}

/// Fetch an upload session owned by the current user.
#[utoipa::path(
    get,
    path = "/api/v1/uploads/{upload_id}",
    tag = "uploads",
    operation_id = "getUpload",
    params(("upload_id" = Uuid, Path, description = "Upload session ID")),
    responses(
        (status = 200, description = "Upload session", body = UploadSessionDto),
        (status = 404, description = "Upload not found", body = ErrorResponse)
    )
)]
pub async fn get_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
) -> Result<Json<UploadSessionDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let session = upload::get_upload(db, context.user.id, upload_id).await?;
    Ok(Json(UploadSessionDto::from(session)))
}

/// Stream a complete proxy upload body for a single-PUT upload session.
#[utoipa::path(
    put,
    path = "/api/v1/uploads/{upload_id}/content",
    tag = "uploads",
    operation_id = "uploadSingleContent",
    params(("upload_id" = Uuid, Path, description = "Upload session ID")),
    responses(
        (status = 200, description = "Content stored and verified; ready to complete", body = UploadSessionDto),
        (status = 400, description = "Invalid size or strategy", body = ErrorResponse),
        (status = 411, description = "Content-Length required", body = ErrorResponse)
    )
)]
pub async fn upload_single_content(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
    body: Body,
) -> Result<Json<UploadSessionDto>, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let content_length = declared_content_length(&headers)?;
    let _stream_permit = acquire_upload_stream(&state)?;
    let session = upload::upload_single_stream(
        db,
        storage,
        context.user.id,
        upload_id,
        streaming_body(body),
        content_length,
        state.upload_settings(),
    )
    .await?;
    Ok(Json(UploadSessionDto::from(session)))
}

/// Stream one logical part for a multipart proxy upload.
#[utoipa::path(
    put,
    path = "/api/v1/uploads/{upload_id}/parts/{part_number}",
    tag = "uploads",
    operation_id = "uploadPart",
    params(
        ("upload_id" = Uuid, Path, description = "Upload session ID"),
        ("part_number" = i32, Path, description = "Part number from 1 to partCount")
    ),
    responses(
        (status = 200, description = "Part uploaded", body = UploadPartDto),
        (status = 400, description = "Invalid part number or size", body = ErrorResponse),
        (status = 411, description = "Content-Length required", body = ErrorResponse)
    )
)]
pub async fn upload_part(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((upload_id, part_number)): Path<(Uuid, i32)>,
    body: Body,
) -> Result<Json<UploadPartDto>, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let content_length = declared_content_length(&headers)?;
    let _stream_permit = acquire_upload_stream(&state)?;
    let part = upload::upload_part_stream(
        db,
        storage,
        context.user.id,
        upload_id,
        part_number,
        streaming_body(body),
        content_length,
        state.upload_settings(),
    )
    .await?;
    Ok(Json(UploadPartDto::from(part)))
}

/// Return a short-lived presigned PUT URL for a direct single upload session.
#[utoipa::path(
    post,
    path = "/api/v1/uploads/{upload_id}/content/presign",
    tag = "uploads",
    operation_id = "presignUploadContent",
    params(("upload_id" = Uuid, Path, description = "Upload session ID")),
    request_body = PresignContentRequest,
    responses(
        (status = 200, description = "Presigned single-object upload target", body = PresignedUploadDto),
        (status = 400, description = "Invalid session mode, strategy or checksum", body = ErrorResponse),
        (status = 404, description = "Upload not found", body = ErrorResponse),
        (status = 409, description = "Upload session is not active", body = ErrorResponse)
    )
)]
pub async fn presign_upload_content(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
    Json(request): Json<PresignContentRequest>,
) -> Result<Json<PresignedUploadDto>, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let signed = upload::presign_single_upload(
        db,
        storage,
        context.user.id,
        upload_id,
        request.checksum_value.as_deref(),
        state.upload_settings(),
    )
    .await?;
    Ok(Json(PresignedUploadDto::from(signed)))
}

/// Return a short-lived presigned UploadPart URL for one logical part.
#[utoipa::path(
    post,
    path = "/api/v1/uploads/{upload_id}/parts/{part_number}/presign",
    tag = "uploads",
    operation_id = "presignUploadPart",
    params(
        ("upload_id" = Uuid, Path, description = "Upload session ID"),
        ("part_number" = i32, Path, description = "Part number from 1 to partCount")
    ),
    request_body = PresignPartRequest,
    responses(
        (status = 200, description = "Presigned part upload target", body = PresignedUploadDto),
        (status = 400, description = "Invalid session mode, strategy, part number or checksum", body = ErrorResponse),
        (status = 404, description = "Upload not found", body = ErrorResponse),
        (status = 409, description = "Upload session is not active", body = ErrorResponse)
    )
)]
pub async fn presign_upload_part(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((upload_id, part_number)): Path<(Uuid, i32)>,
    Json(request): Json<PresignPartRequest>,
) -> Result<Json<PresignedUploadDto>, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let signed = upload::presign_upload_part(
        db,
        storage,
        context.user.id,
        upload_id,
        part_number,
        &request.checksum_value,
        state.upload_settings(),
    )
    .await?;
    Ok(Json(PresignedUploadDto::from(signed)))
}

/// Query uploaded parts for resume, using object storage ListParts as truth.
#[utoipa::path(
    get,
    path = "/api/v1/uploads/{upload_id}/parts",
    tag = "uploads",
    operation_id = "listUploadParts",
    params(("upload_id" = Uuid, Path, description = "Upload session ID")),
    responses(
        (status = 200, description = "Uploaded parts", body = UploadPartsResponse),
        (status = 404, description = "Upload not found", body = ErrorResponse)
    )
)]
pub async fn list_upload_parts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
) -> Result<Json<UploadPartsResponse>, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let result = upload::list_upload_parts(db, storage, context.user.id, upload_id).await?;
    Ok(Json(UploadPartsResponse {
        upload: UploadSessionDto::from(result.session),
        parts: result.parts.into_iter().map(UploadPartDto::from).collect(),
    }))
}

/// Verify storage and commit the uploaded object as file metadata.
#[utoipa::path(
    post,
    path = "/api/v1/uploads/{upload_id}/complete",
    tag = "uploads",
    operation_id = "completeUpload",
    params(("upload_id" = Uuid, Path, description = "Upload session ID")),
    responses(
        (status = 200, description = "Upload committed", body = CompleteUploadResponse),
        (status = 409, description = "Incomplete upload, expired session or name conflict", body = ErrorResponse)
    )
)]
pub async fn complete_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
) -> Result<Json<CompleteUploadResponse>, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let completed = upload::complete_upload_with_settings(
        db,
        storage,
        context.user.id,
        upload_id,
        state.upload_settings(),
    )
    .await?;
    Ok(Json(CompleteUploadResponse {
        upload: UploadSessionDto::from(completed.session),
        file: FileDto::from(completed.file),
    }))
}

/// Abort an upload session, release its quota reservation and queue cleanup.
#[utoipa::path(
    delete,
    path = "/api/v1/uploads/{upload_id}",
    tag = "uploads",
    operation_id = "abortUpload",
    params(("upload_id" = Uuid, Path, description = "Upload session ID")),
    responses(
        (status = 204, description = "Upload aborted"),
        (status = 404, description = "Upload not found", body = ErrorResponse),
        (status = 409, description = "Upload already committed", body = ErrorResponse)
    )
)]
pub async fn abort_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let session = upload::abort_upload(db, context.user.id, upload_id).await?;
    upload::cleanup_terminated_storage(storage, &session).await;
    Ok(StatusCode::NO_CONTENT)
}
