//! Domain service facade over the public REST API.
//!
//! All endpoint paths, HTTP methods and request-body shapes used by the CLI
//! shell live here; CLI command modules only validate arguments and render
//! results. Core read domains also have typed DTO methods in `CoreClient`.

use cloudfile_sdk::{error::KernelError, transport::ApiClient};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::services::GenericJsonService;

#[derive(Debug, Clone)]
pub struct AuthIdentity {
    pub display_name: String,
    pub email: Option<String>,
    pub method: String,
    pub scopes: Option<Value>,
    pub token_expires_at: Option<String>,
}

pub struct DomainClient<'a> {
    client: &'a ApiClient,
    json: GenericJsonService<'a>,
}

impl<'a> DomainClient<'a> {
    pub fn new(client: &'a ApiClient) -> Self {
        Self {
            client,
            json: GenericJsonService::new(client),
        }
    }

    pub fn api(&self) -> &'a ApiClient {
        self.client
    }

    // --- auth / system / spaces ---

    pub async fn auth_me(&self) -> Result<Value, KernelError> {
        self.json.get("/api/v1/auth/me").await
    }

    pub async fn verify_identity(&self) -> Result<AuthIdentity, KernelError> {
        let value = self.auth_me().await?;
        let user = value.get("user").cloned().unwrap_or(Value::Null);
        let display_name = user
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("user")
            .to_owned();
        Ok(AuthIdentity {
            display_name,
            email: user.get("email").and_then(Value::as_str).map(str::to_owned),
            method: value
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("api_token")
                .to_owned(),
            scopes: value.get("apiScopes").cloned(),
            token_expires_at: value
                .get("apiTokenExpiresAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    pub async fn system_info(&self) -> Result<Value, KernelError> {
        self.json.get("/api/v1/system/info").await
    }

    pub async fn system_capabilities(&self) -> Result<Value, KernelError> {
        self.json.get("/api/v1/system/capabilities").await
    }

    pub async fn healthz(&self) -> Result<Value, KernelError> {
        self.json.get("/healthz").await
    }

    pub async fn list_spaces(&self) -> Result<Value, KernelError> {
        self.json.get("/api/v1/spaces").await
    }

    // --- nodes / directory / copy jobs ---

    pub async fn list_space_entries(&self, space_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/spaces/{space_id}/entries"))
            .await
    }

    pub async fn list_folder_entries(&self, folder_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/folders/{folder_id}/entries"))
            .await
    }

    pub async fn get_folder(&self, folder_id: Uuid) -> Result<Value, KernelError> {
        self.json.get(&format!("/api/v1/folders/{folder_id}")).await
    }

    pub async fn get_file(&self, file_id: Uuid) -> Result<Value, KernelError> {
        self.json.get(&format!("/api/v1/files/{file_id}")).await
    }

    pub async fn create_folder(&self, space_id: Uuid, body: &Value) -> Result<Value, KernelError> {
        self.json
            .post(&format!("/api/v1/spaces/{space_id}/folders"), body)
            .await
    }

    pub async fn rename_node(
        &self,
        kind: &str,
        node_id: Uuid,
        name: &str,
    ) -> Result<Value, KernelError> {
        let path = match kind {
            "file" => format!("/api/v1/files/{node_id}"),
            _ => format!("/api/v1/folders/{node_id}"),
        };
        self.json.patch(&path, &json!({ "name": name })).await
    }

    pub async fn move_node(
        &self,
        kind: &str,
        node_id: Uuid,
        parent_id: Option<Uuid>,
    ) -> Result<Value, KernelError> {
        let path = match kind {
            "file" => format!("/api/v1/files/{node_id}/move"),
            _ => format!("/api/v1/folders/{node_id}/move"),
        };
        self.json
            .post(&path, &json!({ "parentId": parent_id }))
            .await
    }

    pub async fn copy_file(&self, file_id: Uuid, body: &Value) -> Result<Value, KernelError> {
        self.json
            .post(&format!("/api/v1/files/{file_id}/copy"), body)
            .await
    }

    pub async fn copy_folder(&self, folder_id: Uuid, body: &Value) -> Result<Value, KernelError> {
        self.json
            .post(&format!("/api/v1/folders/{folder_id}/copy"), body)
            .await
    }

    pub async fn get_copy_job(&self, job_id: &str) -> Result<Value, KernelError> {
        self.json.get(&format!("/api/v1/copy-jobs/{job_id}")).await
    }

    pub async fn cancel_copy_job(&self, job_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .send_json("POST", &format!("/api/v1/copy-jobs/{job_id}/cancel"), None)
            .await
    }

    // --- versions ---

    pub async fn list_versions(&self, file_id: Uuid, suffix: &str) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/files/{file_id}/versions{suffix}"))
            .await
    }

    pub async fn get_version(&self, file_id: Uuid, version_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/files/{file_id}/versions/{version_id}"))
            .await
    }

    pub async fn restore_version(
        &self,
        file_id: Uuid,
        version_id: Uuid,
    ) -> Result<Value, KernelError> {
        self.json
            .send_json(
                "POST",
                &format!("/api/v1/files/{file_id}/versions/{version_id}/restore"),
                None,
            )
            .await
    }

    pub async fn delete_version(
        &self,
        file_id: Uuid,
        version_id: Uuid,
    ) -> Result<Value, KernelError> {
        self.json
            .delete(&format!("/api/v1/files/{file_id}/versions/{version_id}"))
            .await
    }

    pub fn version_download_path(file_id: Uuid, version_id: Uuid) -> String {
        format!("/api/v1/files/{file_id}/versions/{version_id}/download")
    }

    pub fn file_content_path(file_id: Uuid) -> String {
        format!("/api/v1/files/{file_id}/content")
    }

    // --- trash ---

    pub async fn list_trash(&self) -> Result<Value, KernelError> {
        self.json.get("/api/v1/trash").await
    }

    pub async fn purge_trash(&self, body: &Value) -> Result<Value, KernelError> {
        self.json.post("/api/v1/trash/purge", body).await
    }

    pub async fn restore_trash(&self, body: &Value) -> Result<Value, KernelError> {
        self.json.post("/api/v1/trash/restore", body).await
    }

    pub async fn clear_trash(&self) -> Result<Value, KernelError> {
        self.json.delete("/api/v1/trash").await
    }

    pub async fn get_trash_batch(&self, batch_id: &str) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/trash/batches/{batch_id}"))
            .await
    }

    pub async fn delete_node(&self, kind: &str, node_id: Uuid) -> Result<Value, KernelError> {
        let path = match kind {
            "file" => format!("/api/v1/files/{node_id}"),
            _ => format!("/api/v1/folders/{node_id}"),
        };
        self.json.delete(&path).await
    }

    pub async fn restore_trash_item(&self, node_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .send_json("POST", &format!("/api/v1/trash/{node_id}/restore"), None)
            .await
    }

    // --- shares ---

    pub async fn create_share_link(
        &self,
        node_id: Uuid,
        body: &Value,
    ) -> Result<Value, KernelError> {
        self.json
            .post(&format!("/api/v1/nodes/{node_id}/share-links"), body)
            .await
    }

    pub async fn list_share_links(&self, node_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/nodes/{node_id}/share-links"))
            .await
    }

    pub async fn revoke_share_link(&self, link_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .delete(&format!("/api/v1/share-links/{link_id}"))
            .await
    }

    pub async fn list_public_share_links(&self, query: &str) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/shares/public-links{query}"))
            .await
    }

    pub async fn unlock_public_share(
        &self,
        token: &str,
        password: &str,
    ) -> Result<Value, KernelError> {
        let encoded: String = url::form_urlencoded::byte_serialize(token.as_bytes()).collect();
        self.json
            .post(
                &format!("/api/v1/public/shares/{encoded}/unlock"),
                &json!({ "password": password }),
            )
            .await
    }

    // --- search / activity ---

    pub async fn search(&self, query: &str) -> Result<Value, KernelError> {
        self.json.get(&format!("/api/v1/search{query}")).await
    }

    pub async fn activity(&self, query: &str) -> Result<Value, KernelError> {
        self.json.get(&format!("/api/v1/activity{query}")).await
    }

    // --- tags ---

    pub async fn list_space_tags(&self, space_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/spaces/{space_id}/tags"))
            .await
    }

    pub async fn create_space_tag(
        &self,
        space_id: Uuid,
        body: &Value,
    ) -> Result<Value, KernelError> {
        self.json
            .post(&format!("/api/v1/spaces/{space_id}/tags"), body)
            .await
    }

    pub async fn list_personal_tags(&self) -> Result<Value, KernelError> {
        self.json.get("/api/v1/tags/personal").await
    }

    pub async fn create_personal_tag(&self, body: &Value) -> Result<Value, KernelError> {
        self.json.post("/api/v1/tags/personal", body).await
    }

    pub async fn patch_tag(&self, tag_id: Uuid, body: &Value) -> Result<Value, KernelError> {
        self.json
            .patch(&format!("/api/v1/tags/{tag_id}"), body)
            .await
    }

    pub async fn delete_tag(&self, tag_id: Uuid) -> Result<Value, KernelError> {
        self.json.delete(&format!("/api/v1/tags/{tag_id}")).await
    }

    pub async fn get_node_tags(&self, node_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/nodes/{node_id}/tags"))
            .await
    }

    pub async fn set_node_tags(&self, node_id: Uuid, body: &Value) -> Result<Value, KernelError> {
        self.json
            .put(&format!("/api/v1/nodes/{node_id}/tags"), body)
            .await
    }

    // --- favorites / comments ---

    pub async fn list_favorites(&self, query: &str) -> Result<Value, KernelError> {
        self.json.get(&format!("/api/v1/favorites{query}")).await
    }

    pub async fn set_favorite(&self, node_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .send_json("PUT", &format!("/api/v1/nodes/{node_id}/favorite"), None)
            .await
    }

    pub async fn remove_favorite(&self, node_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .delete(&format!("/api/v1/nodes/{node_id}/favorite"))
            .await
    }

    pub async fn list_comments(&self, node_id: Uuid, query: &str) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/nodes/{node_id}/comments{query}"))
            .await
    }

    pub async fn create_comment(&self, node_id: Uuid, body: &Value) -> Result<Value, KernelError> {
        self.json
            .post(&format!("/api/v1/nodes/{node_id}/comments"), body)
            .await
    }

    pub async fn patch_comment(
        &self,
        comment_id: Uuid,
        body: &Value,
    ) -> Result<Value, KernelError> {
        self.json
            .patch(&format!("/api/v1/comments/{comment_id}"), body)
            .await
    }

    pub async fn delete_comment(&self, comment_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .delete(&format!("/api/v1/comments/{comment_id}"))
            .await
    }

    // --- file requests / directory / members ---

    pub async fn list_file_requests(&self, space_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/spaces/{space_id}/file-requests"))
            .await
    }

    pub async fn create_file_request(
        &self,
        space_id: Uuid,
        body: &Value,
    ) -> Result<Value, KernelError> {
        self.json
            .post(&format!("/api/v1/spaces/{space_id}/file-requests"), body)
            .await
    }

    pub async fn get_file_request(&self, request_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/file-requests/{request_id}"))
            .await
    }

    pub async fn revoke_file_request(&self, request_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .delete(&format!("/api/v1/file-requests/{request_id}"))
            .await
    }

    pub async fn list_directory_users(&self, query: &str) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/directory/users{query}"))
            .await
    }

    pub async fn list_directory_teams(&self, query: &str) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/directory/teams{query}"))
            .await
    }

    pub async fn list_members(&self, space_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .get(&format!("/api/v1/spaces/{space_id}/members"))
            .await
    }

    pub async fn set_member(
        &self,
        space_id: Uuid,
        user_id: Uuid,
        role: &str,
    ) -> Result<Value, KernelError> {
        self.json
            .put(
                &format!("/api/v1/spaces/{space_id}/members/{user_id}"),
                &json!({ "role": role }),
            )
            .await
    }

    pub async fn remove_member(&self, space_id: Uuid, user_id: Uuid) -> Result<Value, KernelError> {
        self.json
            .delete(&format!("/api/v1/spaces/{space_id}/members/{user_id}"))
            .await
    }
}
