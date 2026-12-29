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
    authz::{GrantEffect, Permission},
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::SCOPE_SPACES_READ,
    },
    metadata::{self, BulkGrantEntry, BulkGrantRemoval, GranteeType},
    spaces::SpaceRole,
    state::AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveGrantDto {
    pub id: Uuid,
    pub node_id: Uuid,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub permission: String,
    pub effect: String,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EffectivePermissionDto {
    pub node_id: Uuid,
    pub kind: String,
    pub allowed: bool,
    pub effective_role: Option<String>,
    pub base_role: Option<String>,
    pub source: String,
    pub denied: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub grants: Vec<EffectiveGrantDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BulkGrantEntryRequest {
    pub node_id: Uuid,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub permission: String,
    pub effect: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BulkGrantRequest {
    pub entries: Vec<BulkGrantEntryRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BulkGrantRemovalEntryRequest {
    pub node_id: Uuid,
    pub grantee_type: String,
    pub grantee_id: Uuid,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BulkGrantRemovalRequest {
    pub entries: Vec<BulkGrantRemovalEntryRequest>,
}

fn parse_grantee(value: &str) -> Result<GranteeType, ApiError> {
    match value.trim() {
        "user" => Ok(GranteeType::User),
        "team" => Ok(GranteeType::Team),
        other => Err(ApiError::bad_request(format!(
            "granteeType must be user or team, got {other}"
        ))),
    }
}

fn parse_permission(value: &str) -> Result<SpaceRole, ApiError> {
    match SpaceRole::parse(value.trim()) {
        Some(role) if role != SpaceRole::Owner => Ok(role),
        _ => Err(ApiError::bad_request(
            "permission must be viewer, editor or admin".to_owned(),
        )),
    }
}

fn parse_effect(value: Option<&str>) -> Result<GrantEffect, ApiError> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(GrantEffect::Allow),
        Some(value) => GrantEffect::parse(value).ok_or_else(|| {
            ApiError::bad_request("effect must be allow or deny".to_owned())
        }),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/nodes/{node_id}/permissions/effective",
    tag = "permissions",
    operation_id = "getEffectivePermission",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    responses(
        (status = 200, description = "Effective permission explanation", body = EffectivePermissionDto),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn get_effective_permission(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<Json<EffectivePermissionDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let access = metadata::effective_access(db, context.user.id, node_id).await?;
    let effective_role = access.effective_role.map(|role| role.as_str().to_owned());
    let allowed = access.has(Permission::View);
    let base_role = access.base_role.map(|role| role.as_str().to_owned());
    let grants = access
        .grants
        .into_iter()
        .map(|grant| EffectiveGrantDto {
            id: grant.id,
            node_id: grant.node_id,
            grantee_type: grant.grantee_type,
            grantee_id: grant.grantee_id,
            permission: grant.permission,
            effect: grant.effect,
            expires_at: grant.expires_at,
        })
        .collect();
    Ok(Json(EffectivePermissionDto {
        node_id: access.node_id,
        kind: access.kind,
        allowed,
        effective_role,
        base_role,
        source: access.source,
        denied: access.denied,
        expires_at: access.expires_at,
        grants,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/grants/bulk",
    tag = "permissions",
    operation_id = "bulkSetGrants",
    request_body = BulkGrantRequest,
    responses(
        (status = 204, description = "Grants applied atomically"),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Node or grantee not found", body = ErrorResponse)
    )
)]
pub async fn bulk_set_grants(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<BulkGrantRequest>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    crate::http::session::require_scope(&context, crate::http::spaces::SCOPE_SPACES_WRITE)?;
    let mut entries = Vec::with_capacity(request.entries.len());
    for entry in request.entries {
        entries.push(BulkGrantEntry {
            node_id: entry.node_id,
            grantee_type: parse_grantee(&entry.grantee_type)?,
            grantee_id: entry.grantee_id,
            permission: parse_permission(&entry.permission)?,
            effect: parse_effect(entry.effect.as_deref())?,
            expires_at: entry.expires_at,
        });
    }
    metadata::bulk_set_grants(db, context.user.id, &entries).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/api/v1/grants/bulk",
    tag = "permissions",
    operation_id = "bulkRemoveGrants",
    request_body = BulkGrantRemovalRequest,
    responses(
        (status = 204, description = "Grants removed atomically"),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Permission denied", body = ErrorResponse),
        (status = 404, description = "Node or grant not found", body = ErrorResponse)
    )
)]
pub async fn bulk_remove_grants(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<BulkGrantRemovalRequest>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    crate::http::session::require_scope(&context, crate::http::spaces::SCOPE_SPACES_WRITE)?;
    let mut entries = Vec::with_capacity(request.entries.len());
    for entry in request.entries {
        entries.push(BulkGrantRemoval {
            node_id: entry.node_id,
            grantee_type: parse_grantee(&entry.grantee_type)?,
            grantee_id: entry.grantee_id,
        });
    }
    metadata::bulk_remove_grants(db, context.user.id, &entries).await?;
    Ok(StatusCode::NO_CONTENT)
}
