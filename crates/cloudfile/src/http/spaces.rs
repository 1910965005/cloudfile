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
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
    },
    identity,
    spaces::{self, Space, SpaceRole, Team, TeamRole},
    state::AppState,
};

pub const SCOPE_SPACES_READ: &str = "spaces:read";
pub const SCOPE_SPACES_WRITE: &str = "spaces:write";

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpaceDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub description: String,
    pub kind: String,
    pub owner_user_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub role: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<(Space, SpaceRole)> for SpaceDto {
    fn from((space, role): (Space, SpaceRole)) -> Self {
        Self {
            id: space.id,
            tenant_id: space.tenant_id,
            name: space.name,
            description: space.description,
            kind: space.kind,
            owner_user_id: space.owner_user_id,
            team_id: space.team_id,
            role: role.as_str().to_owned(),
            created_at: space.created_at,
            updated_at: space.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeamDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub description: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Team> for TeamDto {
    fn from(team: Team) -> Self {
        Self {
            id: team.id,
            tenant_id: team.tenant_id,
            name: team.name,
            description: team.description,
            created_by: team.created_by,
            created_at: team.created_at,
            updated_at: team.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateTeamRequest {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateTeamSpaceRequest {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SetRoleRequest {
    pub role: String,
}

fn parse_space_role(value: &str) -> Result<SpaceRole, ApiError> {
    SpaceRole::parse(value)
        .ok_or_else(|| ApiError::bad_request("role must be viewer, editor, admin or owner"))
}

fn parse_team_role(value: &str) -> Result<TeamRole, ApiError> {
    TeamRole::parse(value)
        .ok_or_else(|| ApiError::bad_request("role must be member, admin or owner"))
}

/// List spaces the current user belongs to, including their role.
#[utoipa::path(
    get,
    path = "/api/v1/spaces",
    tag = "spaces",
    operation_id = "listSpaces",
    responses(
        (status = 200, description = "Spaces visible to the current user", body = Vec<SpaceDto>),
        (status = 401, description = "Unauthenticated", body = ErrorResponse),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse)
    )
)]
pub async fn list_spaces(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<SpaceDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = spaces::list_spaces(db, context.user.id).await?;
    Ok(Json(rows.into_iter().map(SpaceDto::from).collect()))
}

/// Fetch a single space by ID.
#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}",
    tag = "spaces",
    operation_id = "getSpace",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    responses(
        (status = 200, description = "Space and current role", body = SpaceDto),
        (status = 404, description = "Space not found", body = ErrorResponse)
    )
)]
pub async fn get_space(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
) -> Result<Json<SpaceDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let space = spaces::get_space(db, context.user.id, space_id).await?;
    Ok(Json(SpaceDto::from(space)))
}

/// Create a team; the current user becomes its owner.
#[utoipa::path(
    post,
    path = "/api/v1/teams",
    tag = "spaces",
    operation_id = "createTeam",
    request_body = CreateTeamRequest,
    responses(
        (status = 201, description = "Team created", body = TeamDto),
        (status = 400, description = "Invalid request", body = ErrorResponse)
    )
)]
pub async fn create_team(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateTeamRequest>,
) -> Result<(StatusCode, Json<TeamDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let team = spaces::create_team(
        db,
        context.user.id,
        &request.name,
        request.description.as_deref().unwrap_or(""),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(TeamDto::from(team))))
}

