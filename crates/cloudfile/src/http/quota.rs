use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_platform_admin},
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
pub struct UpdateSpaceQuotaRequest {
    pub quota_bytes: i64,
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
