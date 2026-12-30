//! `StateStore` boundary and the clean JSON sync state `version: 2` backend.
//!
//! The CLI keeps the `.cloudfile-sync.json` path, but version-1 files are
//! rejected with an explicit reset hint (no automatic migration).

use std::{
    collections::BTreeMap,
    fmt, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const STATE_FILE_NAME: &str = ".cloudfile-sync.json";
pub const STATE_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreErrorKind {
    Io,
    InvalidData,
    UnsupportedVersion,
    Cancelled,
    Verification,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub kind: StoreErrorKind,
    pub message: String,
    pub hint: Option<String>,
}

impl StoreError {
    pub fn new(kind: StoreErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint: None,
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::Io, message)
    }

    pub fn invalid_data(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::InvalidData, message)
    }

    pub fn unsupported_version(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::UnsupportedVersion, message)
            .with_hint("run `sync pull --reset` to reinitialize the sync directory, or remove the old state file")
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::io(format!("local I/O error: {error}"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncNodeRecordV2 {
    pub node_id: String,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<i64>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub blob_id: Option<String>,
    #[serde(default)]
    pub version_no: Option<i64>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalFileStampV2 {
    pub node_id: String,
    pub size_bytes: u64,
    pub modified_secs: u64,
    pub modified_nanos: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpaceSyncStateV2 {
    pub space_id: String,
    #[serde(default)]
    pub remote_root_id: Option<String>,
    #[serde(default)]
    pub remote_root_path: String,
    #[serde(default)]
    pub generation: i64,
    #[serde(default)]
    pub cursor: String,
    #[serde(default)]
    pub last_sync_at: Option<String>,
    #[serde(default)]
    pub nodes: BTreeMap<String, SyncNodeRecordV2>,
    #[serde(default)]
    pub local_files: BTreeMap<String, LocalFileStampV2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncStateV2 {
    pub version: u32,
    #[serde(default)]
    pub spaces: BTreeMap<String, SpaceSyncStateV2>,
}

impl Default for SyncStateV2 {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            spaces: BTreeMap::new(),
        }
    }
}

impl SyncStateV2 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        if self.version != STATE_VERSION {
            return Err(StoreError::unsupported_version(format!(
                "unsupported sync state version {} (expected {STATE_VERSION})",
                self.version
            )));
        }
        for (key, space) in &self.spaces {
            if key != &space.space_id {
                return Err(StoreError::invalid_data(format!(
                    "sync state space key {key} does not match spaceId {}",
                    space.space_id
                )));
            }
        }
        Ok(())
    }
}

pub trait StateStore {
    fn load(&self) -> Result<SyncStateV2, StoreError>;
    fn save(&self, state: &SyncStateV2) -> Result<(), StoreError>;
}

#[derive(Debug, Clone)]
pub struct JsonStateStore {
    path: PathBuf,
}

impl JsonStateStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn parse(text: &str, path: &Path) -> Result<SyncStateV2, StoreError> {
        if text.trim().is_empty() {
            return Ok(SyncStateV2::default());
        }
        let value: Value = serde_json::from_str(text).map_err(|error| {
            StoreError::invalid_data(format!(
                "invalid sync state file {}: {error}",
                path.display()
            ))
        })?;
        let version = value
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                StoreError::invalid_data(format!(
                    "sync state file {} is missing numeric version",
                    path.display()
                ))
            })?;
        if version == 1 {
            return Err(StoreError::unsupported_version(format!(
                "old sync state version 1 in {} is not supported",
                path.display()
            )));
        }
        if version != u64::from(STATE_VERSION) {
            return Err(StoreError::unsupported_version(format!(
                "unsupported sync state version {version} in {} (expected {STATE_VERSION})",
                path.display()
            )));
        }
        let state: SyncStateV2 = serde_json::from_value(value).map_err(|error| {
            StoreError::invalid_data(format!(
                "invalid sync state file {}: {error}",
                path.display()
            ))
        })?;
        state.validate()?;
        Ok(state)
    }
}

impl StateStore for JsonStateStore {
    fn load(&self) -> Result<SyncStateV2, StoreError> {
        if !self.path.exists() {
            return Ok(SyncStateV2::default());
        }
        let text = fs::read_to_string(&self.path).map_err(|error| {
            StoreError::io(format!(
                "cannot read sync state {}: {error}",
                self.path.display()
            ))
        })?;
        Self::parse(&text, &self.path)
    }

