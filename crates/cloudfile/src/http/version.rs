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
    download::content_disposition,
    http::{
        download::stream_body,
        error::{ApiError, ErrorResponse},
        metadata::FileDto,
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    state::AppState,
    version::{self, VersionView},
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VersionListQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VersionDto {
    pub id: Uuid,
    pub file_id: Uuid,
    pub version_no: i32,
    pub blob_id: Option<Uuid>,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub checksum_algorithm: Option<String>,
    pub checksum_value: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub source: String,
    pub restored_from_version_id: Option<Uuid>,
    pub is_pinned: bool,
    pub label: Option<String>,
    pub is_current: bool,
}

impl From<VersionView> for VersionDto {
    fn from(version: VersionView) -> Self {
        Self {
            id: version.id,
            file_id: version.file_id,
            version_no: version.version_no,
            blob_id: version.blob_id,
            size_bytes: version.size_bytes,
            content_type: version.content_type,
            checksum_algorithm: version.checksum_algorithm,
            checksum_value: version.checksum_value,
            created_by: version.created_by,
            created_by_name: version.created_by_name,
            created_at: version.created_at,
            source: version.source,
            restored_from_version_id: version.restored_from_version_id,
            is_pinned: version.is_pinned,
            label: version.label,
            is_current: version.is_current,
        }
    }
}

/// List all retained versions of a file (newest first).
#[utoipa::path(
    get,
    path = "/api/v1/files/{file_id}/versions",
    tag = "versions",
    operation_id = "listFileVersions",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("limit" = Option<i64>, Query, description = "Page size (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)")
    ),
    responses(
        (status = 200, description = "File versions", body = Vec<VersionDto>),
        (status = 404, description = "File not found", body = ErrorResponse)
    )
)]
pub async fn list_file_versions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
    Query(query): Query<VersionListQuery>,
) -> Result<Json<Vec<VersionDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let versions = version::list_versions(
        db,
        context.user.id,
        file_id,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
    .await?;
    Ok(Json(versions.into_iter().map(VersionDto::from).collect()))
}

/// Fetch one file version metadata record.
#[utoipa::path(
    get,
    path = "/api/v1/files/{file_id}/versions/{version_id}",
    tag = "versions",
    operation_id = "getFileVersion",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("version_id" = Uuid, Path, description = "Version ID")
    ),
    responses(
        (status = 200, description = "Version metadata", body = VersionDto),
        (status = 404, description = "File or version not found", body = ErrorResponse)
    )
)]
pub async fn get_file_version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((file_id, version_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<VersionDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let version = version::get_version(db, context.user.id, file_id, version_id).await?;
    Ok(Json(VersionDto::from(version)))
}

/// Restore an old version by creating a new current version (history preserved).
#[utoipa::path(
    post,
    path = "/api/v1/files/{file_id}/versions/{version_id}/restore",
    tag = "versions",
    operation_id = "restoreFileVersion",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("version_id" = Uuid, Path, description = "Version ID to restore")
    ),
    responses(
        (status = 200, description = "Updated file metadata with new current version", body = FileDto),
        (status = 403, description = "Editor permission required", body = ErrorResponse),
        (status = 404, description = "File or version not found", body = ErrorResponse),
        (status = 409, description = "Quota exceeded or conflict", body = ErrorResponse)
    )
)]
pub async fn restore_file_version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((file_id, version_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<FileDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let (file, _) = version::restore_version(
        db,
        context.user.id,
        file_id,
        version_id,
        state.config().upload.default_space_quota_bytes,
    )
    .await?;
    Ok(Json(FileDto::from(file)))
}

/// Delete a historical version. The current version cannot be deleted.
#[utoipa::path(
    delete,
    path = "/api/v1/files/{file_id}/versions/{version_id}",
    tag = "versions",
    operation_id = "deleteFileVersion",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("version_id" = Uuid, Path, description = "Version ID")
    ),
    responses(
        (status = 204, description = "Version deleted"),
        (status = 409, description = "Current or pinned version cannot be deleted", body = ErrorResponse),
        (status = 404, description = "File or version not found", body = ErrorResponse)
    )
)]
pub async fn delete_file_version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((file_id, version_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    version::delete_version(
        db,
        context.user.id,
        file_id,
        version_id,
        state.config().upload.default_space_quota_bytes,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Download bytes of a historical version (proxy stream).
#[utoipa::path(
    get,
    path = "/api/v1/files/{file_id}/versions/{version_id}/download",
    tag = "versions",
    operation_id = "downloadFileVersion",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("version_id" = Uuid, Path, description = "Version ID")
    ),
    responses(
        (status = 200, description = "Version content stream", body = String, content_type = "application/octet-stream"),
        (status = 404, description = "File or version content not found", body = ErrorResponse)
    )
)]
pub async fn download_file_version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((file_id, version_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let target = version::version_download_with_deduper(
        db,
        context.user.id,
        file_id,
        version_id,
        Some(state.access_audit_deduper()),
    )
    .await?;
    let content_type = target
        .version
        .content_type
        .clone()
        .unwrap_or_else(|| "application/octet-stream".to_owned());
    let filename = target.file.name.clone();
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(
            header::CONTENT_LENGTH,
            target.version.size_bytes.to_string(),
        )
        .header(header::CONTENT_DISPOSITION, content_disposition(&filename))
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(checksum) = target.version.checksum_value.as_deref() {
        builder = builder.header(header::ETAG, format!("\"version-{checksum}\""));
    }
    let body = match target.object_key {
        None => Body::empty(),
        Some(key) => {
            let storage = state
                .storage()
                .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
            if target.bucket != storage.bucket() {
                return Err(ApiError::internal(
                    "version content is stored in a different bucket",
                ));
            }
            let stream =
                storage
                    .get_object_stream(&key, None)
                    .await
                    .map_err(|error| match error {
                        cloudfile_storage::StorageError::NotFound(_) => {
                            ApiError::not_found("version content not found")
                        }
                        cloudfile_storage::StorageError::InvalidConfig(message) => {
                            tracing::error!(error = %message, "storage configuration is invalid");
                            ApiError::internal("storage is not configured correctly")
                        }
                        _ => ApiError::bad_gateway("object storage request failed"),
                    })?;
            if i64::try_from(stream.content_length).unwrap_or(-1) != target.version.size_bytes {
                return Err(ApiError::bad_gateway(
                    "object storage returned an unexpected content length",
                ));
            }
            stream_body(stream)
        }
    };
    builder
        .body(body)
        .map_err(|_| ApiError::internal("failed to build version download response"))
}
