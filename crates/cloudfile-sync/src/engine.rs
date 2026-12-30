//! Local sync engine backed by space snapshots and opaque-cursor changes.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use chrono::Utc;
use cloudfile_sdk::{
    error::{ErrorKind, KernelError},
    sse::{SyncEventStream, SyncNotification, connect_sync_events},
    transport::ApiClient,
};
use cloudfile_store::{
    JsonStateStore, LocalFileStampV2, STATE_FILE_NAME, SpaceSyncStateV2, StateStore, StoreError,
    StoreErrorKind, SyncNodeRecordV2, SyncStateV2,
};
use cloudfile_transfer::{
    DownloadRequest, NoopProgress, UploadMode, UploadParams, collect_local_files, download_file,
    upload_file,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::JoinSet};
use uuid::Uuid;

use crate::events::{ConflictPolicy, SyncReporter};

type SyncResult<T> = Result<T, KernelError>;

fn expect_string<'a>(value: &'a Value, field: &str) -> SyncResult<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| KernelError::general(format!("response is missing string field {field}")))
}

fn expect_i64(value: &Value, field: &str) -> SyncResult<i64> {
    value
        .get(field)
        .and_then(Value::as_i64)
        .ok_or_else(|| KernelError::general(format!("response is missing integer field {field}")))
}

fn query_string(params: &[(&str, String)]) -> String {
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

fn store_error(error: StoreError) -> KernelError {
    let kind = match error.kind {
        StoreErrorKind::Io => ErrorKind::LocalIo,
        StoreErrorKind::InvalidData => ErrorKind::Usage,
        StoreErrorKind::UnsupportedVersion => ErrorKind::Usage,
        StoreErrorKind::Cancelled => ErrorKind::General,
        StoreErrorKind::Verification => ErrorKind::Validation,
    };
    let mut converted = KernelError::new(kind, error.message);
    converted.hint = error.hint;
    converted
}

fn wrap_error(error: &KernelError, message: String) -> KernelError {
    let mut wrapped = KernelError::new(error.kind, message);
    wrapped.code = error.code.clone();
    wrapped.hint = error.hint.clone();
    wrapped.status = error.status;
    wrapped
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncedNode {
    pub kind: String,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub version_no: Option<i64>,
    pub updated_at: Option<String>,
}

impl SyncedNode {
    fn is_folder(&self) -> bool {
        self.kind == "folder"
    }

    fn from_payload(kind: &str, payload: &Value) -> SyncResult<Self> {
        let parent_id = payload
            .get("parentId")
            .and_then(Value::as_str)
            .map(|value| {
                Uuid::parse_str(value)
                    .map_err(|_| KernelError::general("sync payload has invalid parentId"))
            })
            .transpose()?;
        let blob_id = payload
            .get("blobId")
            .and_then(Value::as_str)
            .map(|value| {
                Uuid::parse_str(value)
                    .map_err(|_| KernelError::general("sync payload has invalid blobId"))
            })
            .transpose()?;
        Ok(Self {
            kind: kind.to_owned(),
            name: expect_string(payload, "name")?.to_owned(),
            parent_id,
            size_bytes: payload.get("sizeBytes").and_then(Value::as_i64),
            content_type: payload
                .get("contentType")
                .and_then(Value::as_str)
                .map(str::to_owned),
            blob_id,
            version_no: payload.get("versionNo").and_then(Value::as_i64),
            updated_at: payload
                .get("updatedAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalFileState {
    pub node_id: String,
    pub size_bytes: u64,
    pub modified_secs: u64,
    pub modified_nanos: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpaceSyncState {
    pub remote_root_id: Option<Uuid>,
    pub remote_root_path: String,
    pub generation: i64,
    pub cursor: String,
    pub last_sync_at: Option<String>,
    pub nodes: BTreeMap<String, SyncedNode>,
    pub local_files: BTreeMap<String, LocalFileState>,
}

#[derive(Debug, Clone, Default)]
pub struct SyncStateFile {
    pub spaces: BTreeMap<String, SpaceSyncState>,
}

fn state_from_store(state: SyncStateV2, path: &Path) -> SyncResult<SyncStateFile> {
    let mut spaces = BTreeMap::new();
    for (space_key, space) in state.spaces {
        let mut nodes = BTreeMap::new();
        for (id, node) in space.nodes {
            let parent_id = node
                .parent_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|_| KernelError::general("sync state has invalid parentId"))?;
            let blob_id = node
                .blob_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|_| KernelError::general("sync state has invalid blobId"))?;
            nodes.insert(
                id,
                SyncedNode {
                    kind: node.kind,
                    name: node.name,
                    parent_id,
                    size_bytes: node.size_bytes,
                    content_type: node.content_type,
                    blob_id,
                    version_no: node.version_no,
                    updated_at: node.updated_at,
                },
            );
        }
        let local_files = space
            .local_files
            .into_iter()
            .map(|(rel, stamp)| {
                (
                    rel,
                    LocalFileState {
                        node_id: stamp.node_id,
                        size_bytes: stamp.size_bytes,
                        modified_secs: stamp.modified_secs,
                        modified_nanos: stamp.modified_nanos,
                    },
                )
            })
            .collect();
        spaces.insert(
            space_key,
            SpaceSyncState {
                remote_root_id: space
                    .remote_root_id
                    .as_deref()
                    .map(Uuid::parse_str)
                    .transpose()
                    .map_err(|_| KernelError::general("sync state has invalid remoteRootId"))?,
                remote_root_path: space.remote_root_path,
                generation: space.generation,
                cursor: space.cursor,
                last_sync_at: space.last_sync_at,
                nodes,
                local_files,
            },
        );
    }
    let _ = path;
    Ok(SyncStateFile { spaces })
}

fn state_to_store(state: &SyncStateFile) -> SyncStateV2 {
    let mut spaces = BTreeMap::new();
    for (space_key, space) in &state.spaces {
        let mut nodes = BTreeMap::new();
        for (id, node) in &space.nodes {
            nodes.insert(
                id.clone(),
                SyncNodeRecordV2 {
                    node_id: id.clone(),
                    kind: node.kind.clone(),
                    name: node.name.clone(),
                    parent_id: node.parent_id.map(|value| value.to_string()),
                    size_bytes: node.size_bytes,
                    content_type: node.content_type.clone(),
                    blob_id: node.blob_id.map(|value| value.to_string()),
                    version_no: node.version_no,
                    updated_at: node.updated_at.clone(),
                },
            );
        }
        let local_files = space
            .local_files
            .iter()
            .map(|(rel, stamp)| {
                (
                    rel.clone(),
                    LocalFileStampV2 {
                        node_id: stamp.node_id.clone(),
                        size_bytes: stamp.size_bytes,
                        modified_secs: stamp.modified_secs,
                        modified_nanos: stamp.modified_nanos,
                    },
                )
            })
            .collect();
        spaces.insert(
            space_key.clone(),
            SpaceSyncStateV2 {
                space_id: space_key.clone(),
                remote_root_id: space.remote_root_id.map(|value| value.to_string()),
                remote_root_path: space.remote_root_path.clone(),
                generation: space.generation,
                cursor: space.cursor.clone(),
                last_sync_at: space.last_sync_at.clone(),
                nodes,
                local_files,
            },
        );
    }
    SyncStateV2 { version: 2, spaces }
}

fn load_state(path: &Path) -> SyncResult<SyncStateFile> {
    let store = JsonStateStore::new(path);
    let state = store.load().map_err(store_error)?;
    state_from_store(state, path)
}

fn save_state(path: &Path, state: &SyncStateFile) -> SyncResult<()> {
    JsonStateStore::new(path)
        .save(&state_to_store(state))
        .map_err(store_error)
}

fn state_path(local_dir: &Path, explicit: Option<&Path>) -> PathBuf {
    explicit
        .map(Path::to_path_buf)
        .unwrap_or_else(|| local_dir.join(STATE_FILE_NAME))
}

fn safe_join(base: &Path, relative: &str) -> SyncResult<PathBuf> {
    let mut path = base.to_path_buf();
    let mut depth = 0usize;
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(KernelError::validation(format!(
                "unsafe relative path from remote state: {relative}"
            )));
        }
        let component_path = Path::new(segment);
        let mut components = component_path.components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(_)), None) => {}
            _ => {
                return Err(KernelError::validation(format!(
                    "unsafe relative path from remote state: {relative}"
                )));
            }
        }
        path.push(segment);
        depth += 1;
    }
    if depth == 0 {
        return Err(KernelError::validation(
            "empty relative path from remote state",
        ));
    }
    Ok(path)
}