    fn save(&self, state: &SyncStateV2) -> Result<(), StoreError> {
        state.validate()?;
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|error| {
                StoreError::io(format!(
                    "cannot create sync state directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
        let text = serde_json::to_string_pretty(state).map_err(|error| {
            StoreError::invalid_data(format!("cannot serialize sync state: {error}"))
        })?;
        let tmp = self.path.with_extension(format!(
            "json.tmp.{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        fs::write(&tmp, text.as_bytes()).map_err(|error| {
            StoreError::io(format!(
                "cannot write sync state {}: {error}",
                tmp.display()
            ))
        })?;
        if let Err(error) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(StoreError::io(format!(
                "cannot replace sync state {}: {error}",
                self.path.display()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "cloudfile-store-{name}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ))
    }

    fn sample_state() -> SyncStateV2 {
        let mut spaces = BTreeMap::new();
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "node-1".to_owned(),
            SyncNodeRecordV2 {
                node_id: "node-1".to_owned(),
                kind: "file".to_owned(),
                name: "report.txt".to_owned(),
                parent_id: Some("node-root".to_owned()),
                size_bytes: Some(12),
                content_type: Some("text/plain".to_owned()),
                blob_id: Some("blob-1".to_owned()),
                version_no: Some(1),
                updated_at: Some("2026-01-01T00:00:00Z".to_owned()),
            },
        );
        let mut local_files = BTreeMap::new();
        local_files.insert(
            "report.txt".to_owned(),
            LocalFileStampV2 {
                node_id: "node-1".to_owned(),
                size_bytes: 12,
                modified_secs: 1_700_000_000,
                modified_nanos: 123,
            },
        );
        spaces.insert(
            "space-1".to_owned(),
            SpaceSyncStateV2 {
                space_id: "space-1".to_owned(),
                remote_root_id: Some("node-root".to_owned()),
                remote_root_path: String::new(),
                generation: 2,
                cursor: "v2:2:4".to_owned(),
                last_sync_at: Some("2026-01-01T00:00:00Z".to_owned()),
                nodes,
                local_files,
            },
        );
        SyncStateV2 {
            version: STATE_VERSION,
            spaces,
        }
    }

    #[test]
    fn default_state_is_clean_version_two() {
        let state = SyncStateV2::default();
        assert_eq!(state.version, 2);
        assert!(state.spaces.is_empty());
        assert_eq!(state.validate(), Ok(()));
    }

    #[test]
    fn round_trips_v2_json_with_camel_case_and_no_legacy_alias() {
        let path = temp_file("roundtrip");
        let _ = fs::remove_file(&path);
        let store = JsonStateStore::new(&path);
        assert_eq!(store.load().unwrap(), SyncStateV2::default());
        let state = sample_state();
        store.save(&state).unwrap();
        let raw: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["version"], 2);
        assert_eq!(
            raw["spaces"]["space-1"]["nodes"]["node-1"]["nodeId"],
            "node-1"
        );
        assert_eq!(
            raw["spaces"]["space-1"]["localFiles"]["report.txt"]["nodeId"],
            "node-1"
        );
        assert!(
            raw["spaces"]["space-1"]["nodes"]["node-1"]
                .get("nodeType")
                .is_none()
        );
        let loaded = store.load().unwrap();
        assert_eq!(loaded, state);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn missing_and_empty_files_are_empty_state_but_corrupt_json_is_not_overwritten() {
        let path = temp_file("empty");
        let _ = fs::remove_file(&path);
        let store = JsonStateStore::new(&path);
        assert_eq!(store.load().unwrap(), SyncStateV2::default());
        fs::write(&path, "   \n").unwrap();
        assert_eq!(store.load().unwrap(), SyncStateV2::default());
        fs::write(&path, b"{not json").unwrap();
        let error = store.load().unwrap_err();
        assert_eq!(error.kind, StoreErrorKind::InvalidData);
        assert_eq!(fs::read(&path).unwrap(), b"{not json");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn rejects_version_one_and_unknown_versions_with_reset_hint() {
        let path = temp_file("v1");
        fs::write(
            &path,
            r#"{"version":1,"spaces":{"space-1":{"cursor":"v2:1:1","nodes":{}}}}"#,
        )
        .unwrap();
        let error = JsonStateStore::new(&path).load().unwrap_err();
        assert_eq!(error.kind, StoreErrorKind::UnsupportedVersion);
        assert!(error.message.contains("version 1"));
        assert!(error.hint.as_deref().unwrap().contains("sync pull --reset"));
        fs::write(&path, r#"{"version":3,"spaces":{}}"#).unwrap();
        let error = JsonStateStore::new(&path).load().unwrap_err();
        assert_eq!(error.kind, StoreErrorKind::UnsupportedVersion);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn ignores_unknown_future_fields_and_validates_space_keys() {
        let path = temp_file("future");
        fs::write(
            &path,
            r#"{"version":2,"futureTopLevel":true,"spaces":{"space-1":{"spaceId":"space-1","nodes":{"node-1":{"nodeId":"node-1","kind":"file","name":"a.txt","futureNode":1}},"futureSpace":[]}}}"#,
        )
        .unwrap();
        let loaded = JsonStateStore::new(&path).load().unwrap();
        assert_eq!(loaded.spaces["space-1"].nodes["node-1"].name, "a.txt");
        fs::write(
            &path,
            r#"{"version":2,"spaces":{"wrong":{"spaceId":"space-1"}}}"#,
        )
        .unwrap();
        let error = JsonStateStore::new(&path).load().unwrap_err();
        assert_eq!(error.kind, StoreErrorKind::InvalidData);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn rejects_saving_wrong_version_or_mismatched_key() {
        let store = JsonStateStore::new(temp_file("validate"));
        let state = SyncStateV2 {
            version: 1,
            spaces: BTreeMap::new(),
        };
        assert_eq!(
            store.save(&state).unwrap_err().kind,
            StoreErrorKind::UnsupportedVersion
        );
        let mut state = SyncStateV2::default();
        state.spaces.insert(
            "wrong".to_owned(),
            SpaceSyncStateV2 {
                space_id: "space-1".to_owned(),
                remote_root_id: None,
                remote_root_path: String::new(),
                generation: 0,
                cursor: String::new(),
                last_sync_at: None,
                nodes: BTreeMap::new(),
                local_files: BTreeMap::new(),
            },
        );
        assert_eq!(
            store.save(&state).unwrap_err().kind,
            StoreErrorKind::InvalidData
        );
    }
}
