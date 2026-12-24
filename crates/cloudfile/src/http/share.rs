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
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    share::{self, PublicShare, PublicShareEntry, PublicShareFile, ShareError, ShareLink},
    state::AppState,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateShareLinkRequest {
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShareLinkDto {
    pub id: Uuid,
    pub node_type: String,
    pub node_id: Uuid,
    pub token_prefix: String,
    pub permission: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_accessed_at: Option<DateTime<Utc>>,
}

impl From<ShareLink> for ShareLinkDto {
    fn from(link: ShareLink) -> Self {
        Self {
            id: link.id,
            node_type: link.node_type,
            node_id: link.node_id,
            token_prefix: link.token_prefix,
            permission: link.permission,
            expires_at: link.expires_at,
            revoked_at: link.revoked_at,
            created_at: link.created_at,
            last_accessed_at: link.last_accessed_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedShareLinkResponse {
    /// Plaintext share token; shown only once at creation.
    pub token: String,
    pub link: ShareLinkDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicShareDto {
    pub node_type: String,
    pub node_id: Uuid,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl From<PublicShare> for PublicShareDto {
    fn from(value: PublicShare) -> Self {
        Self {
            node_type: value.node_type,
            node_id: value.node_id,
            name: value.name,
            size_bytes: value.size_bytes,
            content_type: value.content_type,
            updated_at: value.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicShareEntryDto {
    pub id: Uuid,
    pub node_type: String,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl From<PublicShareEntry> for PublicShareEntryDto {
    fn from(value: PublicShareEntry) -> Self {
        Self {
            id: value.id,
            node_type: value.node_type,
            name: value.name,
            size_bytes: value.size_bytes,
            content_type: value.content_type,
            updated_at: value.updated_at,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicEntriesQuery {
    pub parent_id: Option<Uuid>,
}

/// Create a read-only public share link for an active file or folder.
#[utoipa::path(
    post,
    path = "/api/v1/nodes/{node_type}/{node_id}/share-links",
    tag = "shares",
    operation_id = "createShareLink",
    params(
        ("node_type" = String, Path, description = "Node type: file or folder"),
        ("node_id" = Uuid, Path, description = "Node ID")
    ),
    request_body = CreateShareLinkRequest,
    responses(
        (status = 201, description = "Share link created", body = CreatedShareLinkResponse),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn create_share_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_type, node_id)): Path<(String, Uuid)>,
    Json(request): Json<CreateShareLinkRequest>,
) -> Result<(StatusCode, Json<CreatedShareLinkResponse>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let (link, token) =
        share::create_share_link(db, context.user.id, &node_type, node_id, request.expires_at)
            .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedShareLinkResponse {
            token,
            link: ShareLinkDto::from(link),
        }),
    ))
}

/// List active share links for a node.
#[utoipa::path(
    get,
    path = "/api/v1/nodes/{node_type}/{node_id}/share-links",
    tag = "shares",
    operation_id = "listShareLinks",
    params(
        ("node_type" = String, Path, description = "Node type: file or folder"),
        ("node_id" = Uuid, Path, description = "Node ID")
    ),
    responses(
        (status = 200, description = "Active share links", body = Vec<ShareLinkDto>),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn list_share_links(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_type, node_id)): Path<(String, Uuid)>,
) -> Result<Json<Vec<ShareLinkDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let links = share::list_share_links(db, context.user.id, &node_type, node_id).await?;
    Ok(Json(links.into_iter().map(ShareLinkDto::from).collect()))
}

/// Revoke a share link.
#[utoipa::path(
    delete,
    path = "/api/v1/share-links/{link_id}",
    tag = "shares",
    operation_id = "revokeShareLink",
    params(("link_id" = Uuid, Path, description = "Share link ID")),
    responses(
        (status = 204, description = "Share link revoked"),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Share link not found", body = ErrorResponse)
    )
)]
pub async fn revoke_share_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(link_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    share::revoke_share_link(db, context.user.id, link_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Resolve public share metadata. No authentication; token is capability.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}",
    tag = "shares",
    operation_id = "getPublicShare",
    params(("token" = String, Path, description = "Share token")),
    responses(
        (status = 200, description = "Shared node metadata", body = PublicShareDto),
        (status = 404, description = "Share not found, expired or revoked", body = ErrorResponse)
    )
)]
pub async fn get_public_share(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<PublicShareDto>, ApiError> {
    let db = database(&state)?;
    let share = share::resolve_public_share(db, &token).await?;
    Ok(Json(PublicShareDto::from(share)))
}

/// List one level of a shared folder. No authentication.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/entries",
    tag = "shares",
    operation_id = "listPublicShareEntries",
    params(
        ("token" = String, Path, description = "Share token"),
        ("parentId" = Option<Uuid>, Query, description = "Folder ID under the shared root")
    ),
    responses(
        (status = 200, description = "Entries in shared folder", body = Vec<PublicShareEntryDto>),
        (status = 404, description = "Share or folder not found", body = ErrorResponse)
    )
)]
pub async fn list_public_share_entries(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Query(query): Query<PublicEntriesQuery>,
) -> Result<Json<Vec<PublicShareEntryDto>>, ApiError> {
    let db = database(&state)?;
    let entries = share::list_public_folder_entries(db, &token, query.parent_id).await?;
    Ok(Json(
        entries.into_iter().map(PublicShareEntryDto::from).collect(),
    ))
}

/// Download content of a file share. No authentication; token is capability.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/content",
    tag = "shares",
    operation_id = "getPublicShareContent",
    params(("token" = String, Path, description = "Share token")),
    responses(
        (status = 200, description = "Shared file content stream", body = String, content_type = "application/octet-stream"),
        (status = 404, description = "Share or file not found", body = ErrorResponse)
    )
)]
pub async fn get_public_share_content(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let file = share::public_file_share(db, &token).await?;
    shared_file_response(&state, file).await
}