fn local_stamp(path: &Path, node_id: String) -> Option<LocalFileState> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let duration = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(LocalFileState {
        node_id,
        size_bytes: metadata.len(),
        modified_secs: duration.as_secs(),
        modified_nanos: duration.subsec_nanos(),
    })
}

fn children_index(nodes: &BTreeMap<String, SyncedNode>) -> HashMap<Option<Uuid>, Vec<String>> {
    let mut index: HashMap<Option<Uuid>, Vec<String>> = HashMap::new();
    for (id, node) in nodes {
        index.entry(node.parent_id).or_default().push(id.clone());
    }
    for list in index.values_mut() {
        list.sort_by(|a, b| {
            nodes
                .get(a)
                .map(|node| node.name.as_str())
                .cmp(&nodes.get(b).map(|node| node.name.as_str()))
                .then_with(|| a.cmp(b))
        });
    }
    index
}

/// Compute remote relative paths (relative to `root_id`, excluding root itself)
/// for all reachable descendant nodes.
fn path_map(
    nodes: &BTreeMap<String, SyncedNode>,
    root_id: Option<Uuid>,
) -> BTreeMap<String, (String, SyncedNode)> {
    let children = children_index(nodes);
    let mut result = BTreeMap::new();
    let mut queue: Vec<(Option<Uuid>, String)> = vec![(root_id, String::new())];
    let mut visited = BTreeSet::new();
    while let Some((parent, prefix)) = queue.pop() {
        let Some(child_ids) = children.get(&parent) else {
            continue;
        };
        for child_id in child_ids {
            if !visited.insert(child_id.clone()) {
                continue;
            }
            let Some(node) = nodes.get(child_id) else {
                continue;
            };
            let path = if prefix.is_empty() {
                node.name.clone()
            } else {
                format!("{prefix}/{}", node.name)
            };
            if node.is_folder() {
                queue.push((
                    Some(Uuid::parse_str(child_id).unwrap_or_default()),
                    path.clone(),
                ));
            }
            result.insert(path, (child_id.clone(), node.clone()));
        }
    }
    result
}

fn is_reset_error(error: &KernelError) -> bool {
    let message = error.message.to_ascii_lowercase();
    message.contains("sync_reset_required")
        || message.contains("http 410")
        || message.contains("cursor reset")
}

fn parse_sync_node(kind: &str, node_id: &str, payload: &Value) -> SyncResult<(String, SyncedNode)> {
    Uuid::parse_str(node_id).map_err(|_| KernelError::general("sync entry has invalid nodeId"))?;
    Ok((node_id.to_owned(), SyncedNode::from_payload(kind, payload)?))
}

async fn fetch_snapshot(
    client: &ApiClient,
    space_id: Uuid,
) -> SyncResult<(BTreeMap<String, SyncedNode>, i64, String)> {
    let mut nodes = BTreeMap::new();
    let mut page_token: Option<String> = None;
    let mut pages = 0usize;
    let (generation, cursor) = loop {
        pages += 1;
        if pages > 10_000 {
            return Err(KernelError::general(
                "snapshot pagination exceeded safety limit",
            ));
        }
        let mut params = vec![("limit", "1000".to_owned())];
        if let Some(token) = page_token.as_deref() {
            params.push(("pageToken", token.to_owned()));
        }
        let path = format!(
            "/api/v1/spaces/{space_id}/sync/snapshot{}",
            query_string(&params)
        );
        let value = client.get_json(&path).await?;
        let generation = expect_i64(&value, "generation")?;
        let cursor = expect_string(&value, "cursor")?.to_owned();
        for entry in value
            .get("entries")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = expect_string(entry, "kind")?;
            let node_id = expect_string(entry, "nodeId")?;
            let payload = entry
                .get("payload")
                .ok_or_else(|| KernelError::general("snapshot entry is missing payload"))?;
            let (key, node) = parse_sync_node(kind, node_id, payload)?;
            nodes.insert(key, node);
        }
        match value
            .get("nextPageToken")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
        {
            Some(token) => page_token = Some(token.to_owned()),
            None => break (generation, cursor),
        }
    };
    Ok((nodes, generation, cursor))
}

