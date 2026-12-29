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
    tags::{self, NodeTags, Tag},
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TagDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Option<Uuid>,
    pub owner_user_id: Option<Uuid>,
    pub name: String,
    pub color: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Tag> for TagDto {
    fn from(tag: Tag) -> Self {
        Self {
            id: tag.id,
            tenant_id: tag.tenant_id,
            space_id: tag.space_id,
            owner_user_id: tag.owner_user_id,
            name: tag.name,
            color: tag.color,
            created_by: tag.created_by,
            created_at: tag.created_at,
            updated_at: tag.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeTagsDto {
    pub space: Vec<TagDto>,
    pub personal: Vec<TagDto>,
}

impl From<NodeTags> for NodeTagsDto {
    fn from(tags: NodeTags) -> Self {
        Self {
            space: tags.space.into_iter().map(TagDto::from).collect(),
            personal: tags.personal.into_iter().map(TagDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateTagRequest {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTagRequest {
    pub name: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetNodeTagsRequest {
    pub space_tag_ids: Option<Vec<Uuid>>,
    pub personal_tag_ids: Option<Vec<Uuid>>,
}

#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}/tags",
    tag = "tags",
    operation_id = "listSpaceTags",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    responses(
        (status = 200, description = "Space tag dictionary", body = Vec<TagDto>),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Space not found", body = ErrorResponse)
    )
)]
pub async fn list_space_tags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
) -> Result<Json<Vec<TagDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let tags = tags::list_space_tags(db, context.user.id, space_id).await?;
    Ok(Json(tags.into_iter().map(TagDto::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/spaces/{space_id}/tags",
    tag = "tags",
    operation_id = "createSpaceTag",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    request_body = CreateTagRequest,
    responses(
        (status = 201, description = "Space tag created", body = TagDto),
        (status = 400, description = "Invalid tag", body = ErrorResponse),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 409, description = "Duplicate tag name", body = ErrorResponse)
    )
)]
pub async fn create_space_tag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Json(request): Json<CreateTagRequest>,
) -> Result<(StatusCode, Json<TagDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let tag = tags::create_space_tag(
        db,
        context.user.id,
        space_id,
        &request.name,
        request.color.as_deref(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(TagDto::from(tag))))
}

#[utoipa::path(
    get,
    path = "/api/v1/tags/personal",
    tag = "tags",
    operation_id = "listPersonalTags",
    responses(
        (status = 200, description = "Current user's personal tags", body = Vec<TagDto>)
    )
)]
pub async fn list_personal_tags(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<TagDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let tags = tags::list_personal_tags(db, context.user.id).await?;
    Ok(Json(tags.into_iter().map(TagDto::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/tags/personal",
    tag = "tags",
    operation_id = "createPersonalTag",
    request_body = CreateTagRequest,
    responses(
        (status = 201, description = "Personal tag created", body = TagDto),
        (status = 400, description = "Invalid tag", body = ErrorResponse),
        (status = 409, description = "Duplicate tag name", body = ErrorResponse)
    )
)]
pub async fn create_personal_tag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateTagRequest>,
) -> Result<(StatusCode, Json<TagDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let tag =
        tags::create_personal_tag(db, context.user.id, &request.name, request.color.as_deref())
            .await?;
    Ok((StatusCode::CREATED, Json(TagDto::from(tag))))
}

#[utoipa::path(
    patch,
    path = "/api/v1/tags/{tag_id}",
    tag = "tags",
    operation_id = "updateTag",
    params(("tag_id" = Uuid, Path, description = "Tag ID")),
    request_body = UpdateTagRequest,
    responses(
        (status = 200, description = "Tag updated", body = TagDto),
        (status = 400, description = "Invalid tag", body = ErrorResponse),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Tag not found", body = ErrorResponse),
        (status = 409, description = "Duplicate tag name", body = ErrorResponse)
    )
)]
pub async fn update_tag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(tag_id): Path<Uuid>,
    Json(request): Json<UpdateTagRequest>,
) -> Result<Json<TagDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let color_update = request.color.as_deref().map(|value| {
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    });
    let tag = tags::update_tag(
        db,
        context.user.id,
        tag_id,
        request.name.as_deref(),
        color_update,
    )
    .await?;
    Ok(Json(TagDto::from(tag)))
}

#[utoipa::path(
    delete,
    path = "/api/v1/tags/{tag_id}",
    tag = "tags",
    operation_id = "deleteTag",
    params(("tag_id" = Uuid, Path, description = "Tag ID")),
    responses(
        (status = 204, description = "Tag deleted"),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Tag not found", body = ErrorResponse)
    )
)]
pub async fn delete_tag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(tag_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    tags::delete_tag(db, context.user.id, tag_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/api/v1/nodes/{node_id}/tags",
    tag = "tags",
    operation_id = "getNodeTags",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    responses(
        (status = 200, description = "Node tags visible to the caller", body = NodeTagsDto),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn get_node_tags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<Json<NodeTagsDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let tags = tags::get_node_tags(db, context.user.id, node_id).await?;
    Ok(Json(NodeTagsDto::from(tags)))
}

#[utoipa::path(
    put,
    path = "/api/v1/nodes/{node_id}/tags",
    tag = "tags",
    operation_id = "setNodeTags",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    request_body = SetNodeTagsRequest,
    responses(
        (status = 200, description = "Node tags replaced", body = NodeTagsDto),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Node or tag not found", body = ErrorResponse)
    )
)]
pub async fn set_node_tags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
    Json(request): Json<SetNodeTagsRequest>,
) -> Result<Json<NodeTagsDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let tags = tags::set_node_tags(
        db,
        context.user.id,
        node_id,
        request.space_tag_ids.as_deref(),
        request.personal_tag_ids.as_deref(),
    )
    .await?;
    Ok(Json(NodeTagsDto::from(tags)))
}
