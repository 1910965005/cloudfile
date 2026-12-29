use std::collections::{HashMap, HashSet};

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
    authz::GrantEffect,
    comments, favorites,
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
        tags::NodeTagsDto,
    },
    metadata::{self, DirectoryEntry, File, Folder, GranteeType},
    spaces::SpaceRole,
    state::AppState,
    tags::{self, NodeTags},
    trash,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<NodeTagsDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_count: Option<i64>,
}

impl From<Folder> for FolderDto {
    fn from(folder: Folder) -> Self {
        Self {
            id: folder.id,
            tenant_id: folder.tenant_id,
            space_id: folder.space_id,
            parent_id: folder.parent_id,
            name: folder.name,
            created_by: folder.created_by,
            created_at: folder.created_at,
            updated_at: folder.updated_at,
            tags: None,
            favorite: None,
            comment_count: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    // Retained version count; populated by the single-file detail endpoint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<NodeTagsDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_count: Option<i64>,
}

impl From<File> for FileDto {
    fn from(file: File) -> Self {
        Self {
            id: file.id,
            tenant_id: file.tenant_id,
            space_id: file.space_id,
            parent_id: file.parent_id,
            name: file.name,
            size_bytes: file.size_bytes,
            content_type: file.content_type,
            blob_id: file.blob_id,
            created_by: file.created_by,
            created_at: file.created_at,
            updated_at: file.updated_at,
            version_count: None,
            tags: None,
            favorite: None,
            comment_count: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntryDto {
    pub id: Uuid,
    pub kind: String,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<NodeTagsDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_count: Option<i64>,
}

impl From<DirectoryEntry> for EntryDto {
    fn from(entry: DirectoryEntry) -> Self {
        match entry {
            DirectoryEntry::Folder(folder) => Self {
                id: folder.id,
                kind: "folder".to_owned(),
                space_id: folder.space_id,
                parent_id: folder.parent_id,
                name: folder.name,
                size_bytes: None,
                content_type: None,
                created_by: folder.created_by,
                created_at: folder.created_at,
                updated_at: folder.updated_at,
                tags: None,
                favorite: None,
                comment_count: None,
            },
            DirectoryEntry::File(file) => Self {
                id: file.id,
                kind: "file".to_owned(),
                space_id: file.space_id,
                parent_id: file.parent_id,
                name: file.name,
                size_bytes: Some(file.size_bytes),
                content_type: file.content_type,
                created_by: file.created_by,
                created_at: file.created_at,
                updated_at: file.updated_at,
                tags: None,
                favorite: None,
                comment_count: None,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFolderRequest {
    pub parent_id: Option<Uuid>,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateFileRequest {
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub content_type: Option<String>,
    pub size_bytes: i64,
    pub blob_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RenameRequest {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MoveRequest {
    pub parent_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SetGrantRequest {
    pub permission: String,
    pub effect: Option<String>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

fn grantee_from_parts(grantee_type: &str) -> Result<GranteeType, ApiError> {
    match grantee_type {
        "user" => Ok(GranteeType::User),
        "team" => Ok(GranteeType::Team),
        _ => Err(ApiError::bad_request("grantee type must be user or team")),
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct IncludeFields {
    tags: bool,
    favorite: bool,
    comment_count: bool,
}

impl IncludeFields {
    fn any(self) -> bool {
        self.tags || self.favorite || self.comment_count
    }
}

fn parse_include(raw: Option<&str>) -> Result<IncludeFields, ApiError> {
    let mut fields = IncludeFields::default();
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(fields);
    };
    for item in raw.split(',') {
        match item.trim() {
            "" => {}
            "tags" => fields.tags = true,
            "favorite" => fields.favorite = true,
            "commentCount" => fields.comment_count = true,
            other => {
                return Err(ApiError::bad_request(format!(
                    "unsupported include field '{other}'; expected tags, favorite, commentCount"
                )));
            }
        }
    }
    Ok(fields)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct IncludeQuery {
    pub include: Option<String>,
}

fn include_db_error(error: sqlx::Error) -> ApiError {
    tracing::error!(error = %error, "node include aggregation query failed");
    ApiError::internal("internal server error")
}

#[derive(Default)]
struct NodeExtras {
    favorite: HashSet<Uuid>,
    tags: HashMap<Uuid, NodeTags>,
    comment_counts: HashMap<Uuid, i64>,
}

async fn load_node_extras(
    db: &sqlx::PgPool,
    actor_id: Uuid,
    tenant_id: Uuid,
    node_ids: &[Uuid],
    include: IncludeFields,
) -> Result<NodeExtras, ApiError> {
    if !include.any() || node_ids.is_empty() {
        return Ok(NodeExtras::default());
    }
    let mut conn = db.acquire().await.map_err(include_db_error)?;
    let favorite = if include.favorite {
        favorites::favorite_node_ids_conn(&mut conn, actor_id, tenant_id, node_ids)
            .await
            .map_err(include_db_error)?
    } else {
        HashSet::new()
    };
    let tags = if include.tags {
        tags::visible_tags_for_nodes_conn(&mut conn, actor_id, tenant_id, node_ids)
            .await
            .map_err(include_db_error)?
    } else {
        HashMap::new()
    };
    let comment_counts = if include.comment_count {
        comments::comment_counts_for_nodes_conn(&mut conn, tenant_id, node_ids)
            .await
            .map_err(include_db_error)?
    } else {
        HashMap::new()
    };
    Ok(NodeExtras {
        favorite,
        tags,
        comment_counts,
    })
}

fn apply_file_extras(dto: &mut FileDto, extras: &NodeExtras, include: IncludeFields) {
    if include.tags {
        dto.tags = Some(NodeTagsDto::from(
            extras.tags.get(&dto.id).cloned().unwrap_or_default(),
        ));
    }
    if include.favorite {
        dto.favorite = Some(extras.favorite.contains(&dto.id));
    }
    if include.comment_count {
        dto.comment_count = Some(*extras.comment_counts.get(&dto.id).unwrap_or(&0));
    }
}

fn apply_folder_extras(dto: &mut FolderDto, extras: &NodeExtras, include: IncludeFields) {
    if include.tags {
        dto.tags = Some(NodeTagsDto::from(
            extras.tags.get(&dto.id).cloned().unwrap_or_default(),
        ));
    }
    if include.favorite {
        dto.favorite = Some(extras.favorite.contains(&dto.id));
    }
    if include.comment_count {
        dto.comment_count = Some(*extras.comment_counts.get(&dto.id).unwrap_or(&0));
    }
}

fn apply_entry_extras(dto: &mut EntryDto, extras: &NodeExtras, include: IncludeFields) {
    if include.tags {
        dto.tags = Some(NodeTagsDto::from(
            extras.tags.get(&dto.id).cloned().unwrap_or_default(),
        ));
    }
    if include.favorite {
        dto.favorite = Some(extras.favorite.contains(&dto.id));
    }
    if include.comment_count {
        dto.comment_count = Some(*extras.comment_counts.get(&dto.id).unwrap_or(&0));
    }
}

/// List the root or a folder's entries in a space.
#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}/entries",
    tag = "metadata",
    operation_id = "listSpaceEntries",
    params(
        ("space_id" = Uuid, Path, description = "Space ID"),
        ("parent_id" = Option<Uuid>, Query, description = "Folder ID; omit for space root"),
        ("include" = Option<String>, Query, description = "Comma-separated: tags, favorite, commentCount")
    ),
    responses(
        (status = 200, description = "Directory entries", body = Vec<EntryDto>),
        (status = 404, description = "Space or folder not found", body = ErrorResponse)
    )
)]
pub async fn list_space_entries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Query(query): Query<ParentQuery>,
) -> Result<Json<Vec<EntryDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let include = parse_include(query.include.as_deref())?;
    let entries =
        metadata::list_space_entries(db, context.user.id, space_id, query.parent_id).await?;
    let mut dtos: Vec<EntryDto> = entries.into_iter().map(EntryDto::from).collect();
    if include.any() {
        let ids: Vec<Uuid> = dtos.iter().map(|dto| dto.id).collect();
        let extras =
            load_node_extras(db, context.user.id, context.user.tenant_id, &ids, include).await?;
        for dto in &mut dtos {
            apply_entry_extras(dto, &extras, include);
        }
    }
    Ok(Json(dtos))
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ParentQuery {
    pub parent_id: Option<Uuid>,
    pub include: Option<String>,
}

/// Create a folder in the space root or under an existing folder.
#[utoipa::path(
    post,
    path = "/api/v1/spaces/{space_id}/folders",
    tag = "metadata",
    operation_id = "createFolder",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    request_body = CreateFolderRequest,
    responses(
        (status = 201, description = "Folder created", body = FolderDto),
        (status = 409, description = "Name already exists", body = ErrorResponse)
    )
)]
pub async fn create_folder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Json(request): Json<CreateFolderRequest>,
) -> Result<(StatusCode, Json<FolderDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let folder = metadata::create_folder(
        db,
        context.user.id,
        space_id,
        request.parent_id,
        &request.name,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(FolderDto::from(folder))))
}

/// Register file metadata. Non-empty files must reference a committed blob.
#[utoipa::path(
    post,
    path = "/api/v1/spaces/{space_id}/files",
    tag = "metadata",
    operation_id = "createFile",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    request_body = CreateFileRequest,
    responses(
        (status = 201, description = "File metadata created", body = FileDto),
        (status = 409, description = "Name already exists", body = ErrorResponse)
    )
)]
pub async fn create_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Json(request): Json<CreateFileRequest>,
) -> Result<(StatusCode, Json<FileDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let file = metadata::create_file(
        db,
        context.user.id,
        space_id,
        request.parent_id,
        &request.name,
        request.content_type.as_deref(),
        request.size_bytes,
        request.blob_id,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(FileDto::from(file))))
}

/// Fetch a folder, including via an inherited node grant.
#[utoipa::path(
    get,
    path = "/api/v1/folders/{folder_id}",
    tag = "metadata",
    operation_id = "getFolder",
    params(
        ("folder_id" = Uuid, Path, description = "Folder ID"),
        ("include" = Option<String>, Query, description = "Comma-separated: tags, favorite, commentCount")
    ),
    responses(
        (status = 200, description = "Folder metadata", body = FolderDto),
        (status = 404, description = "Folder not found", body = ErrorResponse)
    )
)]
pub async fn get_folder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(folder_id): Path<Uuid>,
    Query(query): Query<IncludeQuery>,
) -> Result<Json<FolderDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let include = parse_include(query.include.as_deref())?;
    let folder = metadata::get_folder(db, context.user.id, folder_id).await?;
    let mut dto = FolderDto::from(folder);
    if include.any() {
        let extras = load_node_extras(
            db,
            context.user.id,
            context.user.tenant_id,
            &[dto.id],
            include,
        )
        .await?;
        apply_folder_extras(&mut dto, &extras, include);
    }
    Ok(Json(dto))
}

/// List a folder's entries, including when access comes from a node grant.
#[utoipa::path(
    get,
    path = "/api/v1/folders/{folder_id}/entries",
    tag = "metadata",
    operation_id = "listFolderEntries",
    params(
        ("folder_id" = Uuid, Path, description = "Folder ID"),
        ("include" = Option<String>, Query, description = "Comma-separated: tags, favorite, commentCount")
    ),
    responses(
        (status = 200, description = "Directory entries", body = Vec<EntryDto>),
        (status = 404, description = "Folder not found", body = ErrorResponse)
    )
)]
pub async fn list_folder_entries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(folder_id): Path<Uuid>,
    Query(query): Query<IncludeQuery>,
) -> Result<Json<Vec<EntryDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let include = parse_include(query.include.as_deref())?;
    let entries = metadata::list_folder_entries(db, context.user.id, folder_id).await?;
    let mut dtos: Vec<EntryDto> = entries.into_iter().map(EntryDto::from).collect();
    if include.any() {
        let ids: Vec<Uuid> = dtos.iter().map(|dto| dto.id).collect();
        let extras =
            load_node_extras(db, context.user.id, context.user.tenant_id, &ids, include).await?;
        for dto in &mut dtos {
            apply_entry_extras(dto, &extras, include);
        }
    }
    Ok(Json(dtos))
}