/// Apply incremental changes from `cursor` to `nodes`. Returns `Ok(None)` when
/// the server reports `410 sync_reset_required` (caller should resnapshot).
async fn apply_changes(
    client: &ApiClient,
    space_id: Uuid,
    nodes: &mut BTreeMap<String, SyncedNode>,
    initial_cursor: &str,
) -> SyncResult<Option<(i64, String)>> {
    let mut cursor = initial_cursor.to_owned();
    let mut pages = 0usize;
    let (generation, final_cursor) = loop {
        pages += 1;
        if pages > 10_000 {
            return Err(KernelError::general(
                "changes pagination exceeded safety limit",
            ));
        }
        let path = format!(
            "/api/v1/spaces/{space_id}/changes{}",
            query_string(&[("cursor", cursor.clone()), ("limit", "1000".to_owned()),])
        );
        let value = match client.get_json(&path).await {
            Ok(value) => value,
            Err(error) if is_reset_error(&error) => return Ok(None),
            Err(error) => return Err(error),
        };
        let generation = expect_i64(&value, "generation")?;
        for change in value
            .get("changes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let operation = expect_string(change, "operation")?;
            let kind = expect_string(change, "kind")?;
            let node_id = expect_string(change, "nodeId")?;
            match operation {
                "delete" => {
                    nodes.remove(node_id);
                }
                "upsert" => {
                    if let Some(payload) = change.get("payload").filter(|value| !value.is_null()) {
                        let (key, node) = parse_sync_node(kind, node_id, payload)?;
                        nodes.insert(key, node);
                    }
                }
                _ => {}
            }
        }
        let next_cursor = expect_string(&value, "nextCursor")?.to_owned();
        let has_more = value
            .get("hasMore")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !has_more {
            break (generation, next_cursor);
        }
        cursor = next_cursor;
    };
    Ok(Some((generation, final_cursor)))
}

fn parent_dir(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent.to_owned(),
        None => String::new(),
    }
}

