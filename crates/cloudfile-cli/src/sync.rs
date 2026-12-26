//! Local sync engine backed by space snapshots and opaque-cursor changes.
//!
//! State is stored in `.cloudfile-sync.json` (or `--state <path>`). The engine
//! is intentionally conservative: local deletion only removes paths previously
//! tracked by the state file, and remote deletion only happens with `--delete`.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::JoinSet};
use uuid::Uuid;

use crate::{
    args::{SyncConflictArg, UploadModeArg},
    client::{ApiClient, expect_i64, expect_string},
    config::ResolvedConfig,
    error::{CliError, CliResult},
    output::Output,
    target::{ensure_child_folder, query_string, resolve_default_space, resolve_folder_in_space},
    transfer::{UploadParams, collect_local_files, upload_file},
};

pub const STATE_FILE_NAME: &str = ".cloudfile-sync.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncedNode {
    pub node_type: String,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub updated_at: Option<String>,
}

impl SyncedNode {
    fn is_folder(&self) -> bool {
        self.node_type == "folder"
    }

    fn from_payload(node_type: &str, payload: &Value) -> CliResult<Self> {
        let parent_id = payload
            .get("parentId")
            .and_then(Value::as_str)
            .map(|value| {
                Uuid::parse_str(value)
                    .map_err(|_| CliError::general("sync payload has invalid parentId"))
            })
            .transpose()?;
        let blob_id = payload
            .get("blobId")
            .and_then(Value::as_str)
            .map(|value| {
                Uuid::parse_str(value)
                    .map_err(|_| CliError::general("sync payload has invalid blobId"))
            })
            .transpose()?;
        Ok(Self {
            node_type: node_type.to_owned(),
            name: expect_string(payload, "name")?.to_owned(),
            parent_id,
            size_bytes: payload.get("sizeBytes").and_then(Value::as_i64),
            content_type: payload
                .get("contentType")
                .and_then(Value::as_str)
                .map(str::to_owned),
            blob_id,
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
    pub size_bytes: u64,
    pub modified_secs: u64,
    pub modified_nanos: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpaceSyncState {
    #[serde(default)]
    pub remote_root_id: Option<Uuid>,
    #[serde(default)]
    pub remote_root_path: String,
    #[serde(default)]
    pub generation: i64,
    #[serde(default)]
    pub cursor: String,
    #[serde(default)]
    pub last_sync_at: Option<String>,
    #[serde(default)]
    pub nodes: BTreeMap<String, SyncedNode>,
    #[serde(default)]
    pub local_files: BTreeMap<String, LocalFileState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncStateFile {
    #[serde(default = "state_version")]
    pub version: u32,
    #[serde(default)]
    pub spaces: BTreeMap<String, SpaceSyncState>,
}

fn state_version() -> u32 {
    1
}

impl Default for SyncStateFile {
    fn default() -> Self {
        Self {
            version: 1,
            spaces: BTreeMap::new(),
        }
    }
}

impl SyncStateFile {
    fn load(path: &Path) -> CliResult<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path).map_err(|error| {
            CliError::local_io(format!(
                "cannot read sync state {}: {error}",
                path.display()
            ))
        })?;
        let state: Self = serde_json::from_str(&text).map_err(|error| {
            CliError::usage(format!(
                "invalid sync state file {}: {error}",
                path.display()
            ))
        })?;
        if state.version != 1 {
            return Err(CliError::usage(format!(
                "unsupported sync state version {} in {}",
                state.version,
                path.display()
            )));
        }
        Ok(state)
    }

    fn save(&self, path: &Path) -> CliResult<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        std::fs::write(&tmp, text.as_bytes())?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

fn state_path(local_dir: &Path, explicit: Option<&Path>) -> PathBuf {
    explicit
        .map(Path::to_path_buf)
        .unwrap_or_else(|| local_dir.join(STATE_FILE_NAME))
}

fn safe_join(base: &Path, relative: &str) -> CliResult<PathBuf> {
    let mut path = base.to_path_buf();
    let mut depth = 0usize;
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(CliError::verify(format!(
                "unsafe relative path from remote state: {relative}"
            )));
        }
        let component_path = Path::new(segment);
        let mut components = component_path.components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(_)), None) => {}
            _ => {
                return Err(CliError::verify(format!(
                    "unsafe relative path from remote state: {relative}"
                )));
            }
        }
        path.push(segment);
        depth += 1;
    }
    if depth == 0 {
        return Err(CliError::verify("empty relative path from remote state"));
    }
    Ok(path)
}

