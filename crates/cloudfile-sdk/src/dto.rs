//! Hand-written strong DTOs for the core client domains.
//!
//! Field names follow `openapi/openapi.json` (camelCase JSON) and ignore
//! unknown future fields for forward compatibility. Outer domains (admin,
//! public shares, file requests, webhooks, directory/members) stay available
//! through the generic JSON service helpers.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub display_name: String,
    pub status: String,
    pub is_platform_admin: bool,
    pub created_at: String,
    pub updated_at: String,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub avatar_updated_at: Option<String>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthMeResponse {
    pub user: UserDto,
    pub method: String,
    pub session_id: Option<Uuid>,
    pub emergency_mode_id: Option<Uuid>,
    pub api_scopes: Option<Vec<String>>,
    pub api_token_expires_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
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
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpaceDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub description: String,
    pub kind: String,
    pub role: String,
    pub created_at: String,
    pub updated_at: String,
    pub owner_user_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub created_at: String,
    pub updated_at: String,
    pub parent_id: Option<Uuid>,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub version_count: Option<i64>,
    pub favorite: Option<bool>,
    pub comment_count: Option<i64>,
    pub tags: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub parent_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub favorite: Option<bool>,
    pub comment_count: Option<i64>,
    pub tags: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VersionDto {
    pub id: Uuid,
    pub file_id: Uuid,
    pub version_no: i32,
    pub size_bytes: i64,
    pub created_at: String,
    pub source: String,
    pub is_pinned: bool,
    pub is_current: bool,
    pub blob_id: Option<Uuid>,
    pub content_type: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    pub label: Option<String>,
    pub restored_from_version_id: Option<Uuid>,
    pub checksum_algorithm: Option<String>,
    pub checksum_value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UploadSessionDto {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub mode: String,
    pub fallback_used: bool,
    pub status: String,
    pub strategy: String,
    pub blob_id: Uuid,
    pub part_size_bytes: i64,
    pub part_count: i32,
    pub checksum_algorithm: String,
    pub expires_at: String,
    pub idle_expires_at: String,
    pub created_at: String,
    pub updated_at: String,
    pub parent_id: Option<Uuid>,
    pub content_type: Option<String>,
    pub requested_mode: Option<String>,
    pub completed_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UploadPartDto {
    pub part_number: i32,
    pub etag: String,
    pub size_bytes: Option<i64>,
    pub checksum_crc64_nvme: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UploadPartsResponse {
    pub upload: UploadSessionDto,
    pub parts: Vec<UploadPartDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PresignedUploadDto {
    pub method: String,
    pub url: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CompleteUploadResponse {
    pub upload: UploadSessionDto,
    pub file: FileDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncNodeStateDto {
    pub name: String,
    pub updated_at: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotEntryDto {
    pub kind: String,
    pub node_id: Uuid,
    pub payload: SyncNodeStateDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotResponse {
    pub space_id: Uuid,
    pub generation: i64,
    pub cursor: String,
    pub entries: Vec<SyncSnapshotEntryDto>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangeDto {
    pub seq: i64,
    pub kind: String,
    pub node_id: Uuid,
    pub operation: String,
    pub payload: Option<SyncNodeStateDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangesResponse {
    pub space_id: Uuid,
    pub generation: i64,
    pub changes: Vec<SyncChangeDto>,
    pub next_cursor: String,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchHitDto {
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub created_at: String,
    pub updated_at: String,
    pub tags: Vec<Value>,
    pub favorite: bool,
    pub comment_count: i64,
    pub matched_fields: Vec<String>,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    pub comment_snippet: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<SearchHitDto>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEventDto {
    pub id: Uuid,
    pub action: String,
    pub metadata: Value,
    pub created_at: String,
    pub actor_user_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub target_type: Option<String>,
    pub target_id: Option<Uuid>,
}