fn file_name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[allow(clippy::too_many_arguments)]
fn summary_json(
    space_id: Uuid,
    local_dir: &Path,
    state_path: &Path,
    dry_run: bool,
    cursor: &str,
    downloaded: &[String],
    skipped_files: usize,
    deleted: &[String],
) -> Value {
    json!({
        "spaceId": space_id,
        "localDir": local_dir.display().to_string(),
        "stateFile": state_path.display().to_string(),
        "dryRun": dry_run,
        "cursor": cursor,
        "downloaded": downloaded,
        "downloadedCount": downloaded.len(),
        "skippedFiles": skipped_files,
        "deleted": deleted,
        "deletedCount": deleted.len(),
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn pull(
    client: &ApiClient,
    reporter: &dyn SyncReporter,
    default_space: Option<&str>,
    space_ref: &str,
    local_dir: &Path,
    explicit_state: Option<&Path>,
    delete: bool,
    dry_run: bool,
    reset: bool,
) -> SyncResult<Value> {
    let space = resolve_default_space(client, default_space, Some(space_ref)).await?;
    let state_path = state_path(local_dir, explicit_state);
    let mut state = if reset {
        SyncStateFile::default()
    } else {
        load_state(&state_path)?
    };
    let existing = state
        .spaces
        .get(&space.id.to_string())
        .cloned()
        .unwrap_or_default();
    let root_id = existing.remote_root_id;
    let root_path = if existing.remote_root_path.trim().is_empty() {
        "/".to_owned()
    } else {
        existing.remote_root_path.clone()
    };

    let (new_nodes, generation, cursor) = if !existing.cursor.is_empty() && existing.generation > 0
    {
        let mut nodes = existing.nodes.clone();
        match apply_changes(client, space.id, &mut nodes, &existing.cursor).await? {
            Some((generation, cursor)) => (nodes, generation, cursor),
            None => {
                reporter.note("sync cursor reset required; rebuilding from snapshot");
                fetch_snapshot(client, space.id).await?
            }
        }
    } else {
        fetch_snapshot(client, space.id).await?
    };

    let remote_map = path_map(&new_nodes, root_id);
    let previous_map = path_map(&existing.nodes, root_id);
    let mut local_files = existing.local_files.clone();
    let mut downloaded = Vec::new();
    let mut skipped_files = 0usize;
    let mut deleted_rel = Vec::new();

    // Create remote folder structure locally.
    for (rel, (_, node)) in &remote_map {
        if node.is_folder() && !dry_run {
            let dir = safe_join(local_dir, rel)?;
            tokio::fs::create_dir_all(&dir).await?;
        }
    }

    for (rel, (node_id, node)) in &remote_map {
        if node.is_folder() {
            continue;
        }
        let local_path = safe_join(local_dir, rel)?;
        let stamp = local_stamp(&local_path, node_id.clone());
        let expected_size = node.size_bytes.map(|size| size.max(0) as u64);
        let prev = previous_map.get(rel);
        let prev_local = existing.local_files.get(rel);
        let remote_unchanged = prev.is_some_and(|(prev_id, prev_node)| {
            prev_id == node_id
                && prev_node.blob_id == node.blob_id
                && prev_node.updated_at == node.updated_at
                && prev_node.size_bytes == node.size_bytes
        });
        let local_unchanged = match (&stamp, prev_local) {
            (Some(stamp), Some(prev_local)) => stamp == prev_local,
            _ => false,
        };
        if remote_unchanged
            && local_unchanged
            && stamp
                .as_ref()
                .is_some_and(|stamp| Some(stamp.size_bytes) == expected_size)
        {
            skipped_files += 1;
            continue;
        }
        if dry_run {
            downloaded.push(rel.clone());
            continue;
        }
        if let Some(parent) = local_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let tmp = local_path.with_extension(format!(
            "{}.cloudfile-part",
            local_path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
        ));
        let content_path = format!("/api/v1/files/{node_id}/content");
        let outcome = download_file(
            client,
            &DownloadRequest {
                path_or_url: &content_path,
                output: &tmp,
                resume: false,
                expected_size,
                label: rel,
            },
            &NoopProgress,
            None,
        )
        .await?;
        if tokio::fs::try_exists(&local_path).await.unwrap_or(false) {
            let _ = tokio::fs::remove_file(&local_path).await;
        }
        tokio::fs::rename(&tmp, &local_path)
            .await
            .map_err(|error| {
                KernelError::local_io(format!(
                    "cannot move downloaded file into {}: {error}",
                    local_path.display()
                ))
            })?;
        if let Some(stamp) = local_stamp(&local_path, node_id.clone()) {
            local_files.insert(rel.clone(), stamp);
        }
        reporter.progress(&format!("downloaded {rel} ({} bytes)", outcome.total_bytes));
        downloaded.push(rel.clone());
    }

    // Build target set for delete-local handling.
    let new_paths: BTreeSet<&String> = remote_map.keys().collect();
    if delete {
        let mut dirs_to_remove = Vec::new();
        for (rel, (_, prev_node)) in &previous_map {
            if new_paths.contains(rel) {
                continue;
            }
            if prev_node.is_folder() {
                dirs_to_remove.push(rel.clone());
            } else {
                let local_path = safe_join(local_dir, rel)?;
                if !dry_run && tokio::fs::try_exists(&local_path).await.unwrap_or(false) {
                    tokio::fs::remove_file(&local_path).await?;
                }
                if !remote_map.contains_key(rel) {
                    deleted_rel.push(rel.clone());
                }
            }
        }
        dirs_to_remove.sort_by_key(|path| std::cmp::Reverse(path.matches('/').count()));
        for rel in dirs_to_remove {
            // Never delete a directory that is now present remotely (type change).
            if remote_map.contains_key(&rel) {
                continue;
            }
            let local_path = safe_join(local_dir, &rel)?;
            if !dry_run && tokio::fs::try_exists(&local_path).await.unwrap_or(false) {
                let _ = tokio::fs::remove_dir_all(&local_path).await;
            }
            deleted_rel.push(rel);
        }
        local_files.retain(|rel, _| remote_map.contains_key(rel));
    }

    if dry_run {
        return Ok(summary_json(
            space.id,
            local_dir,
            &state_path,
            true,
            &cursor,
            &downloaded,
            skipped_files,
            &deleted_rel,
        ));
    }

    state.spaces.insert(
        space.id.to_string(),
        SpaceSyncState {
            remote_root_id: root_id,
            remote_root_path: root_path,
            generation,
            cursor: cursor.clone(),
            last_sync_at: Some(Utc::now().to_rfc3339()),
            nodes: new_nodes,
            local_files,
        },
    );
    save_state(&state_path, &state)?;

    Ok(summary_json(
        space.id,
        local_dir,
        &state_path,
        false,
        &cursor,
        &downloaded,
        skipped_files,
        &deleted_rel,
    ))
}

#[derive(Debug, Clone)]
enum UploadAction {
    Create,
    Update(Uuid),
    ConflictSkip,
    SkipUnchanged,
    SkipRemoteNewer,
}

#[derive(Debug, Clone)]
struct UploadPlan {
    local_path: PathBuf,
    rel_path: String,
    parent_id: Option<Uuid>,
    remote_name: Option<String>,
    target_file_id: Option<Uuid>,
    action: UploadAction,
    stamp: Option<LocalFileState>,
}

#[allow(clippy::too_many_arguments)]
pub async fn push(
    client: &ApiClient,
    _reporter: &dyn SyncReporter,
    default_space: Option<&str>,
    space_ref: &str,
    local_dir: &Path,
    dest: Option<&str>,
    explicit_state: Option<&Path>,
    conflict: ConflictPolicy,
    delete: bool,
    transfers: usize,
    dry_run: bool,
) -> SyncResult<Value> {
    let metadata = tokio::fs::metadata(local_dir).await.map_err(|error| {
        KernelError::local_io(format!(
            "cannot read local directory {}: {error}",
            local_dir.display()
        ))
    })?;
    if !metadata.is_dir() {
        return Err(KernelError::usage(format!(
            "{} is not a directory",
            local_dir.display()
        )));
    }
    let space = resolve_default_space(client, default_space, Some(space_ref)).await?;
    let state_path = state_path(local_dir, explicit_state);
    let mut state = load_state(&state_path)?;
    let space_key = space.id.to_string();
    let existing = state.spaces.get(&space_key).cloned().unwrap_or_default();

    let (root_id, root_path, previous) = if let Some(dest) = dest {
        let normalized = dest.trim().trim_matches('/').to_owned();
        let target = match resolve_folder_in_space(client, space.id, &normalized).await {
            Ok(target) => target,
            Err(error) if error.kind == ErrorKind::NotFound && !dry_run => {
                resolve_or_create_folder(client, space.id, &normalized, true).await?
            }
            Err(error) => return Err(error),
        };
        let root_path = if normalized.is_empty() {
            "/".to_owned()
        } else {
            normalized
        };
        let previous = if existing.remote_root_id == target.folder_id
            && existing.remote_root_path == root_path
            && !existing.cursor.is_empty()
        {
            existing.clone()
        } else {
            SpaceSyncState::default()
        };
        (target.folder_id, root_path, previous)
    } else if existing.remote_root_id.is_some()
        || existing.remote_root_path != "/" && !existing.remote_root_path.is_empty()
    {
        let root_path = if existing.remote_root_path.trim().is_empty() {
            "/".to_owned()
        } else {
            existing.remote_root_path.clone()
        };
        (existing.remote_root_id, root_path, existing.clone())
    } else {
        (None, "/".to_owned(), existing.clone())
    };

    let (all_nodes, _, _) = fetch_snapshot(client, space.id).await?;
    if let Some(root_id) = root_id
        && !all_nodes
            .get(&root_id.to_string())
            .is_some_and(|node| node.is_folder())
    {
        return Err(KernelError::not_found(
            "sync destination folder no longer exists; pass --dest or clear the state file",
        ));
    }
    let mut remote_map = path_map(&all_nodes, root_id);
    let previous_map = path_map(&previous.nodes, root_id);

    let mut local_files_list = collect_local_files(local_dir)?;
    let state_rel = state_path
        .strip_prefix(local_dir)
        .ok()
        .map(|path| path.to_string_lossy().replace('\\', "/"));
    local_files_list.retain(|(_, rel)| {
        rel != STATE_FILE_NAME
            && Some(rel) != state_rel.as_ref()
            && !rel.ends_with(".cloudfile-part")
    });

    let mut local_file_set = BTreeSet::new();
    let mut local_dir_set = BTreeSet::new();
    for (_, rel) in &local_files_list {
        local_file_set.insert(rel.clone());
        let mut current = parent_dir(rel);
        while !current.is_empty() {
            local_dir_set.insert(current.clone());
            current = parent_dir(&current);
        }
    }

    let mut working_nodes = all_nodes;
    let mut created_dirs = Vec::new();
    let mut dirs: Vec<String> = local_dir_set.iter().cloned().collect();
    dirs.sort_by_key(|path| path.matches('/').count());
    for rel_dir in dirs {
        if let Some((_, node)) = remote_map.get(&rel_dir) {
            if node.is_folder() {
                continue;
            }
            return Err(KernelError::conflict(format!(
                "remote path '{rel_dir}' is a file, but local path is a directory"
            )));
        }
        if dry_run {
            created_dirs.push(rel_dir);
            continue;
        }
        let parent_path = parent_dir(&rel_dir);
        let parent_uuid = if parent_path.is_empty() {
            root_id
        } else {
            let Some((parent_id, _)) = remote_map.get(&parent_path) else {
                return Err(KernelError::general(format!(
                    "parent folder missing for {rel_dir}"
                )));
            };
            Some(Uuid::parse_str(parent_id).map_err(|_| {
                KernelError::general(format!("invalid remote folder id for {parent_path}"))
            })?)
        };
        let name = file_name_of(&rel_dir);
        let folder_id = ensure_child_folder(client, space.id, parent_uuid, name).await?;
        let key = folder_id.to_string();
        working_nodes.insert(
            key.clone(),
            SyncedNode {
                kind: "folder".to_owned(),
                name: name.to_owned(),
                parent_id: parent_uuid,
                size_bytes: None,
                content_type: None,
                blob_id: None,
                version_no: None,
                updated_at: None,
            },
        );
        remote_map.insert(
            rel_dir.clone(),
            (
                key,
                SyncedNode {
                    kind: "folder".to_owned(),
                    name: name.to_owned(),
                    parent_id: parent_uuid,
                    size_bytes: None,
                    content_type: None,
                    blob_id: None,
                    version_no: None,
                    updated_at: None,
                },
            ),
        );
        created_dirs.push(rel_dir);
    }

    let mut local_files_state = previous.local_files.clone();
    let mut plans: Vec<UploadPlan> = Vec::new();
    let mut skipped_unchanged = Vec::new();
    let mut skipped_conflicts = Vec::new();
    let mut skipped_remote_newer = Vec::new();

    for (local_path, rel) in &local_files_list {
        let local_meta = std::fs::metadata(local_path).map_err(|error| {
            KernelError::local_io(format!("cannot stat {}: {error}", local_path.display()))
        })?;
        let local_size = local_meta.len();
        let stamp_node_id = remote_map
            .get(rel)
            .map(|(id, _)| id.clone())
            .or_else(|| {
                previous
                    .local_files
                    .get(rel)
                    .map(|stamp| stamp.node_id.clone())
            })
            .unwrap_or_default();
        let stamp = local_stamp(local_path, stamp_node_id);
        let parent_path = parent_dir(rel);
        let parent_uuid: Option<Uuid> = if parent_path.is_empty() {
            root_id
        } else {
            match remote_map.get(&parent_path) {
                Some((id, _)) => Some(Uuid::parse_str(id).map_err(|_| {
                    KernelError::general(format!("invalid remote folder id for {parent_path}"))
                })?),
                None if dry_run => None,
                None => {
                    return Err(KernelError::general(format!(
                        "parent folder missing for {rel} ({parent_path})"
                    )));
                }
            }
        };
        let remote = remote_map.get(rel).filter(|(_, node)| !node.is_folder());
        let prev_remote = previous_map.get(rel);
        let prev_local = previous.local_files.get(rel);
        let local_changed = match (&stamp, prev_local) {
            (Some(stamp), Some(prev)) => stamp != prev,
            _ => true,
        };

        let action =
            if let Some((remote_id, remote_node)) = remote {
                let remote_changed = prev_remote.is_none_or(|(prev_id, prev_node)| {
                    prev_id != remote_id
                        || prev_node.blob_id != remote_node.blob_id
                        || prev_node.updated_at != remote_node.updated_at
                        || prev_node.size_bytes != remote_node.size_bytes
                });
                if !remote_changed && !local_changed {
                    UploadAction::SkipUnchanged
                } else if remote_changed && !local_changed {
                    UploadAction::SkipRemoteNewer
                } else if !remote_changed && local_changed {
                    UploadAction::Update(Uuid::parse_str(remote_id).map_err(|_| {
                        KernelError::general("remote file id is invalid in sync state")
                    })?)
                } else {
                    match conflict {
                        ConflictPolicy::Skip => UploadAction::ConflictSkip,
                        ConflictPolicy::Overwrite => {
                            UploadAction::Update(Uuid::parse_str(remote_id).map_err(|_| {
                                KernelError::general("remote file id is invalid in sync state")
                            })?)
                        }
                        ConflictPolicy::Rename => UploadAction::Create,
                    }
                }
            } else {
                UploadAction::Create
            };

        match &action {
            UploadAction::SkipUnchanged => {
                skipped_unchanged.push(rel.clone());
                if let Some(stamp) = stamp {
                    local_files_state.insert(rel.clone(), stamp);
                }
            }
            UploadAction::SkipRemoteNewer => {
                skipped_remote_newer.push(rel.clone());
            }
            UploadAction::ConflictSkip => {
                skipped_conflicts.push(rel.clone());
            }
            UploadAction::Create | UploadAction::Update(_) => {
                let mut remote_name = None;
                if matches!(action, UploadAction::Create)
                    && conflict == ConflictPolicy::Rename
                    && remote.is_some()
                {
                    remote_name = Some(rename_for_conflict(rel, &remote_map, &local_file_set));
                }
                let target_file_id = match action {
                    UploadAction::Update(id) => Some(id),
                    _ => None,
                };
                plans.push(UploadPlan {
                    local_path: local_path.clone(),
                    rel_path: rel.clone(),
                    parent_id: parent_uuid,
                    remote_name,
                    target_file_id,
                    action,
                    stamp,
                });
                let _ = local_size;
            }
        }
    }

    // Plan remote deletions (only previously tracked paths, only with --delete).
    let mut delete_files: Vec<(String, Uuid)> = Vec::new();
    let mut delete_folders: Vec<(String, Uuid)> = Vec::new();
    if delete {
        let mut folder_candidates: Vec<(String, Uuid)> = Vec::new();
        let mut file_candidates: Vec<(String, Uuid)> = Vec::new();
        for (rel, (id, prev_node)) in &previous_map {
            if local_file_set.contains(rel) || local_dir_set.contains(rel) {
                continue;
            }
            let Some((current_id, current_node)) = remote_map.get(rel) else {
                continue;
            };
            if current_id != id || current_node.kind != prev_node.kind {
                continue;
            }
            let Ok(uuid) = Uuid::parse_str(current_id) else {
                continue;
            };
            if current_node.is_folder() {
                folder_candidates.push((rel.clone(), uuid));
            } else {
                file_candidates.push((rel.clone(), uuid));
            }
        }
        folder_candidates.sort_by_key(|(path, _)| std::cmp::Reverse(path.matches('/').count()));
        let mut deleted_folder_prefixes: Vec<String> = Vec::new();
        for (rel, id) in folder_candidates {
            let has_local_descendant = local_file_set
                .iter()
                .chain(local_dir_set.iter())
                .any(|local| local.starts_with(&format!("{rel}/")));
            if has_local_descendant {
                continue;
            }
            deleted_folder_prefixes.push(format!("{rel}/"));
            delete_folders.push((rel, id));
        }
        for (rel, id) in file_candidates {
            if deleted_folder_prefixes
                .iter()
                .any(|prefix| rel.starts_with(prefix))
            {
                continue;
            }
            delete_files.push((rel, id));
        }
    }

    let mut uploaded = Vec::new();
    let mut updated = Vec::new();
    let mut uploaded_file_ids = Vec::new();
    let mut deleted = Vec::new();
    let mut first_error: Option<KernelError> = None;
    let mut created_remote_dirs = created_dirs.clone();

    if dry_run {
        for dir in &created_dirs {
            created_remote_dirs.push(dir.clone());
        }
        let upload_plan_json: Vec<Value> = plans
            .iter()
            .map(|plan| {
                json!({
                    "path": plan.rel_path,
                    "action": match plan.action {
                        UploadAction::Create => "create",
                        UploadAction::Update(_) => "update-version",
                        _ => "upload",
                    },
                    "name": plan.remote_name,
                })
            })
            .collect();
        let delete_json: Vec<String> = delete_folders
            .iter()
            .chain(delete_files.iter())
            .map(|(rel, _)| rel.clone())
            .collect();
        return Ok(json!({
            "spaceId": space.id,
            "localDir": local_dir.display().to_string(),
            "remoteRoot": root_path,
            "stateFile": state_path.display().to_string(),
            "dryRun": true,
            "createdDirs": created_remote_dirs,
            "uploads": upload_plan_json,
            "skippedUnchanged": skipped_unchanged,
            "skippedRemoteNewer": skipped_remote_newer,
            "skippedConflicts": skipped_conflicts,
            "deletes": delete_json,
        }));
    }

    if !plans.is_empty() {
        let plan_count = plans.len();
        let concurrency = transfers.clamp(1, 16);
        let semaphore = Arc::new(Semaphore::new(concurrency));
        let mut tasks = JoinSet::new();
        for plan in plans {
            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| KernelError::general("sync upload semaphore closed"))?;
            let client = client.clone();

            let space_id = space.id;
            let part_concurrency = if plan_count == 1 {
                transfers.clamp(1, 16)
            } else {
                1
            };
            tasks.spawn(async move {
                let _permit = permit;
                let params = UploadParams {
                    space_id,
                    parent_id: plan.parent_id,
                    name: plan.remote_name.clone(),
                    content_type: None,
                    target_file_id: plan.target_file_id,
                    resume: None,
                    mode: UploadMode::Auto,
                    transfers: part_concurrency,
                };
                let result =
                    upload_file(&client, &plan.local_path, &params, &NoopProgress, None).await;
                (plan, result)
            });
        }
        while let Some(result) = tasks.join_next().await {
            match result {
                Ok((plan, Ok(uploaded_file))) => {
                    if matches!(plan.action, UploadAction::Update(_)) {
                        updated.push(plan.rel_path.clone());
                    } else {
                        uploaded.push(plan.rel_path.clone());
                    }
                    uploaded_file_ids.push(uploaded_file.file_id);
                    if let Some(mut stamp) = plan.stamp {
                        stamp.node_id = uploaded_file.file_id.to_string();
                        local_files_state.insert(plan.rel_path.clone(), stamp);
                    }
                }
                Ok((plan, Err(error))) => {
                    if first_error.is_none() {
                        first_error = Some(wrap_error(
                            &error,
                            format!("upload failed for {}: {error}", plan.rel_path),
                        ));
                    }
                    tasks.abort_all();
                }
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(KernelError::general(format!(
                            "sync upload worker failed: {error}"
                        )));
                    }
                    tasks.abort_all();
                }
            }
        }
    }

    if first_error.is_none() {
        for (rel, id) in &delete_files {
            match client.delete_json(&format!("/api/v1/files/{id}")).await {
                Ok(_) => {
                    deleted.push(rel.clone());
                    local_files_state.remove(rel);
                }
                Err(error) => {
                    first_error = Some(wrap_error(
                        &error,
                        format!("delete failed for {rel}: {error}"),
                    ));
                    break;
                }
            }
        }
    }
    if first_error.is_none() {
        for (rel, id) in &delete_folders {
            match client.delete_json(&format!("/api/v1/folders/{id}")).await {
                Ok(_) => {
                    deleted.push(rel.clone());
                    let prefix = format!("{rel}/");
                    local_files_state.retain(|path, _| !path.starts_with(&prefix) && path != rel);
                }
                Err(error) => {
                    first_error = Some(wrap_error(
                        &error,
                        format!("delete failed for {rel}: {error}"),
                    ));
                    break;
                }
            }
        }
    }

    // Refresh snapshot after mutations to keep cursor/nodes authoritative.
    let (fresh_nodes, generation, cursor) = fetch_snapshot(client, space.id).await?;
    state.spaces.insert(
        space_key,
        SpaceSyncState {
            remote_root_id: root_id,
            remote_root_path: root_path.clone(),
            generation,
            cursor: cursor.clone(),
            last_sync_at: Some(Utc::now().to_rfc3339()),
            nodes: fresh_nodes,
            local_files: local_files_state,
        },
    );
    save_state(&state_path, &state)?;

    let summary = json!({
        "spaceId": space.id,
        "localDir": local_dir.display().to_string(),
        "remoteRoot": root_path,
        "stateFile": state_path.display().to_string(),
        "dryRun": false,
        "createdDirs": created_remote_dirs,
        "uploaded": uploaded,
        "updated": updated,
        "uploadedFileIds": uploaded_file_ids,
        "skippedUnchanged": skipped_unchanged,
        "skippedRemoteNewer": skipped_remote_newer,
        "skippedConflicts": skipped_conflicts,
        "deleted": deleted,
        "cursor": cursor,
    });
    if let Some(error) = first_error {
        return Err(wrap_error(
            &error,
            format!("{error} (partial progress was saved when possible)"),
        ));
    }
    Ok(summary)
}

