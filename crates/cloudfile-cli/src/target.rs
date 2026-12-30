//! CLI compatibility wrapper over `cloudfile-client::services::paths`.

use uuid::Uuid;

pub use cloudfile_client::services::paths::{
    FolderTarget, NodeInfo, NodeKind, SpaceInfo, encode_path_segment, parse_uuid, query_string,
    split_remote_target,
};

use crate::{
    args::NodeTypeArg,
    client::ApiClient,
    config::ResolvedConfig,
    error::{CliError, CliResult},
};

use cloudfile_client::services::paths as kernel_paths;

fn map<T>(result: Result<T, cloudfile_client::sdk::error::KernelError>) -> CliResult<T> {
    result.map_err(CliError::from)
}

pub async fn resolve_space(client: &ApiClient, reference: &str) -> CliResult<SpaceInfo> {
    map(kernel_paths::resolve_space(client.sdk(), reference).await)
}

pub async fn resolve_default_space(
    client: &ApiClient,
    config: &ResolvedConfig,
    explicit: Option<&str>,
) -> CliResult<SpaceInfo> {
    map(kernel_paths::resolve_default_space(
        client.sdk(),
        config.default_space.as_deref(),
        explicit,
    )
    .await)
}

pub async fn resolve_folder_in_space(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
) -> CliResult<FolderTarget> {
    map(kernel_paths::resolve_folder_in_space(client.sdk(), space_id, path).await)
}

pub async fn list_entries(
    client: &ApiClient,
    space_id: Uuid,
    folder_id: Option<Uuid>,
) -> CliResult<Vec<serde_json::Value>> {
    map(kernel_paths::list_entries(client.sdk(), space_id, folder_id).await)
}

pub async fn resolve_node_in_space(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
) -> CliResult<NodeInfo> {
    map(kernel_paths::resolve_node_in_space(client.sdk(), space_id, path).await)
}

pub async fn resolve_node_any(
    client: &ApiClient,
    config: &ResolvedConfig,
    target: &str,
) -> CliResult<NodeInfo> {
    map(kernel_paths::resolve_node_any(client.sdk(), config.default_space.as_deref(), target).await)
}

pub async fn resolve_node_by_id(client: &ApiClient, id: Uuid) -> CliResult<NodeInfo> {
    map(kernel_paths::resolve_node_by_id(client.sdk(), id).await)
}

pub async fn resolve_typed_node(
    client: &ApiClient,
    config: &ResolvedConfig,
    target: &str,
    expected: NodeTypeArg,
) -> CliResult<NodeInfo> {
    let expected = match expected {
        NodeTypeArg::File => NodeKind::File,
        NodeTypeArg::Folder => NodeKind::Folder,
    };
    map(kernel_paths::resolve_typed_node(
        client.sdk(),
        config.default_space.as_deref(),
        target,
        expected,
    )
    .await)
}

pub async fn resolve_dest_folder(
    client: &ApiClient,
    config: &ResolvedConfig,
    dest: &str,
) -> CliResult<FolderTarget> {
    map(
        kernel_paths::resolve_dest_folder(client.sdk(), config.default_space.as_deref(), dest)
            .await,
    )
}

pub async fn list_tree_entries(
    client: &ApiClient,
    space_id: Uuid,
    folder_id: Option<Uuid>,
) -> CliResult<Vec<serde_json::Value>> {
    map(kernel_paths::list_tree_entries(client.sdk(), space_id, folder_id).await)
}

pub async fn resolve_space_path(
    client: &ApiClient,
    space_ref: &str,
    path: Option<&str>,
) -> CliResult<(SpaceInfo, String)> {
    map(kernel_paths::resolve_space_path(client.sdk(), space_ref, path).await)
}

pub async fn find_child_folder(
    client: &ApiClient,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> CliResult<Option<Uuid>> {
    map(kernel_paths::find_child_folder(client.sdk(), space_id, parent_id, name).await)
}

pub async fn ensure_child_folder(
    client: &ApiClient,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> CliResult<Uuid> {
    map(kernel_paths::ensure_child_folder(client.sdk(), space_id, parent_id, name).await)
}

pub async fn ensure_folder_path(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
) -> CliResult<Option<Uuid>> {
    map(kernel_paths::ensure_folder_path(client.sdk(), space_id, path).await)
}

pub async fn resolve_or_create_folder(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
    create_missing: bool,
) -> CliResult<FolderTarget> {
    map(kernel_paths::resolve_or_create_folder(client.sdk(), space_id, path, create_missing).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_remote_targets_and_encodes_queries() {
        assert_eq!(
            split_remote_target("space:docs/a.txt"),
            (Some("space"), "docs/a.txt")
        );
        assert_eq!(
            split_remote_target("123e4567-e89b-12d3-a456-426614174000"),
            (None, "123e4567-e89b-12d3-a456-426614174000")
        );
        assert_eq!(
            query_string(&[("cursor", "v2:2:3".to_owned()), ("limit", "10".to_owned())]),
            "?cursor=v2%3A2%3A3&limit=10"
        );
    }
}
