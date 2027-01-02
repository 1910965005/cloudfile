pub mod activity;
pub mod auth;
pub mod authz;
pub mod comments;
pub mod copy;
pub mod copy_job;
pub mod device_auth;
pub mod download;
pub mod error;
pub mod favorites;
pub mod file_request;
pub mod metadata;
pub mod metrics;
pub mod middleware;
pub mod ops;
pub mod preview;
pub mod quota;
pub mod search;
pub mod session;
pub mod share;
pub mod spaces;
pub mod sync;
pub mod system;
pub mod tags;
pub mod trash;
pub mod upload;
pub mod version;
pub mod webhook;

use axum::{
    Router,
    middleware::from_fn_with_state,
    routing::{delete, get, post, put},
};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

/// Build the HTTP router for the API process.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(system::healthz))
        .route("/readyz", get(system::readiness))
        .route("/api/v1/system/info", get(system::system_info))
        .route("/api/v1/system/capabilities", get(system::capabilities))
        .route("/api/v1/search", get(search::search_metadata))
        .route("/api/v1/activity", get(activity::list_activity))
        .route(
            "/api/v1/webhooks",
            get(webhook::list_webhooks).post(webhook::create_webhook),
        )
        .route(
            "/api/v1/webhooks/{webhook_id}",
            delete(webhook::delete_webhook),
        )
        .route(
            "/api/v1/webhooks/{webhook_id}/deliveries",
            get(webhook::list_webhook_deliveries),
        )
        .route("/api/v1/auth/config", get(auth::auth_config))
        .route("/api/v1/auth/local/login", post(auth::local_admin_login))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::auth_me))
        .route("/api/v1/auth/me/profile", put(auth::update_profile))
        .route(
            "/api/v1/auth/me/avatar",
            put(auth::upload_avatar).delete(auth::delete_avatar),
        )
        .route("/api/v1/auth/me/storage", get(quota::get_my_storage))
        .route(
            "/api/v1/users/{user_id}/profile",
            get(auth::get_user_profile),
        )
        .route("/api/v1/users/{user_id}/avatar", get(auth::get_user_avatar))
        .route("/api/v1/auth/totp", get(auth::get_totp_status))
        .route("/api/v1/auth/totp/setup", post(auth::setup_totp))
        .route("/api/v1/auth/totp/enable", post(auth::enable_totp))
        .route("/api/v1/auth/totp/disable", post(auth::disable_totp))
        .route("/api/v1/auth/mfa/verify", post(auth::verify_mfa))
        .route("/api/v1/auth/sessions", get(auth::list_sessions))
        .route(
            "/api/v1/auth/sessions/revoke-others",
            post(auth::revoke_other_sessions),
        )
        .route(
            "/api/v1/auth/sessions/{session_id}",
            delete(auth::revoke_session),
        )
        .route(
            "/api/v1/auth/device/authorize",
            post(device_auth::device_authorize),
        )
        .route("/api/v1/auth/device", get(device_auth::device_lookup))
        .route(
            "/api/v1/auth/device/approve",
            post(device_auth::device_approve),
        )
        .route("/api/v1/auth/device/deny", post(device_auth::device_deny))
        .route("/api/v1/auth/device/token", post(device_auth::device_token))
        .route("/api/v1/auth/oidc/{slug}/login", get(auth::oidc_login))
        .route(
            "/api/v1/auth/oidc/{slug}/callback",
            get(auth::oidc_callback),
        )
        .route(
            "/api/v1/auth/api-tokens",
            get(auth::list_api_tokens).post(auth::create_api_token),
        )
        .route(
            "/api/v1/auth/api-tokens/{token_id}",
            delete(auth::revoke_api_token).patch(auth::update_api_token),
        )
        .route(
            "/api/v1/auth/api-tokens/{token_id}/purge",
            delete(auth::purge_api_token),
        )
        .route(
            "/api/v1/admin/emergency-mode",
            get(auth::get_emergency_mode)
                .post(auth::activate_emergency)
                .delete(auth::deactivate_emergency),
        )
        .route("/api/v1/admin/ops/summary", get(ops::get_ops_summary))
        .route("/api/v1/admin/audit", get(activity::list_admin_audit))
        .route("/api/v1/admin/audit/export", get(activity::export_audit))
        .route(
            "/api/v1/admin/users/{user_id}/totp/reset",
            post(auth::admin_reset_totp),
        )
        .route("/api/v1/admin/spaces", get(quota::list_admin_spaces))
        .route(
            "/api/v1/admin/spaces/{space_id}/quota",
            get(quota::get_space_quota).put(quota::update_space_quota),
        )
        .route("/metrics", get(metrics::get_metrics))
        .route(
            "/api/v1/spaces/{space_id}/sync/snapshot",
            get(sync::get_sync_snapshot),
        )
        .route(
            "/api/v1/spaces/{space_id}/changes",
            get(sync::get_sync_changes),
        )
        .route("/api/v1/sync/events", get(sync::stream_sync_events))
        .route("/api/v1/shares/received", get(share::list_received_shares))
        .route("/api/v1/shares/outgoing", get(share::list_outgoing_shares))
        .route(
            "/api/v1/shares/public-links",
            get(share::list_my_public_links),
        )
        .route(
            "/api/v1/nodes/{node_id}/grants",
            get(share::list_node_grants),
        )
        .route(
            "/api/v1/grants/bulk",
            post(authz::bulk_set_grants).delete(authz::bulk_remove_grants),
        )
        .route(
            "/api/v1/nodes/{node_id}/permissions/effective",
            get(authz::get_effective_permission),
        )
        .route(
            "/api/v1/spaces/{space_id}/tags",
            get(tags::list_space_tags).post(tags::create_space_tag),
        )
        .route(
            "/api/v1/tags/personal",
            get(tags::list_personal_tags).post(tags::create_personal_tag),
        )
        .route(
            "/api/v1/tags/{tag_id}",
            axum::routing::patch(tags::update_tag).delete(tags::delete_tag),
        )
        .route(
            "/api/v1/nodes/{node_id}/tags",
            get(tags::get_node_tags).put(tags::set_node_tags),
        )
        .route("/api/v1/favorites", get(favorites::list_favorites))
        .route(
            "/api/v1/nodes/{node_id}/favorite",
            put(favorites::set_favorite).delete(favorites::remove_favorite),
        )
        .route(
            "/api/v1/nodes/{node_id}/comments",
            get(comments::list_comments).post(comments::create_comment),
        )
        .route(
            "/api/v1/comments/{comment_id}",
            axum::routing::patch(comments::update_comment).delete(comments::delete_comment),
        )
        .route(
            "/api/v1/nodes/{node_id}/share-links",
            get(share::list_share_links).post(share::create_share_link),
        )
        .route(
            "/api/v1/share-links/{link_id}",
            delete(share::revoke_share_link).put(share::update_share_link),
        )
        .route(
            "/api/v1/share-links/{link_id}/rotate-token",
            post(share::rotate_share_link_token),
        )
        .route(
            "/api/v1/spaces/{space_id}/file-requests",
            get(file_request::list_file_requests).post(file_request::create_file_request),
        )
        .route(
            "/api/v1/file-requests/{request_id}",
            get(file_request::get_file_request).delete(file_request::revoke_file_request),
        )
        .route(
            "/api/v1/public/file-requests/{token}",
            get(file_request::get_public_file_request),
        )
        .route(
            "/api/v1/public/file-requests/{token}/uploads",
            post(file_request::create_public_file_request_upload),
        )
        .route(
            "/api/v1/public/file-requests/{token}/uploads/{upload_id}/content",
            put(file_request::upload_public_file_request_content),
        )
        .route(
            "/api/v1/public/shares/{token}",
            get(share::get_public_share),
        )
        .route(
            "/api/v1/public/shares/{token}/unlock",
            post(share::unlock_public_share),
        )
        .route(
            "/api/v1/public/shares/{token}/entries",
            get(share::list_public_share_entries),
        )
        .route(
            "/api/v1/public/shares/{token}/content",
            get(share::get_public_share_content),
        )
        .route(
            "/api/v1/public/shares/{token}/download",
            get(share::download_public_share),
        )
        .route(
            "/api/v1/public/shares/{token}/manifest",
            get(share::get_public_manifest),
        )
        .route(
            "/api/v1/public/shares/{token}/entries/{file_id}/content",
            get(share::get_public_shared_file_content),
        )
        .route(
            "/api/v1/trash",
            get(trash::list_trash).delete(trash::clear_trash),
        )
        .route("/api/v1/trash/purge", post(trash::purge_trash_batch))
        .route("/api/v1/trash/restore", post(trash::restore_trash_batch))
        .route(
            "/api/v1/trash/batches/{batch_id}",
            get(trash::get_trash_batch),
        )
        .route(
            "/api/v1/trash/{node_id}/restore",
            post(trash::restore_trash_entry),
        )
        .route(
            "/api/v1/trash/{node_id}/entries",
            get(trash::list_trash_children),
        )
        .route(
            "/api/v1/trash/{node_id}/preview/{variant}",
            get(preview::get_trash_preview),
        )
        .route(
            "/api/v1/trash/{node_id}/preview/{variant}/status",
            get(preview::get_trash_preview_status),
        )
        .route(
            "/api/v1/trash/{node_id}",
            get(trash::get_trash_entry).delete(trash::purge_trash_entry),
        )
        .route("/api/v1/spaces", get(spaces::list_spaces))
        .route("/api/v1/spaces/{space_id}", get(spaces::get_space))
        .route(
            "/api/v1/directory/users",
            get(spaces::search_directory_users),
        )
        .route(
            "/api/v1/directory/teams",
            get(spaces::search_directory_teams),
        )
        .route(
            "/api/v1/spaces/{space_id}/members",
            get(spaces::list_space_members),
        )
        .route("/api/v1/teams", post(spaces::create_team))
        .route(
            "/api/v1/teams/{team_id}/members/{user_id}",
            put(spaces::set_team_member_role).delete(spaces::remove_team_member),
        )
        .route(
            "/api/v1/teams/{team_id}/spaces",
            post(spaces::create_team_space),
        )
        .route(
            "/api/v1/spaces/{space_id}/members/{user_id}",
            put(spaces::set_space_member_role).delete(spaces::remove_space_member),
        )
        .route(
            "/api/v1/spaces/{space_id}/uploads",
            post(upload::create_upload),
        )
        .route(
            "/api/v1/uploads/{upload_id}",
            get(upload::get_upload).delete(upload::abort_upload),
        )
        .route(
            "/api/v1/uploads/{upload_id}/content",
            put(upload::upload_single_content),
        )
        .route(
            "/api/v1/uploads/{upload_id}/content/presign",
            post(upload::presign_upload_content),
        )
        .route(
            "/api/v1/uploads/{upload_id}/parts/{part_number}",
            put(upload::upload_part),
        )
        .route(
            "/api/v1/uploads/{upload_id}/parts/{part_number}/presign",
            post(upload::presign_upload_part),
        )
        .route(
            "/api/v1/uploads/{upload_id}/parts",
            get(upload::list_upload_parts),
        )
        .route(
            "/api/v1/uploads/{upload_id}/complete",
            post(upload::complete_upload),
        )
        .route(
            "/api/v1/spaces/{space_id}/entries",
            get(metadata::list_space_entries),
        )
        .route(
            "/api/v1/spaces/{space_id}/folders",
            post(metadata::create_folder),
        )
        .route(
            "/api/v1/spaces/{space_id}/folders/resolve",
            get(metadata::resolve_folder_path),
        )
        .route(
            "/api/v1/spaces/{space_id}/files",
            post(metadata::create_file),
        )
        .route(
            "/api/v1/folders/{folder_id}/path",
            get(metadata::get_folder_path),
        )
        .route(
            "/api/v1/folders/{folder_id}",
            get(metadata::get_folder)
                .patch(metadata::rename_folder)
                .delete(metadata::delete_folder),
        )
        .route(
            "/api/v1/folders/{folder_id}/entries",
            get(metadata::list_folder_entries),
        )
        .route(
            "/api/v1/folders/{folder_id}/move",
            post(metadata::move_folder),
        )
        .route(
            "/api/v1/files/{file_id}",
            get(metadata::get_file)
                .patch(metadata::rename_file)
                .delete(metadata::delete_file),
        )
        .route("/api/v1/files/{file_id}/move", post(metadata::move_file))
        .route("/api/v1/files/{file_id}/copy", post(copy::copy_file))
        .route(
            "/api/v1/folders/{folder_id}/copy",
            post(copy_job::copy_folder),
        )
        .route("/api/v1/copy-jobs/{job_id}", get(copy_job::get_copy_job))
        .route(
            "/api/v1/copy-jobs/{job_id}/cancel",
            post(copy_job::cancel_copy_job),
        )
        .route(
            "/api/v1/files/{file_id}/versions",
            get(version::list_file_versions),
        )
        .route(
            "/api/v1/files/{file_id}/versions/{version_id}",
            get(version::get_file_version).delete(version::delete_file_version),
        )
        .route(
            "/api/v1/files/{file_id}/versions/{version_id}/restore",
            post(version::restore_file_version),
        )
        .route(
            "/api/v1/files/{file_id}/versions/{version_id}/download",
            get(version::download_file_version),
        )
        .route(
            "/api/v1/files/{file_id}/download",
            post(download::download_file),
        )
        .route(
            "/api/v1/files/{file_id}/content",
            get(download::download_file_content),
        )
        .route(
            "/api/v1/files/{file_id}/preview/{variant}",
            get(preview::get_file_preview),
        )
        .route(
            "/api/v1/files/{file_id}/preview/{variant}/status",
            get(preview::get_file_preview_status),
        )
        .route(
            "/api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}",
            put(metadata::set_grant).delete(metadata::remove_grant),
        )
        .route("/api/v1/openapi.json", get(crate::openapi::openapi_json))
        .layer(TraceLayer::new_for_http())
        .layer(from_fn_with_state(
            state.clone(),
            middleware::observe_request,
        ))
        .with_state(state)
}