fn rename_for_conflict(
    rel: &str,
    remote_map: &BTreeMap<String, (String, SyncedNode)>,
    local_file_set: &BTreeSet<String>,
) -> String {
    let parent = parent_dir(rel);
    let name = file_name_of(rel);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, Some(ext)),
        _ => (name, None),
    };
    for counter in 1..10_000 {
        let candidate_name = match extension {
            Some(ext) => format!("{stem} (sync conflict {counter}).{ext}"),
            None => format!("{stem} (sync conflict {counter})"),
        };
        let candidate = if parent.is_empty() {
            candidate_name.clone()
        } else {
            format!("{parent}/{candidate_name}")
        };
        if !remote_map.contains_key(&candidate) && !local_file_set.contains(&candidate) {
            return candidate_name;
        }
    }
    match extension {
        Some(ext) => format!("{stem} (sync conflict).{ext}"),
        None => format!("{stem} (sync conflict)"),
    }
}

pub async fn status(
    space_id: Uuid,
    local_dir: &Path,
    explicit_state: Option<&Path>,
) -> SyncResult<Value> {
    let state_path = state_path(local_dir, explicit_state);
    if !state_path.exists() {
        return Err(KernelError::not_found(format!(
            "sync state file not found: {} (run `sync pull` first)",
            state_path.display()
        )));
    }
    let state = load_state(&state_path)?;
    let Some(space) = state.spaces.get(&space_id.to_string()) else {
        return Err(KernelError::not_found(format!(
            "space {space_id} is not tracked in {}",
            state_path.display()
        )));
    };
    Ok(json!({
        "spaceId": space_id,
        "localDir": local_dir.display().to_string(),
        "stateFile": state_path.display().to_string(),
        "remoteRootId": space.remote_root_id,
        "remoteRootPath": if space.remote_root_path.is_empty() { "/" } else { &space.remote_root_path },
        "generation": space.generation,
        "cursor": space.cursor,
        "lastSyncAt": space.last_sync_at,
        "trackedNodes": space.nodes.len(),
        "trackedLocalFiles": space.local_files.len(),
    }))
}