fn local_stamp(path: &Path) -> Option<LocalFileState> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let duration = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(LocalFileState {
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

fn is_reset_error(error: &CliError) -> bool {
    let message = error.message.to_ascii_lowercase();
    message.contains("sync_reset_required")
        || message.contains("http 410")
        || message.contains("cursor reset")
}

fn parse_sync_node(
    node_type: &str,
    node_id: &str,
    payload: &Value,
) -> CliResult<(String, SyncedNode)> {
    Uuid::parse_str(node_id).map_err(|_| CliError::general("sync entry has invalid nodeId"))?;
    Ok((
        node_id.to_owned(),
        SyncedNode::from_payload(node_type, payload)?,
    ))
}

async fn fetch_snapshot(
    client: &ApiClient,
    space_id: Uuid,
) -> CliResult<(BTreeMap<String, SyncedNode>, i64, String)> {
    let mut nodes = BTreeMap::new();
    let mut page_token: Option<String> = None;
    let mut pages = 0usize;
    let (generation, cursor) = loop {
        pages += 1;
        if pages > 10_000 {
            return Err(CliError::general(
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
            let node_type = expect_string(entry, "nodeType")?;
            let node_id = expect_string(entry, "nodeId")?;
            let payload = entry
                .get("payload")
                .ok_or_else(|| CliError::general("snapshot entry is missing payload"))?;
            let (key, node) = parse_sync_node(node_type, node_id, payload)?;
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
) -> CliResult<Option<(i64, String)>> {
    let mut cursor = initial_cursor.to_owned();
    let mut pages = 0usize;
    let (generation, final_cursor) = loop {
        pages += 1;
        if pages > 10_000 {
            return Err(CliError::general(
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
            let node_type = expect_string(change, "nodeType")?;
            let node_id = expect_string(change, "nodeId")?;
            match operation {
                "delete" => {
                    nodes.remove(node_id);
                }
                "upsert" => {
                    if let Some(payload) = change.get("payload").filter(|value| !value.is_null()) {
                        let (key, node) = parse_sync_node(node_type, node_id, payload)?;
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
    output: &Output,
    config: &ResolvedConfig,
    space_ref: &str,
    local_dir: &Path,
    explicit_state: Option<&Path>,
    delete: bool,
    dry_run: bool,
) -> CliResult<Value> {
    let space = resolve_default_space(client, config, Some(space_ref)).await?;
    let state_path = state_path(local_dir, explicit_state);
    let mut state = SyncStateFile::load(&state_path)?;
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
                output.note("sync cursor reset required; rebuilding from snapshot");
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
        let stamp = local_stamp(&local_path);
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
        let outcome = client
            .download_to_path(
                &format!("/api/v1/files/{node_id}/content"),
                &tmp,
                false,
                expected_size,
                rel,
            )
            .await?;
        if tokio::fs::try_exists(&local_path).await.unwrap_or(false) {
            let _ = tokio::fs::remove_file(&local_path).await;
        }
        tokio::fs::rename(&tmp, &local_path)
            .await
            .map_err(|error| {
                CliError::local_io(format!(
                    "cannot move downloaded file into {}: {error}",
                    local_path.display()
                ))
            })?;
        if let Some(stamp) = local_stamp(&local_path) {
            local_files.insert(rel.clone(), stamp);
        }
        output.progress(format!("downloaded {rel} ({} bytes)", outcome.total_bytes));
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

    state.version = 1;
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
    state.save(&state_path)?;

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
    output: &Output,
    config: &ResolvedConfig,
    space_ref: &str,
    local_dir: &Path,
    dest: Option<&str>,
    explicit_state: Option<&Path>,
    conflict: SyncConflictArg,
    delete: bool,
    transfers: usize,
    dry_run: bool,
) -> CliResult<Value> {
    let metadata = tokio::fs::metadata(local_dir).await.map_err(|error| {
        CliError::local_io(format!(
            "cannot read local directory {}: {error}",
            local_dir.display()
        ))
    })?;
    if !metadata.is_dir() {
        return Err(CliError::usage(format!(
            "{} is not a directory",
            local_dir.display()
        )));
    }
    let space = resolve_default_space(client, config, Some(space_ref)).await?;
    let state_path = state_path(local_dir, explicit_state);
    let mut state = SyncStateFile::load(&state_path)?;
    let space_key = space.id.to_string();
    let existing = state.spaces.get(&space_key).cloned().unwrap_or_default();

    let (root_id, root_path, previous) = if let Some(dest) = dest {
        let normalized = dest.trim().trim_matches('/').to_owned();
        let target = match resolve_folder_in_space(client, space.id, &normalized).await {
            Ok(target) => target,
            Err(error) if error.exit_code == crate::error::EXIT_NOT_FOUND && !dry_run => {
                crate::target::resolve_or_create_folder(client, space.id, &normalized, true).await?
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
        return Err(CliError::not_found(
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
            return Err(CliError::conflict(format!(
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
                return Err(CliError::general(format!(
                    "parent folder missing for {rel_dir}"
                )));
            };
            Some(Uuid::parse_str(parent_id).map_err(|_| {
                CliError::general(format!("invalid remote folder id for {parent_path}"))
            })?)
        };
        let name = file_name_of(&rel_dir);
        let folder_id = ensure_child_folder(client, space.id, parent_uuid, name).await?;
        let key = folder_id.to_string();
        working_nodes.insert(
            key.clone(),
            SyncedNode {
                node_type: "folder".to_owned(),
                name: name.to_owned(),
                parent_id: parent_uuid,
                size_bytes: None,
                content_type: None,
                blob_id: None,
                updated_at: None,
            },
        );
        remote_map.insert(
            rel_dir.clone(),
            (
                key,
                SyncedNode {
                    node_type: "folder".to_owned(),
                    name: name.to_owned(),
                    parent_id: parent_uuid,
                    size_bytes: None,
                    content_type: None,
                    blob_id: None,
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
            CliError::local_io(format!("cannot stat {}: {error}", local_path.display()))
        })?;
        let local_size = local_meta.len();
        let stamp = local_stamp(local_path);
        let parent_path = parent_dir(rel);
        let parent_uuid: Option<Uuid> = if parent_path.is_empty() {
            root_id
        } else {
            match remote_map.get(&parent_path) {
                Some((id, _)) => Some(Uuid::parse_str(id).map_err(|_| {
                    CliError::general(format!("invalid remote folder id for {parent_path}"))
                })?),
                None if dry_run => None,
                None => {
                    return Err(CliError::general(format!(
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
                        CliError::general("remote file id is invalid in sync state")
                    })?)
                } else {
                    match conflict {
                        SyncConflictArg::Skip => UploadAction::ConflictSkip,
                        SyncConflictArg::Overwrite => {
                            UploadAction::Update(Uuid::parse_str(remote_id).map_err(|_| {
                                CliError::general("remote file id is invalid in sync state")
                            })?)
                        }
                        SyncConflictArg::Rename => UploadAction::Create,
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
                    && conflict == SyncConflictArg::Rename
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
            if current_id != id || current_node.node_type != prev_node.node_type {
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
    let mut first_error: Option<CliError> = None;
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
                .map_err(|_| CliError::general("sync upload semaphore closed"))?;
            let client = client.clone();
            let output = *output;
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
                    mode: UploadModeArg::Auto,
                    transfers: part_concurrency,
                };
                let result = upload_file(&client, &output, &plan.local_path, &params).await;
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
                    if let Some(stamp) = plan.stamp {
                        local_files_state.insert(plan.rel_path.clone(), stamp);
                    }
                }
                Ok((plan, Err(error))) => {
                    if first_error.is_none() {
                        first_error = Some(CliError::new(
                            error.exit_code,
                            format!("upload failed for {}: {error}", plan.rel_path),
                        ));
                    }
                    tasks.abort_all();
                }
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(CliError::general(format!(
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
                    first_error = Some(CliError::new(
                        error.exit_code,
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
                    first_error = Some(CliError::new(
                        error.exit_code,
                        format!("delete failed for {rel}: {error}"),
                    ));
                    break;
                }
            }
        }
    }

    // Refresh snapshot after mutations to keep cursor/nodes authoritative.
    let (fresh_nodes, generation, cursor) = fetch_snapshot(client, space.id).await?;
    state.version = 1;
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
    state.save(&state_path)?;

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
        return Err(CliError::new(
            error.exit_code,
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
) -> CliResult<Value> {
    let state_path = state_path(local_dir, explicit_state);
    if !state_path.exists() {
        return Err(CliError::not_found(format!(
            "sync state file not found: {} (run `sync pull` first)",
            state_path.display()
        )));
    }
    let state = SyncStateFile::load(&state_path)?;
    let Some(space) = state.spaces.get(&space_id.to_string()) else {
        return Err(CliError::not_found(format!(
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
    output: &Output,
    config: &ResolvedConfig,
    space_ref: &str,
    local_dir: &Path,
    explicit_state: Option<&Path>,
    interval_seconds: u64,
    once: bool,
    delete: bool,
) -> CliResult<Value> {
    let mut cycles = 0u64;
    let mut last_summary = Value::Null;
    let interval = Duration::from_secs(interval_seconds.clamp(1, 3600));
    loop {
        match pull(
            client,
            output,
            config,
            space_ref,
            local_dir,
            explicit_state,
            delete,
            false,
        )
        .await
        {
            Ok(summary) => {
                cycles += 1;
                last_summary = summary;
                output.info(format!(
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
                output.note(format!("warning: sync cycle failed: {error}"));
            }
        }
        if once {
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = tokio::signal::ctrl_c() => {
                output.note("sync watch stopped");
                break;
            }
        }
    }
    Ok(json!({
        "cycles": cycles,
        "stopped": !once || cycles > 0,
        "lastSummary": last_summary,
    }))
}

/// Raw snapshot helper for `sync snapshot`.
pub async fn raw_snapshot(
    client: &ApiClient,
    space_id: Uuid,
    limit: Option<i64>,
    page_token: Option<&str>,
) -> CliResult<Value> {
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
) -> CliResult<Value> {
    let cursor = cursor.ok_or_else(|| {
        CliError::usage(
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
