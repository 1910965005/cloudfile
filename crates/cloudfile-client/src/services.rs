//! High-level domain service modules for the shared client kernel.
//!
//! K2c provides the core typed service facade and a generic JSON service
//! helper for outer domains. K3b/K4b/K5 add transfer, sync and the remaining
//! domain orchestration on top of the same API client.

use cloudfile_sdk::{
    dto::{
        ActivityEventDto, AuthMeResponse, FileDto, FolderDto, PersonalStorageDto, SearchResponse,
        SpaceDto, SyncChangesResponse, SyncSnapshotResponse, UploadPartsResponse, UploadSessionDto,
        VersionDto,
    },
    error::KernelError,
    transport::ApiClient,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

async fn get_typed<T: DeserializeOwned>(client: &ApiClient, path: &str) -> Result<T, KernelError> {
    let value = client.get_json(path).await?;
    serde_json::from_value(value).map_err(KernelError::from)
}

/// Typed core-domain queries over the public REST API.
pub struct CoreClient {
    client: ApiClient,
}

impl CoreClient {
    pub fn new(client: ApiClient) -> Self {
        Self { client }
    }

    pub fn api(&self) -> &ApiClient {
        &self.client
    }

    pub fn into_api(self) -> ApiClient {
        self.client
    }

    pub async fn auth_me(&self) -> Result<AuthMeResponse, KernelError> {
        get_typed(&self.client, "/api/v1/auth/me").await
    }

    pub async fn personal_storage(&self) -> Result<PersonalStorageDto, KernelError> {
        get_typed(&self.client, "/api/v1/auth/me/storage").await
    }

    pub async fn list_spaces(&self) -> Result<Vec<SpaceDto>, KernelError> {
        get_typed(&self.client, "/api/v1/spaces").await
    }

    pub async fn get_space(&self, space_id: &str) -> Result<SpaceDto, KernelError> {
        get_typed(&self.client, &format!("/api/v1/spaces/{space_id}")).await
    }

    pub async fn get_file(&self, file_id: &str) -> Result<FileDto, KernelError> {
        get_typed(&self.client, &format!("/api/v1/files/{file_id}")).await
    }

    pub async fn get_folder(&self, folder_id: &str) -> Result<FolderDto, KernelError> {
        get_typed(&self.client, &format!("/api/v1/folders/{folder_id}")).await
    }

    pub async fn list_versions(&self, file_id: &str) -> Result<Vec<VersionDto>, KernelError> {
        get_typed(&self.client, &format!("/api/v1/files/{file_id}/versions")).await
    }

    pub async fn get_upload(&self, upload_id: &str) -> Result<UploadSessionDto, KernelError> {
        get_typed(&self.client, &format!("/api/v1/uploads/{upload_id}")).await
    }

    pub async fn list_upload_parts(
        &self,
        upload_id: &str,
    ) -> Result<UploadPartsResponse, KernelError> {
        get_typed(&self.client, &format!("/api/v1/uploads/{upload_id}/parts")).await
    }

    pub async fn sync_snapshot(
        &self,
        space_id: &str,
        query: &str,
    ) -> Result<SyncSnapshotResponse, KernelError> {
        get_typed(
            &self.client,
            &format!("/api/v1/spaces/{space_id}/sync/snapshot{query}"),
        )
        .await
    }

    pub async fn sync_changes(
        &self,
        space_id: &str,
        query: &str,
    ) -> Result<SyncChangesResponse, KernelError> {
        get_typed(
            &self.client,
            &format!("/api/v1/spaces/{space_id}/changes{query}"),
        )
        .await
    }

    pub async fn search(&self, query: &str) -> Result<SearchResponse, KernelError> {
        get_typed(&self.client, &format!("/api/v1/search{query}")).await
    }

    pub async fn activity(&self, query: &str) -> Result<Vec<ActivityEventDto>, KernelError> {
        get_typed(&self.client, &format!("/api/v1/activity{query}")).await
    }
}

/// Generic JSON wrapper for outer domains (admin, public shares, file requests,
/// webhooks, directory/members) until they receive dedicated typed models.
pub struct GenericJsonService<'a> {
    client: &'a ApiClient,
}

impl<'a> GenericJsonService<'a> {
    pub fn new(client: &'a ApiClient) -> Self {
        Self { client }
    }

    pub async fn get(&self, path: &str) -> Result<Value, KernelError> {
        self.client.get_json(path).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value, KernelError> {
        self.client.post_json(path, body).await
    }

    pub async fn put(&self, path: &str, body: &Value) -> Result<Value, KernelError> {
        self.client.put_json(path, body).await
    }

    pub async fn delete(&self, path: &str) -> Result<Value, KernelError> {
        self.client.delete_json(path).await
    }

    pub async fn send_json(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, KernelError> {
        let method = http::Method::from_bytes(method.as_bytes())
            .map_err(|_| KernelError::usage(format!("invalid HTTP method: {method}")))?;
        self.client.send_json(method, path, body).await
    }

    pub async fn patch(&self, path: &str, body: &Value) -> Result<Value, KernelError> {
        self.send_json("PATCH", path, Some(body)).await
    }
}