/// Download a file within a shared folder. No authentication.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/entries/{file_id}/content",
    tag = "shares",
    operation_id = "getPublicSharedFileContent",
    params(
        ("token" = String, Path, description = "Share token"),
        ("file_id" = Uuid, Path, description = "File ID inside the shared folder")
    ),
    responses(
        (status = 200, description = "Shared file content stream", body = String, content_type = "application/octet-stream"),
        (status = 404, description = "Share or file not found", body = ErrorResponse)
    )
)]
pub async fn get_public_shared_file_content(
    State(state): State<AppState>,
    Path((token, file_id)): Path<(String, Uuid)>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let file = share::public_folder_file_share(db, &token, file_id).await?;
    shared_file_response(&state, file).await
}

async fn shared_file_response(
    state: &AppState,
    file: PublicShareFile,
) -> Result<Response, ApiError> {
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    if file.bucket != storage.bucket() {
        return Err(ApiError::internal(
            "shared file is stored in a different bucket",
        ));
    }
    let builder = Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            file.content_type
                .unwrap_or_else(|| "application/octet-stream".to_owned()),
        )
        .header(header::CONTENT_LENGTH, file.size_bytes.to_string())
        .header(header::CONTENT_DISPOSITION, content_disposition(&file.name))
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    let body = match file.object_key {
        None => Body::empty(),
        Some(key) => {
            let stream =
                storage
                    .get_object_stream(&key, None)
                    .await
                    .map_err(|error| match error {
                        cloudfile_storage::StorageError::NotFound(_) => {
                            ApiError::not_found("file content not found")
                        }
                        cloudfile_storage::StorageError::InvalidConfig(message) => {
                            tracing::error!(error = %message, "storage configuration is invalid");
                            ApiError::internal("storage is not configured correctly")
                        }
                        _ => ApiError::bad_gateway("object storage request failed"),
                    })?;
            if i64::try_from(stream.content_length).unwrap_or(-1) != file.size_bytes {
                return Err(ApiError::bad_gateway(
                    "object storage returned an unexpected content length",
                ));
            }
            stream_body(stream)
        }
    };
    builder
        .body(body)
        .map_err(|_| ApiError::internal("failed to build shared file response"))
}

#[allow(dead_code)]
fn _share_error_marker(_: ShareError) {}