/// Add a member to a team or change their role.
#[utoipa::path(
    put,
    path = "/api/v1/teams/{team_id}/members/{user_id}",
    tag = "spaces",
    operation_id = "setTeamMemberRole",
    params(
        ("team_id" = Uuid, Path, description = "Team ID"),
        ("user_id" = Uuid, Path, description = "Target user ID")
    ),
    request_body = SetRoleRequest,
    responses(
        (status = 204, description = "Team membership updated"),
        (status = 403, description = "Not allowed", body = ErrorResponse),
        (status = 409, description = "Last owner protection", body = ErrorResponse)
    )
)]
pub async fn set_team_member_role(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((team_id, user_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<SetRoleRequest>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let role = parse_team_role(&request.role)?;
    spaces::set_team_member_role(db, context.user.id, team_id, user_id, role).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Remove a member from a team while preserving at least one owner.
#[utoipa::path(
    delete,
    path = "/api/v1/teams/{team_id}/members/{user_id}",
    tag = "spaces",
    operation_id = "removeTeamMember",
    params(
        ("team_id" = Uuid, Path, description = "Team ID"),
        ("user_id" = Uuid, Path, description = "Target user ID")
    ),
    responses(
        (status = 204, description = "Team membership removed"),
        (status = 404, description = "Membership not found", body = ErrorResponse),
        (status = 409, description = "Last owner protection", body = ErrorResponse)
    )
)]
pub async fn remove_team_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((team_id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    spaces::remove_team_member(db, context.user.id, team_id, user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Create a team space; the current user becomes its first owner.
#[utoipa::path(
    post,
    path = "/api/v1/teams/{team_id}/spaces",
    tag = "spaces",
    operation_id = "createTeamSpace",
    params(("team_id" = Uuid, Path, description = "Team ID")),
    request_body = CreateTeamSpaceRequest,
    responses(
        (status = 201, description = "Team space created", body = SpaceDto),
        (status = 403, description = "Team admin required", body = ErrorResponse)
    )
)]
pub async fn create_team_space(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team_id): Path<Uuid>,
    Json(request): Json<CreateTeamSpaceRequest>,
) -> Result<(StatusCode, Json<SpaceDto>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let space = spaces::create_team_space(
        db,
        context.user.id,
        team_id,
        &request.name,
        request.description.as_deref().unwrap_or(""),
    )
    .await?;
    let role = spaces::get_space(db, context.user.id, space.id).await?.1;
    Ok((StatusCode::CREATED, Json(SpaceDto::from((space, role)))))
}

/// Add a member to a team space or change their role.
#[utoipa::path(
    put,
    path = "/api/v1/spaces/{space_id}/members/{user_id}",
    tag = "spaces",
    operation_id = "setSpaceMemberRole",
    params(
        ("space_id" = Uuid, Path, description = "Space ID"),
        ("user_id" = Uuid, Path, description = "Target user ID")
    ),
    request_body = SetRoleRequest,
    responses(
        (status = 204, description = "Space membership updated"),
        (status = 403, description = "Not allowed", body = ErrorResponse),
        (status = 409, description = "Last owner protection", body = ErrorResponse)
    )
)]
pub async fn set_space_member_role(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((space_id, user_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<SetRoleRequest>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let role = parse_space_role(&request.role)?;
    spaces::set_space_member_role(db, context.user.id, space_id, user_id, role).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Remove a member from a team space while preserving at least one owner.
#[utoipa::path(
    delete,
    path = "/api/v1/spaces/{space_id}/members/{user_id}",
    tag = "spaces",
    operation_id = "removeSpaceMember",
    params(
        ("space_id" = Uuid, Path, description = "Space ID"),
        ("user_id" = Uuid, Path, description = "Target user ID")
    ),
    responses(
        (status = 204, description = "Space membership removed"),
        (status = 404, description = "Membership not found", body = ErrorResponse),
        (status = 409, description = "Last owner protection", body = ErrorResponse)
    )
)]
pub async fn remove_space_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((space_id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    spaces::remove_space_member(db, context.user.id, space_id, user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryQuery {
    pub q: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryUserDto {
    pub id: Uuid,
    pub display_name: String,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryTeamDto {
    pub id: Uuid,
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpaceMemberDto {
    pub user_id: Uuid,
    pub display_name: String,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
    pub role: String,
    pub created_at: DateTime<Utc>,
}

/// Search active users in the current tenant for sharing/member pickers.
#[utoipa::path(
    get,
    path = "/api/v1/directory/users",
    tag = "spaces",
    operation_id = "searchDirectoryUsers",
    params(
        ("q" = Option<String>, Query, description = "Display name or email substring"),
        ("limit" = Option<i64>, Query, description = "Page size (1-50, default 20)")
    ),
    responses(
        (status = 200, description = "Matching active users", body = Vec<DirectoryUserDto>),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse)
    )
)]
pub async fn search_directory_users(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<DirectoryQuery>,
) -> Result<Json<Vec<DirectoryUserDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = spaces::search_directory_users(
        db,
        context.user.id,
        query.q.as_deref().unwrap_or(""),
        query.limit.unwrap_or(20),
    )
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| DirectoryUserDto {
                avatar_url: identity::avatar_url(
                    row.id,
                    row.avatar_object_key.is_some(),
                    row.avatar_updated_at,
                ),
                id: row.id,
                display_name: row.display_name,
                email: row.email,
                status_emoji: row.status_emoji,
                status_text: row.status_text,
            })
            .collect(),
    ))
}

/// List teams the current user belongs to, for team grant pickers.
#[utoipa::path(
    get,
    path = "/api/v1/directory/teams",
    tag = "spaces",
    operation_id = "searchDirectoryTeams",
    params(
        ("q" = Option<String>, Query, description = "Team name substring"),
        ("limit" = Option<i64>, Query, description = "Page size (1-50, default 20)")
    ),
    responses(
        (status = 200, description = "Matching teams", body = Vec<DirectoryTeamDto>),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse)
    )
)]
pub async fn search_directory_teams(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<DirectoryQuery>,
) -> Result<Json<Vec<DirectoryTeamDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = spaces::search_directory_teams(
        db,
        context.user.id,
        query.q.as_deref().unwrap_or(""),
        query.limit.unwrap_or(20),
    )
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| DirectoryTeamDto {
                id: row.id,
                name: row.name,
                role: row.role,
            })
            .collect(),
    ))
}

/// List members of a space (visible to any current member).
#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}/members",
    tag = "spaces",
    operation_id = "listSpaceMembers",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    responses(
        (status = 200, description = "Space members", body = Vec<SpaceMemberDto>),
        (status = 404, description = "Space not found or not a member", body = ErrorResponse)
    )
)]
pub async fn list_space_members(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
) -> Result<Json<Vec<SpaceMemberDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = spaces::list_space_members(db, context.user.id, space_id).await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| SpaceMemberDto {
                avatar_url: identity::avatar_url(
                    row.user_id,
                    row.avatar_object_key.is_some(),
                    row.avatar_updated_at,
                ),
                user_id: row.user_id,
                display_name: row.display_name,
                email: row.email,
                status_emoji: row.status_emoji,
                status_text: row.status_text,
                role: row.role,
                created_at: row.created_at,
            })
            .collect(),
    ))
}