/// Return the accessible folder path (breadcrumb). Stops at a shared-root
/// boundary for node grants without exposing inaccessible ancestors.
#[utoipa::path(
    get,
    path = "/api/v1/folders/{folder_id}/path",
    tag = "metadata",
    operation_id = "getFolderPath",
    params(("folder_id" = Uuid, Path, description = "Folder ID")),
    responses(
        (status = 200, description = "Accessible folder chain from root/shared root", body = Vec<FolderDto>),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Folder not found", body = ErrorResponse)
    )
)]
pub async fn get_folder_path(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(folder_id): Path<Uuid>,
) -> Result<Json<Vec<FolderDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let path = metadata::folder_path(db, context.user.id, folder_id).await?;
    Ok(Json(path.into_iter().map(FolderDto::from).collect()))
}

/// Rename a folder.
#[utoipa::path(
    patch,
    path = "/api/v1/folders/{folder_id}",
    tag = "metadata",
    operation_id = "renameFolder",
    params(("folder_id" = Uuid, Path, description = "Folder ID")),
    request_body = RenameRequest,
    responses(
        (status = 200, description = "Folder renamed", body = FolderDto),
        (status = 409, description = "Name already exists", body = ErrorResponse)
    )
)]
pub async fn rename_folder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(folder_id): Path<Uuid>,
    Json(request): Json<RenameRequest>,
) -> Result<Json<FolderDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let folder = metadata::rename_folder(db, context.user.id, folder_id, &request.name).await?;
    Ok(Json(FolderDto::from(folder)))
}

