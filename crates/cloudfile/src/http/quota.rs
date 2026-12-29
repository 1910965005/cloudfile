use axum::{
    Json,
    extract::{Path, Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_platform_admin, require_scope},
        spaces::SCOPE_SPACES_READ,
    },
    quota::{self, SpaceQuota},
    state::AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpaceQuotaDto {
    pub space_id: Uuid,
    pub tenant_id: Uuid,
    pub quota_bytes: i64,
    pub used_bytes: i64,
    pub reserved_bytes: i64,
    pub updated_at: DateTime<Utc>,
}

impl From<SpaceQuota> for SpaceQuotaDto {
    fn from(quota: SpaceQuota) -> Self {
        Self {
            space_id: quota.space_id,
            tenant_id: quota.tenant_id,
            quota_bytes: quota.quota_bytes,
            used_bytes: quota.used_bytes,
            reserved_bytes: quota.reserved_bytes,
            updated_at: quota.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersonalStorageDto {
    pub space_id: Uuid,
    pub space_name: String,
    pub quota_bytes: i64,
    pub used_bytes: i64,
    pub reserved_bytes: i64,
    pub remaining_bytes: i64,
    pub file_count: i64,
    pub folder_count: i64,
    pub updated_at: DateTime<Utc>,
}

/// Personal space quota and active item counts for the signed-in user.
#[utoipa::path(
    get,
    path = "/api/v1/auth/me/storage",
    tag = "auth",
    operation_id = "getMyStorage",
    responses(
        (status = 200, description = "Personal space storage usage", body = PersonalStorageDto),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse),
        (status = 404, description = "Personal space not found", body = ErrorResponse)
    )
)]
pub async fn get_my_storage(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<PersonalStorageDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let storage = quota::personal_storage(
        db,
        context.user.id,
        state.upload_settings().default_space_quota_bytes,
    )
    .await?;
    Ok(Json(PersonalStorageDto {
        space_id: storage.space_id,
        space_name: storage.space_name,
        quota_bytes: storage.quota.quota_bytes,
        used_bytes: storage.quota.used_bytes,
        reserved_bytes: storage.quota.reserved_bytes,
        remaining_bytes: (storage.quota.quota_bytes
            - storage.quota.used_bytes
            - storage.quota.reserved_bytes)
            .max(0),
        file_count: storage.file_count,
        folder_count: storage.folder_count,
        updated_at: storage.quota.updated_at,
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSpaceQuotaRequest {
    pub quota_bytes: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminSpaceListQuery {
    /// Substring filter on space name.
    pub q: Option<String>,
    /// Maximum rows to return (1-200, default 50).
    pub limit: Option<i64>,
    /// Offset for admin listing pagination (default 0).
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminSpaceQuotaDto {
    pub space_id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub kind: String,
    pub owner_user_id: Option<Uuid>,
    pub quota_bytes: i64,
    pub used_bytes: i64,
    pub reserved_bytes: i64,
    pub updated_at: DateTime<Utc>,
}

impl From<quota::AdminSpaceQuota> for AdminSpaceQuotaDto {
    fn from(item: quota::AdminSpaceQuota) -> Self {
        Self {
            space_id: item.space_id,
            tenant_id: item.tenant_id,
            name: item.name,
            kind: item.kind,
            owner_user_id: item.owner_user_id,
            quota_bytes: item.quota.quota_bytes,
            used_bytes: item.quota.used_bytes,
            reserved_bytes: item.quota.reserved_bytes,
            updated_at: item.quota.updated_at,
        }
    }
}

/// List spaces with quota usage for the admin quota management UI.
#[utoipa::path(
    get,
    path = "/api/v1/admin/spaces",
    tag = "admin",
    operation_id = "listAdminSpaces",
    params(
        ("q" = Option<String>, Query, description = "Space name substring filter"),
        ("limit" = Option<i64>, Query, description = "Page size (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Pagination offset (default 0)")
    ),
    responses(
        (status = 200, description = "Spaces with quota usage", body = Vec<AdminSpaceQuotaDto>),
        (status = 400, description = "Invalid pagination parameters", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse)
    )
)]
pub async fn list_admin_spaces(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminSpaceListQuery>,
) -> Result<Json<Vec<AdminSpaceQuotaDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::bad_request("limit must be between 1 and 200"));
    }
    if !(0..=1_000_000).contains(&offset) {
        return Err(ApiError::bad_request(
            "offset must be between 0 and 1000000",
        ));
    }
    let rows = quota::list_admin_space_quotas(
        db,
        state.upload_settings().default_space_quota_bytes,
        query.q.as_deref(),
        limit,
        offset,
    )
    .await?;
    Ok(Json(
        rows.into_iter().map(AdminSpaceQuotaDto::from).collect(),
    ))
}

/// Read a space quota ledger row, lazily initializing it from current usage
/// when the space has never uploaded anything.
#[utoipa::path(
    get,
    path = "/api/v1/admin/spaces/{space_id}/quota",
    tag = "admin",
    operation_id = "getSpaceQuota",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    responses(
        (status = 200, description = "Space quota and usage", body = SpaceQuotaDto),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Space not found", body = ErrorResponse)
    )
)]
pub async fn get_space_quota(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
) -> Result<Json<SpaceQuotaDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    let quota = quota::ensure_space_quota(
        db,
        space_id,
        state.upload_settings().default_space_quota_bytes,
    )
    .await?;
    Ok(Json(SpaceQuotaDto::from(quota)))
}

/// Adjust the configured quota for a space and record an audit entry.
#[utoipa::path(
    put,
    path = "/api/v1/admin/spaces/{space_id}/quota",
    tag = "admin",
    operation_id = "updateSpaceQuota",
    params(("space_id" = Uuid, Path, description = "Space ID")),
    request_body = UpdateSpaceQuotaRequest,
    responses(
        (status = 200, description = "Updated space quota", body = SpaceQuotaDto),
        (status = 400, description = "Invalid quota value", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Space not found", body = ErrorResponse)
    )
)]
pub async fn update_space_quota(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Json(request): Json<UpdateSpaceQuotaRequest>,
) -> Result<Json<SpaceQuotaDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_platform_admin(&context)?;
    let quota = quota::update_space_quota(
        db,
        context.user.id,
        space_id,
        request.quota_bytes,
        state.upload_settings().default_space_quota_bytes,
    )
    .await?;
    state.metrics().record_quota_update();
    Ok(Json(SpaceQuotaDto::from(quota)))
}