#[allow(clippy::too_many_arguments)]
pub async fn watch(
    client: &ApiClient,
    reporter: &dyn SyncReporter,
    default_space: Option<&str>,
    space_ref: &str,
    local_dir: &Path,
    explicit_state: Option<&Path>,
    interval_seconds: u64,
    once: bool,
    delete: bool,
) -> SyncResult<Value> {
    let mut cycles = 0u64;
    let mut last_summary = Value::Null;
    let interval = Duration::from_secs(interval_seconds.clamp(1, 3600));
    let mut next_poll = tokio::time::Instant::now();
    let mut sse_wake = false;
    let mut sse_stream: Option<SyncEventStream> = None;
    let mut sse_enabled = !once;
    let mut sse_warned = false;

    loop {
        if tokio::time::Instant::now() >= next_poll || sse_wake {
            if sse_wake {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            match pull(
                client,
                reporter,
                default_space,
                space_ref,
                local_dir,
                explicit_state,
                delete,
                false,
                false,
            )
            .await
            {
                Ok(summary) => {
                    cycles += 1;
                    last_summary = summary;
                    reporter.info(&format!(
                        "sync cycle {cycles}: downloaded {} file(s), skipped {}, deleted {}",
                        last_summary
                            .get("downloadedCount")
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                        last_summary
                            .get("skippedFiles")
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                        last_summary
                            .get("deletedCount")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                    ));
                }
                Err(error) => {
                    if cycles == 0 {
                        return Err(error);
                    }
                    reporter.note(&format!("warning: sync cycle failed: {error}"));
                }
            }
            next_poll = tokio::time::Instant::now() + interval;
            sse_wake = false;
        }
        if once {
            break;
        }
        if sse_enabled && sse_stream.is_none() {
            match connect_sync_events(client, None).await {
                Ok(stream) => {
                    sse_stream = Some(stream);
                }
                Err(error) => {
                    if !sse_warned {
                        reporter.note(&format!(
                            "warning: sync events SSE unavailable; falling back to polling: {error}"
                        ));
                        sse_warned = true;
                    }
                    sse_enabled = false;
                }
            }
        }
        let wait = next_poll.saturating_duration_since(tokio::time::Instant::now());
        enum WatchWake {
            Poll,
            CtrlC,
            Event(SyncResult<Option<SyncNotification>>),
        }
        let wake = if let Some(stream) = sse_stream.as_mut() {
            tokio::select! {
                _ = tokio::time::sleep(wait) => WatchWake::Poll,
                _ = tokio::signal::ctrl_c() => WatchWake::CtrlC,
                result = stream.next_event(None) => WatchWake::Event(result),
            }
        } else {
            tokio::select! {
                _ = tokio::time::sleep(wait) => WatchWake::Poll,
                _ = tokio::signal::ctrl_c() => WatchWake::CtrlC,
            }
        };
        match wake {
            WatchWake::Poll => {}
            WatchWake::CtrlC => {
                reporter.note("sync watch stopped");
                break;
            }
            WatchWake::Event(Ok(Some(
                SyncNotification::Change { .. }
                | SyncNotification::AccessChanged { .. }
                | SyncNotification::Resync { .. },
            ))) => {
                sse_wake = true;
            }
            WatchWake::Event(Ok(None) | Err(_)) => {
                if !sse_warned {
                    reporter.note("warning: sync events SSE disconnected; falling back to polling");
                    sse_warned = true;
                }
                sse_stream = None;
                sse_enabled = false;
            }
        }
    }
    Ok(json!({
        "cycles": cycles,
        "stopped": !once || cycles > 0,
        "lastSummary": last_summary,
    }))
}

struct SpaceInfo {
    id: Uuid,
}

struct FolderTarget {
    folder_id: Option<Uuid>,
}

fn parse_uuid(value: &str, label: &str) -> SyncResult<Uuid> {
    Uuid::parse_str(value).map_err(|_| KernelError::general(format!("invalid {label}: {value}")))
}

async fn resolve_space(client: &ApiClient, reference: &str) -> SyncResult<SpaceInfo> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Err(KernelError::usage("space reference must not be empty"));
    }
    if let Ok(id) = Uuid::parse_str(reference) {
        let value = client.get_json(&format!("/api/v1/spaces/{id}")).await?;
        return Ok(SpaceInfo {
            id: parse_uuid(expect_string(&value, "id")?, "space id")?,
        });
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
        1 => Ok(SpaceInfo {
            id: parse_uuid(expect_string(exact[0], "id")?, "space id")?,
        }),
        0 => Err(KernelError::not_found(format!(
            "space not found: {reference}"
        ))),
        _ => Err(KernelError::usage(format!(
            "multiple spaces are named '{reference}'; use the space UUID instead"
        ))),
    }
}