/// Move a folder within its current space.
#[utoipa::path(
    post,
    path = "/api/v1/folders/{folder_id}/move",
    tag = "metadata",
    operation_id = "moveFolder",
    params(("folder_id" = Uuid, Path, description = "Folder ID")),
    request_body = MoveRequest,
    responses(
        (status = 200, description = "Folder moved", body = FolderDto),
        (status = 400, description = "Cycle or invalid target", body = ErrorResponse)
    )
)]
pub async fn move_folder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(folder_id): Path<Uuid>,
    Json(request): Json<MoveRequest>,
) -> Result<Json<FolderDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let folder = metadata::move_folder(db, context.user.id, folder_id, request.parent_id).await?;
    Ok(Json(FolderDto::from(folder)))
}

/// Move a folder subtree into the recycle bin.
#[utoipa::path(
    delete,
    path = "/api/v1/folders/{folder_id}",
    tag = "metadata",
    operation_id = "deleteFolder",
    params(("folder_id" = Uuid, Path, description = "Folder ID")),
    responses(
        (status = 204, description = "Folder deleted"),
        (status = 409, description = "Folder is not empty", body = ErrorResponse)
    )
)]
pub async fn delete_folder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(folder_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    trash::trash_folder(db, context.user.id, folder_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Fetch file metadata.
#[utoipa::path(
    get,
    path = "/api/v1/files/{file_id}",
    tag = "metadata",
    operation_id = "getFile",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("include" = Option<String>, Query, description = "Comma-separated: tags, favorite, commentCount")
    ),
    responses(
        (status = 200, description = "File metadata", body = FileDto),
        (status = 404, description = "File not found", body = ErrorResponse)
    )
)]
pub async fn get_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
    Query(query): Query<IncludeQuery>,
) -> Result<Json<FileDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let include = parse_include(query.include.as_deref())?;
    let file = metadata::get_file(db, context.user.id, file_id).await?;
    let version_count = crate::version::count_versions(db, file.id)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "file version count failed");
            ApiError::internal("internal server error")
        })?;
    let mut dto = FileDto::from(file);
    dto.version_count = Some(version_count);
    if include.any() {
        let extras = load_node_extras(
            db,
            context.user.id,
            context.user.tenant_id,
            &[dto.id],
            include,
        )
        .await?;
        apply_file_extras(&mut dto, &extras, include);
    }
    Ok(Json(dto))
}

