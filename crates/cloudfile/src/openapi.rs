use axum::Json;
use utoipa::OpenApi;

use crate::http::{
    auth::{
        ApiTokenCreateRequest, ApiTokenCreatedResponse, ApiTokenDto, AuthConfigResponse,
        AuthMeResponse, EmergencyModeActivateRequest, EmergencyModeDto,
        EmergencyModeStatusResponse, LocalLoginRequest, OidcProviderDto, UserDto,
    },
    download::{DownloadRequest, DownloadTicketDto},
    error::{ErrorDetail, ErrorResponse},
    metadata::{
        CreateFileRequest, CreateFolderRequest, EntryDto, FileDto, FolderDto, MoveRequest,
        RenameRequest, SetGrantRequest,
    },
    ops::{DeadTaskDto, OpsSummaryResponse, TaskStatusCounts},
    preview::{PreviewStatusDto, PreviewStatusQuery},
    quota::{AdminSpaceListQuery, AdminSpaceQuotaDto, SpaceQuotaDto, UpdateSpaceQuotaRequest},
    spaces::{CreateTeamRequest, CreateTeamSpaceRequest, SetRoleRequest, SpaceDto, TeamDto},
    sync::{
        SyncChangeDto, SyncChangesQuery, SyncChangesResponse, SyncNodeStateDto,
        SyncSnapshotEntryDto, SyncSnapshotQuery, SyncSnapshotResponse,
    },
    system::{HealthResponse, ReadinessResponse, SystemInfoResponse},
    upload::{
        CompleteUploadResponse, CreateUploadRequest, PresignContentRequest, PresignPartRequest,
        PresignedUploadDto, UploadPartDto, UploadPartsResponse, UploadSessionDto,
    },
};

/// OpenAPI document generated from Rust DTOs and route annotations.
///
/// The generated document is committed to `openapi/openapi.json` and is the
/// contract consumed by TypeScript and external clients.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "cloudfile API",
        description = "API-first cloud drive built on PostgreSQL and S3-compatible object storage.",
        version = env!("CARGO_PKG_VERSION")
    ),
    paths(
        crate::http::system::healthz,
        crate::http::system::readiness,
        crate::http::system::system_info,
        crate::http::auth::auth_config,
        crate::http::auth::local_admin_login,
        crate::http::auth::logout,
        crate::http::auth::auth_me,
        crate::http::auth::oidc_login,
        crate::http::auth::oidc_callback,
        crate::http::auth::create_api_token,
        crate::http::auth::list_api_tokens,
        crate::http::auth::revoke_api_token,
        crate::http::auth::get_emergency_mode,
        crate::http::auth::activate_emergency,
        crate::http::auth::deactivate_emergency,
        crate::http::spaces::list_spaces,
        crate::http::spaces::get_space,
        crate::http::spaces::create_team,
        crate::http::spaces::set_team_member_role,
        crate::http::spaces::remove_team_member,
        crate::http::spaces::create_team_space,
        crate::http::spaces::set_space_member_role,
        crate::http::spaces::remove_space_member,
        crate::http::metadata::list_space_entries,
        crate::http::metadata::create_folder,
        crate::http::metadata::create_file,
        crate::http::metadata::get_folder,
        crate::http::metadata::list_folder_entries,
        crate::http::metadata::rename_folder,
        crate::http::metadata::move_folder,
        crate::http::metadata::delete_folder,
        crate::http::metadata::get_file,
        crate::http::metadata::rename_file,
        crate::http::metadata::move_file,
        crate::http::metadata::delete_file,
        crate::http::metadata::set_grant,
        crate::http::metadata::remove_grant,
        crate::http::upload::create_upload,
        crate::http::upload::get_upload,
        crate::http::upload::upload_single_content,
        crate::http::upload::upload_part,
        crate::http::upload::presign_upload_content,
        crate::http::upload::presign_upload_part,
        crate::http::upload::list_upload_parts,
        crate::http::upload::complete_upload,
        crate::http::upload::abort_upload,
        crate::http::download::download_file,
        crate::http::download::download_file_content,
        crate::http::ops::get_ops_summary,
        crate::http::quota::list_admin_spaces,
        crate::http::quota::get_space_quota,
        crate::http::quota::update_space_quota,
        crate::http::preview::get_file_preview,
        crate::http::preview::get_file_preview_status,
        crate::http::sync::get_sync_snapshot,
        crate::http::sync::get_sync_changes,
        crate::http::sync::stream_sync_events,
    ),
    components(schemas(
        HealthResponse,
        ReadinessResponse,
        SystemInfoResponse,
        ErrorDetail,
        ErrorResponse,
        OidcProviderDto,
        AuthConfigResponse,
        UserDto,
        AuthMeResponse,
        LocalLoginRequest,
        ApiTokenDto,
        ApiTokenCreateRequest,
        ApiTokenCreatedResponse,
        EmergencyModeDto,
        EmergencyModeStatusResponse,
        EmergencyModeActivateRequest,
        SpaceDto,
        TeamDto,
        CreateTeamRequest,
        CreateTeamSpaceRequest,
        SetRoleRequest,
        FolderDto,
        FileDto,
        EntryDto,
        CreateFolderRequest,
        CreateFileRequest,
        RenameRequest,
        MoveRequest,
        SetGrantRequest,
        UploadSessionDto,
        CreateUploadRequest,
        UploadPartDto,
        UploadPartsResponse,
        CompleteUploadResponse,
        PresignContentRequest,
        PresignPartRequest,
        PresignedUploadDto,
        DownloadRequest,
        DownloadTicketDto,
        TaskStatusCounts,
        DeadTaskDto,
        OpsSummaryResponse,
        AdminSpaceListQuery,
        AdminSpaceQuotaDto,
        SpaceQuotaDto,
        UpdateSpaceQuotaRequest,
        PreviewStatusQuery,
        PreviewStatusDto,
        SyncSnapshotQuery,
        SyncChangesQuery,
        SyncNodeStateDto,
        SyncSnapshotEntryDto,
        SyncSnapshotResponse,
        SyncChangeDto,
        SyncChangesResponse,
    ))
)]
pub struct ApiDoc;

/// Build the OpenAPI document in memory.
pub fn openapi_spec() -> utoipa::openapi::OpenApi {
    <ApiDoc as OpenApi>::openapi()
}

/// Serve the generated OpenAPI document.
pub async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(openapi_spec())
}