async fn resolve_default_space(
    client: &ApiClient,
    default_space: Option<&str>,
    explicit: Option<&str>,
) -> SyncResult<SpaceInfo> {
    if let Some(reference) = explicit.map(str::trim).filter(|value| !value.is_empty()) {
        return resolve_space(client, reference).await;
    }
    if let Some(default_space) = default_space
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return resolve_space(client, default_space).await;
    }
    let spaces = client.get_json("/api/v1/spaces").await?;
    let list = spaces
        .as_array()
        .ok_or_else(|| KernelError::general("unexpected spaces response"))?;
    match list.as_slice() {
        [only] => Ok(SpaceInfo {
            id: parse_uuid(expect_string(only, "id")?, "space id")?,
        }),
        [] => Err(KernelError::not_found(
            "no spaces are visible to this token",
        )),
        _ => Err(KernelError::usage(
            "no default space configured; pass <space> / <space>:<path> or run `cloudfile-cli config set --default-space <id-or-name>`",
        )),
    }
}

async fn resolve_folder_in_space(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
) -> SyncResult<FolderTarget> {
    let normalized = path.trim().trim_matches('/');
    if normalized.is_empty() {
        return Ok(FolderTarget { folder_id: None });
    }
    let raw_path = format!("/{normalized}");
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("path", &raw_path)
        .finish();
    let request_path = format!("/api/v1/spaces/{space_id}/folders/resolve?{query}");
    match client.get_json(&request_path).await {
        Ok(value) => Ok(FolderTarget {
            folder_id: Some(parse_uuid(expect_string(&value, "id")?, "folder id")?),
        }),
        Err(error) if error.kind == ErrorKind::NotFound => Err(KernelError::not_found(format!(
            "folder not found: {normalized}"
        ))),
        Err(error) => Err(error),
    }
}