/// Rename a file.
#[utoipa::path(
    patch,
    path = "/api/v1/files/{file_id}",
    tag = "metadata",
    operation_id = "renameFile",
    params(("file_id" = Uuid, Path, description = "File ID")),
    request_body = RenameRequest,
    responses(
        (status = 200, description = "File renamed", body = FileDto),
        (status = 409, description = "Name already exists", body = ErrorResponse)
    )
)]
pub async fn rename_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
    Json(request): Json<RenameRequest>,
) -> Result<Json<FileDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let file = metadata::rename_file(db, context.user.id, file_id, &request.name).await?;
    Ok(Json(FileDto::from(file)))
}

/// Move a file within its current space.
#[utoipa::path(
    post,
    path = "/api/v1/files/{file_id}/move",
    tag = "metadata",
    operation_id = "moveFile",
    params(("file_id" = Uuid, Path, description = "File ID")),
    request_body = MoveRequest,
    responses(
        (status = 200, description = "File moved", body = FileDto),
        (status = 409, description = "Name already exists", body = ErrorResponse)
    )
)]
pub async fn move_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
    Json(request): Json<MoveRequest>,
) -> Result<Json<FileDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let file = metadata::move_file(db, context.user.id, file_id, request.parent_id).await?;
    Ok(Json(FileDto::from(file)))
}

