//! Space and remote path resolution helpers.
//!
//! Targets accepted by commands:
//! - node UUID;
//! - `<space>:<path>` where `<space>` is a UUID or unique space name;
//! - `/path` or `path` resolved against `--space` / profile default space.

use serde_json::Value;
use uuid::Uuid;

use cloudfile_sdk::{
    error::{ErrorKind, KernelError},
    transport::ApiClient,
};

type PathResult<T> = Result<T, KernelError>;

fn expect_string<'a>(value: &'a Value, field: &str) -> PathResult<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| KernelError::general(format!("response is missing string field {field}")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    File,
    Folder,
}

impl NodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
        }
    }

    pub fn parse(value: &str) -> PathResult<Self> {
        match value {
            "file" => Ok(Self::File),
            "folder" => Ok(Self::Folder),
            other => Err(KernelError::general(format!(
                "unexpected node kind {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpaceInfo {
    pub id: Uuid,
    pub name: String,
    pub kind: Option<String>,
    pub role: Option<String>,
    pub raw: Value,
}

#[derive(Debug, Clone)]
pub struct FolderTarget {
    pub space_id: Uuid,
    /// `None` represents the space root.
    pub folder_id: Option<Uuid>,
    pub name: String,
    pub raw: Value,
}

#[derive(Debug, Clone)]
pub struct NodeInfo {
    pub kind: NodeKind,
    pub id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: Option<String>,
    pub raw: Value,
}

impl NodeInfo {
    pub fn from_entry(entry: &Value, space_id: Uuid) -> PathResult<Self> {
        let kind = NodeKind::parse(expect_string(entry, "kind")?)?;
        let id = parse_uuid(expect_string(entry, "id")?, "node id")?;
        let parent_id = entry
            .get("parentId")
            .and_then(Value::as_str)
            .map(|value| parse_uuid(value, "parentId"))
            .transpose()?;
        Ok(Self {
            kind,
            id,
            space_id,
            parent_id,
            name: expect_string(entry, "name")?.to_owned(),
            size_bytes: entry.get("sizeBytes").and_then(Value::as_i64),
            content_type: entry
                .get("contentType")
                .and_then(Value::as_str)
                .map(str::to_owned),
            updated_at: entry
                .get("updatedAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
            raw: entry.clone(),
        })
    }

    pub fn from_file(value: &Value) -> PathResult<Self> {
        Ok(Self {
            kind: NodeKind::File,
            id: parse_uuid(expect_string(value, "id")?, "file id")?,
            space_id: parse_uuid(expect_string(value, "spaceId")?, "spaceId")?,
            parent_id: value
                .get("parentId")
                .and_then(Value::as_str)
                .map(|id| parse_uuid(id, "parentId"))
                .transpose()?,
            name: expect_string(value, "name")?.to_owned(),
            size_bytes: value.get("sizeBytes").and_then(Value::as_i64),
            content_type: value
                .get("contentType")
                .and_then(Value::as_str)
                .map(str::to_owned),
            updated_at: value
                .get("updatedAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
            raw: value.clone(),
        })
    }

    pub fn from_folder(value: &Value) -> PathResult<Self> {
        Ok(Self {
            kind: NodeKind::Folder,
            id: parse_uuid(expect_string(value, "id")?, "folder id")?,
            space_id: parse_uuid(expect_string(value, "spaceId")?, "spaceId")?,
            parent_id: value
                .get("parentId")
                .and_then(Value::as_str)
                .map(|id| parse_uuid(id, "parentId"))
                .transpose()?,
            name: expect_string(value, "name")?.to_owned(),
            size_bytes: None,
            content_type: None,
            updated_at: value
                .get("updatedAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
            raw: value.clone(),
        })
    }
}

pub fn parse_uuid(value: &str, field: &str) -> PathResult<Uuid> {
    Uuid::parse_str(value.trim())
        .map_err(|_| KernelError::usage(format!("invalid {field} UUID: {value}")))
}

pub fn query_string(params: &[(&str, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in params {
        serializer.append_pair(key, value);
    }
    let encoded = serializer.finish();
    if encoded.is_empty() {
        String::new()
    } else {
        format!("?{encoded}")
    }
}

pub fn encode_path_segment(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn normalize_path(path: &str) -> PathResult<Vec<String>> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return Ok(Vec::new());
    }
    let mut segments = Vec::new();
    for segment in trimmed.trim_matches('/').split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(KernelError::usage(format!("invalid remote path: {path}")));
        }
        if segment.contains('\0') || segment.contains('\\') {
            return Err(KernelError::usage(format!("invalid remote path: {path}")));
        }
        segments.push(segment.to_owned());
    }
    Ok(segments)
}

pub fn split_remote_target(target: &str) -> (Option<&str>, &str) {
    let trimmed = target.trim();
    if let Some((left, right)) = trimmed.split_once(':')
        && !left.is_empty()
        && !left.contains('/')
    {
        return (Some(left), right);
    }
    (None, trimmed)
}

pub async fn resolve_space(client: &ApiClient, reference: &str) -> PathResult<SpaceInfo> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Err(KernelError::usage("space reference must not be empty"));
    }
    if let Ok(id) = Uuid::parse_str(reference) {
        let value = client.get_json(&format!("/api/v1/spaces/{id}")).await?;
        return space_from_value(&value);
    }
    let spaces = client.get_json("/api/v1/spaces").await?;
    let Some(list) = spaces.as_array() else {
        return Err(KernelError::general("unexpected spaces response"));
    };
    let mut exact: Vec<&Value> = list
        .iter()
        .filter(|space| space.get("name").and_then(Value::as_str) == Some(reference))
        .collect();
    if exact.is_empty() {
        let lower = reference.to_lowercase();
        exact = list
            .iter()
            .filter(|space| {
                space
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| name.to_lowercase() == lower)
            })
            .collect();
    }
    match exact.len() {
        1 => space_from_value(exact[0]),
        0 => Err(KernelError::not_found(format!(
            "space not found: {reference}"
        ))),
        _ => Err(KernelError::usage(format!(
            "multiple spaces are named '{reference}'; use the space UUID instead"
        ))),
    }
}

fn is_default_alias(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "default" | "personal" | "@default"
    )
}

pub async fn resolve_default_space(
    client: &ApiClient,
    default_space: Option<&str>,
    explicit: Option<&str>,
) -> PathResult<SpaceInfo> {
    if let Some(reference) = explicit
        .map(str::trim)
        .filter(|value| !value.is_empty() && !is_default_alias(value))
    {
        return resolve_space(client, reference).await;
    }
    if let Some(default_space) = default_space
        .map(str::trim)
        .filter(|value| !value.is_empty() && !is_default_alias(value))
    {
        return resolve_space(client, default_space).await;
    }
    let spaces = client.get_json("/api/v1/spaces").await?;
    let list = spaces
        .as_array()
        .ok_or_else(|| KernelError::general("unexpected spaces response"))?;
    if let Some(personal) = list
        .iter()
        .find(|space| space.get("kind").and_then(Value::as_str) == Some("personal"))
    {
        return space_from_value(personal);
    }
    match list.as_slice() {
        [only] => space_from_value(only),
        [] => Err(KernelError::not_found(
            "no spaces are visible to this token",
        )),
        _ => Err(KernelError::usage(
            "no default space could be determined; pass --space <space> or <space>:<path>",
        )),
    }
}

fn space_from_value(value: &Value) -> PathResult<SpaceInfo> {
    Ok(SpaceInfo {
        id: parse_uuid(expect_string(value, "id")?, "space id")?,
        name: expect_string(value, "name")?.to_owned(),
        kind: value.get("kind").and_then(Value::as_str).map(str::to_owned),
        role: value.get("role").and_then(Value::as_str).map(str::to_owned),
        raw: value.clone(),
    })
}

/// Resolve a folder path (empty/root -> `folder_id = None`).
pub async fn resolve_folder_in_space(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
) -> PathResult<FolderTarget> {
    let segments = normalize_path(path)?;
    if segments.is_empty() {
        return Ok(FolderTarget {
            space_id,
            folder_id: None,
            name: "/".to_owned(),
            raw: Value::Null,
        });
    }
    let raw_path = format!("/{}", segments.join("/"));
    let request_path = format!(
        "/api/v1/spaces/{space_id}/folders/resolve?path={}",
        encode_path_segment(&raw_path)
    );
    match client.get_json(&request_path).await {
        Ok(value) => Ok(folder_from_value(space_id, value)?),
        Err(error) if error.kind == ErrorKind::NotFound => Err(KernelError::not_found(format!(
            "folder not found: {}",
            segments.join("/")
        ))),
        Err(error) => Err(error),
    }
}

fn folder_from_value(space_id: Uuid, value: Value) -> PathResult<FolderTarget> {
    let folder_id = parse_uuid(expect_string(&value, "id")?, "folder id")?;
    let name = expect_string(&value, "name")?.to_owned();
    Ok(FolderTarget {
        space_id,
        folder_id: Some(folder_id),
        name,
        raw: value,
    })
}

pub async fn list_entries(
    client: &ApiClient,
    space_id: Uuid,
    folder_id: Option<Uuid>,
) -> PathResult<Vec<Value>> {
    let path = match folder_id {
        Some(folder_id) => format!("/api/v1/folders/{folder_id}/entries"),
        None => format!("/api/v1/spaces/{space_id}/entries"),
    };
    let value = client.get_json(&path).await?;
    let entries = value
        .as_array()
        .ok_or_else(|| KernelError::general("unexpected entries response"))?;
    Ok(entries.clone())
}

/// Resolve a folder or file path inside a space.
pub async fn resolve_node_in_space(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
) -> PathResult<NodeInfo> {
    let segments = normalize_path(path)?;
    if segments.is_empty() {
        return Err(KernelError::usage(
            "path refers to the space root; expected a file or folder name",
        ));
    }
    // Fast path: folder resolution via the backend (also enforces authorization boundaries).
    let raw_path = format!("/{}", segments.join("/"));
    let folder_path = format!(
        "/api/v1/spaces/{space_id}/folders/resolve?path={}",
        encode_path_segment(&raw_path)
    );
    match client.get_json(&folder_path).await {
        Ok(value) => return NodeInfo::from_folder(&value),
        Err(error) if error.kind == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let file_name = segments
        .last()
        .ok_or_else(|| KernelError::usage("invalid remote path"))?;
    let parent_segments = &segments[..segments.len() - 1];
    let parent_id =
        if parent_segments.is_empty() {
            None
        } else {
            let parent_path = parent_segments.join("/");
            let folder = resolve_folder_in_space(client, space_id, &parent_path).await?;
            Some(folder.folder_id.ok_or_else(|| {
                KernelError::not_found(format!("folder not found: {parent_path}"))
            })?)
        };
    let entries = list_entries(client, space_id, parent_id).await?;
    let entry = entries
        .iter()
        .find(|entry| entry.get("name").and_then(Value::as_str) == Some(file_name.as_str()))
        .ok_or_else(|| KernelError::not_found(format!("path not found: {}", segments.join("/"))))?;
    NodeInfo::from_entry(entry, space_id)
}

/// Resolve any target: UUID, `<space>:<path>`, or path under the default space.
pub async fn resolve_node_any(
    client: &ApiClient,
    default_space: Option<&str>,
    target: &str,
) -> PathResult<NodeInfo> {
    let target = target.trim();
    if target.is_empty() {
        return Err(KernelError::usage("target must not be empty"));
    }
    if let Ok(id) = Uuid::parse_str(target) {
        return resolve_node_by_id(client, id).await;
    }
    let (space_ref, path) = split_remote_target(target);
    let space = resolve_default_space(client, default_space, space_ref).await?;
    resolve_node_in_space(client, space.id, path).await
}

pub async fn resolve_node_by_id(client: &ApiClient, id: Uuid) -> PathResult<NodeInfo> {
    match client.get_json(&format!("/api/v1/folders/{id}")).await {
        Ok(value) => return NodeInfo::from_folder(&value),
        Err(error) if error.kind == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let value = client.get_json(&format!("/api/v1/files/{id}")).await?;
    NodeInfo::from_file(&value)
}

pub async fn resolve_typed_node(
    client: &ApiClient,
    default_space: Option<&str>,
    target: &str,
    expected: NodeKind,
) -> PathResult<NodeInfo> {
    let node = resolve_node_any(client, default_space, target).await?;
    if node.kind != expected {
        return Err(KernelError::usage(format!(
            "target '{}' is a {}, expected {}",
            target,
            node.kind.as_str(),
            expected.as_str()
        )));
    }
    Ok(node)
}

/// Resolve a destination folder from `--dest`/positional value (UUID or path).
pub async fn resolve_dest_folder(
    client: &ApiClient,
    default_space: Option<&str>,
    dest: &str,
) -> PathResult<FolderTarget> {
    let dest = dest.trim();
    if dest.is_empty() {
        return Err(KernelError::usage("destination folder must not be empty"));
    }
    if let Ok(id) = Uuid::parse_str(dest) {
        let value = client.get_json(&format!("/api/v1/folders/{id}")).await?;
        let space_id = parse_uuid(expect_string(&value, "spaceId")?, "spaceId")?;
        return folder_from_value(space_id, value);
    }
    let (space_ref, path) = split_remote_target(dest);
    let space = resolve_default_space(client, default_space, space_ref).await?;
    resolve_folder_in_space(client, space.id, path).await
}

/// List all entries recursively under a folder (folder paths prefixed with `/`).
pub async fn list_tree_entries(
    client: &ApiClient,
    space_id: Uuid,
    folder_id: Option<Uuid>,
) -> PathResult<Vec<Value>> {
    let mut result = Vec::new();
    let mut stack = vec![(folder_id, String::new())];
    while let Some((current_id, prefix)) = stack.pop() {
        let entries = list_entries(client, space_id, current_id).await?;
        for entry in entries {
            let kind = expect_string(&entry, "kind")?.to_owned();
            let name = expect_string(&entry, "name")?.to_owned();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if kind == "folder" {
                let id = parse_uuid(expect_string(&entry, "id")?, "folder id")?;
                result.push(serde_json::json!({ "kind": "folder", "path": rel, "entry": entry }));
                stack.push((Some(id), rel));
            } else {
                result.push(serde_json::json!({ "kind": "file", "path": rel, "entry": entry }));
            }
        }
    }
    result.sort_by(|a, b| {
        a.get("path")
            .and_then(Value::as_str)
            .cmp(&b.get("path").and_then(Value::as_str))
    });
    Ok(result)
}

/// Resolve a space and path for commands taking `<space> [path]` arguments.
pub async fn resolve_space_path(
    client: &ApiClient,
    space_ref: &str,
    path: Option<&str>,
) -> PathResult<(SpaceInfo, String)> {
    let space = resolve_space(client, space_ref).await?;
    let path = path.unwrap_or("").trim().to_owned();
    Ok((space, path))
}

/// Find a direct child folder by name under `parent_id` (or space root).
pub async fn find_child_folder(
    client: &ApiClient,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> PathResult<Option<Uuid>> {
    let entries = list_entries(client, space_id, parent_id).await?;
    for entry in entries {
        if entry.get("kind").and_then(Value::as_str) == Some("folder")
            && entry.get("name").and_then(Value::as_str) == Some(name)
        {
            return Ok(Some(parse_uuid(expect_string(&entry, "id")?, "folder id")?));
        }
    }
    Ok(None)
}

/// Find or create a direct child folder. Returns its folder ID.
pub async fn ensure_child_folder(
    client: &ApiClient,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> PathResult<Uuid> {
    if let Some(id) = find_child_folder(client, space_id, parent_id, name).await? {
        return Ok(id);
    }
    let body = serde_json::json!({ "name": name, "parentId": parent_id });
    let created = client
        .post_json(&format!("/api/v1/spaces/{space_id}/folders"), &body)
        .await?;
    parse_uuid(expect_string(&created, "id")?, "folder id")
}

/// Ensure a multi-level folder path exists under the space root. Empty path
/// returns `None` (space root).
pub async fn ensure_folder_path(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
) -> PathResult<Option<Uuid>> {
    let segments = normalize_path(path)?;
    let mut parent: Option<Uuid> = None;
    for segment in segments {
        parent = Some(ensure_child_folder(client, space_id, parent, &segment).await?);
    }
    Ok(parent)
}

/// Resolve the parent folder ID for a destination directory path, creating it
/// only if `create_missing` is true.
pub async fn resolve_or_create_folder(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
    create_missing: bool,
) -> PathResult<FolderTarget> {
    let normalized = path.trim().trim_matches('/');
    if normalized.is_empty() {
        return Ok(FolderTarget {
            space_id,
            folder_id: None,
            name: "/".to_owned(),
            raw: Value::Null,
        });
    }
    match resolve_folder_in_space(client, space_id, normalized).await {
        Ok(target) => Ok(target),
        Err(error) if error.kind == ErrorKind::NotFound && create_missing => {
            let folder_id = ensure_folder_path(client, space_id, normalized).await?;
            let name = normalized
                .rsplit('/')
                .next()
                .unwrap_or(normalized)
                .to_owned();
            Ok(FolderTarget {
                space_id,
                folder_id,
                name,
                raw: Value::Null,
            })
        }
        Err(error) => Err(error),
    }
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