async fn find_child_folder(
    client: &ApiClient,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> SyncResult<Option<Uuid>> {
    let path = match parent_id {
        Some(parent_id) => format!("/api/v1/folders/{parent_id}/entries"),
        None => format!("/api/v1/spaces/{space_id}/entries"),
    };
    let value = client.get_json(&path).await?;
    let entries = value
        .as_array()
        .ok_or_else(|| KernelError::general("unexpected entries response"))?;
    for entry in entries {
        if entry.get("kind").and_then(Value::as_str) == Some("folder")
            && entry.get("name").and_then(Value::as_str) == Some(name)
        {
            return Ok(Some(parse_uuid(expect_string(entry, "id")?, "folder id")?));
        }
    }
    Ok(None)
}

async fn ensure_child_folder(
    client: &ApiClient,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> SyncResult<Uuid> {
    if let Some(id) = find_child_folder(client, space_id, parent_id, name).await? {
        return Ok(id);
    }
    let body = json!({ "name": name, "parentId": parent_id });
    let created = client
        .post_json(&format!("/api/v1/spaces/{space_id}/folders"), &body)
        .await?;
    parse_uuid(expect_string(&created, "id")?, "folder id")
}

async fn resolve_or_create_folder(
    client: &ApiClient,
    space_id: Uuid,
    path: &str,
    create_missing: bool,
) -> SyncResult<FolderTarget> {
    match resolve_folder_in_space(client, space_id, path).await {
        Ok(target) => Ok(target),
        Err(error) if error.kind == ErrorKind::NotFound && create_missing => {
            let mut parent: Option<Uuid> = None;
            for segment in path.trim().trim_matches('/').split('/') {
                if segment.is_empty() {
                    continue;
                }
                parent = Some(ensure_child_folder(client, space_id, parent, segment).await?);
            }
            if parent.is_none() {
                return Err(KernelError::usage("folder path must not be empty"));
            }
            Ok(FolderTarget { folder_id: parent })
        }
        Err(error) => Err(error),
    }
}

/// Raw snapshot helper for `sync snapshot`.
pub async fn raw_snapshot(
    client: &ApiClient,
    space_id: Uuid,
    limit: Option<i64>,
    page_token: Option<&str>,
) -> SyncResult<Value> {
    let mut params = vec![("limit", limit.unwrap_or(100).clamp(1, 1000).to_string())];
    if let Some(token) = page_token {
        params.push(("pageToken", token.to_owned()));
    }
    client
        .get_json(&format!(
            "/api/v1/spaces/{space_id}/sync/snapshot{}",
            query_string(&params)
        ))
        .await
}

/// Raw changes helper for `sync changes`.
pub async fn raw_changes(
    client: &ApiClient,
    space_id: Uuid,
    cursor: Option<&str>,
    limit: Option<i64>,
) -> SyncResult<Value> {
    let cursor = cursor.ok_or_else(|| {
        KernelError::usage(
            "--cursor is required for `sync changes`; run `sync snapshot` or `sync pull` first",
        )
    })?;
    let params = vec![
        ("cursor", cursor.to_owned()),
        ("limit", limit.unwrap_or(100).clamp(1, 1000).to_string()),
    ];
    client
        .get_json(&format!(
            "/api/v1/spaces/{space_id}/changes{}",
            query_string(&params)
        ))
        .await
}