/// Move a file into the recycle bin.
#[utoipa::path(
    delete,
    path = "/api/v1/files/{file_id}",
    tag = "metadata",
    operation_id = "deleteFile",
    params(("file_id" = Uuid, Path, description = "File ID")),
    responses(
        (status = 204, description = "File deleted"),
        (status = 404, description = "File not found", body = ErrorResponse)
    )
)]
pub async fn delete_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    trash::trash_file(db, context.user.id, file_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Grant or replace viewer/editor/admin access on a node.
#[utoipa::path(
    put,
    path = "/api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}",
    tag = "metadata",
    operation_id = "setNodeGrant",
    params(
        ("node_id" = Uuid, Path, description = "Node ID"),
        ("grantee_type" = String, Path, description = "user or team"),
        ("grantee_id" = Uuid, Path, description = "User or team ID")
    ),
    request_body = SetGrantRequest,
    responses(
        (status = 204, description = "Grant applied"),
        (status = 400, description = "Invalid permission or owner grant", body = ErrorResponse)
    )
)]
pub async fn set_grant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_id, grantee_type, grantee_id)): Path<(Uuid, String, Uuid)>,
    Json(request): Json<SetGrantRequest>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let node = metadata::resolve_node_ref(db, node_id).await?;
    let grantee = grantee_from_parts(&grantee_type)?;
    let permission = SpaceRole::parse(&request.permission)
        .ok_or_else(|| ApiError::bad_request("permission must be viewer, editor or admin"))?;
    let effect = match request
        .effect
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None => GrantEffect::Allow,
        Some(value) => GrantEffect::parse(value)
            .ok_or_else(|| ApiError::bad_request("effect must be allow or deny"))?,
    };
    metadata::set_grant_with_options(
        db,
        context.user.id,
        node,
        grantee,
        grantee_id,
        permission,
        effect,
        request.expires_at,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Remove an explicit grant from a node.
#[utoipa::path(
    delete,
    path = "/api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}",
    tag = "metadata",
    operation_id = "removeNodeGrant",
    params(
        ("node_id" = Uuid, Path, description = "Node ID"),
        ("grantee_type" = String, Path, description = "user or team"),
        ("grantee_id" = Uuid, Path, description = "User or team ID")
    ),
    responses(
        (status = 204, description = "Grant removed"),
        (status = 404, description = "Grant not found", body = ErrorResponse)
    )
)]
pub async fn remove_grant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((node_id, grantee_type, grantee_id)): Path<(Uuid, String, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let node = metadata::resolve_node_ref(db, node_id).await?;
    let grantee = grantee_from_parts(&grantee_type)?;
    metadata::remove_grant(db, context.user.id, node, grantee, grantee_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResolveFolderPathQuery {
    pub path: String,
}

/// Resolve a slash-separated folder path in a space (quick location jump).
#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}/folders/resolve",
    tag = "metadata",
    operation_id = "resolveFolderPath",
    params(
        ("space_id" = Uuid, Path, description = "Space ID"),
        ("path" = String, Query, description = "Folder path such as /a/c/dd")
    ),
    responses(
        (status = 200, description = "Resolved folder", body = FolderDto),
        (status = 400, description = "Invalid path", body = ErrorResponse),
        (status = 404, description = "Folder not found or inaccessible", body = ErrorResponse)
    )
)]
pub async fn resolve_folder_path(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Query(query): Query<ResolveFolderPathQuery>,
) -> Result<Json<FolderDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let folder = metadata::resolve_folder_path(db, context.user.id, space_id, &query.path).await?;
    Ok(Json(FolderDto::from(folder)))
}
