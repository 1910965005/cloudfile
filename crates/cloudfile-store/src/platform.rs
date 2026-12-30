//! Platform traits (`LocalFs`, `Clock`) and read-only self-check boundary.

use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::state::{StoreError, SyncStateV2};

pub trait LocalFs: Send + Sync {
    fn read_to_string(&self, path: &Path) -> Result<String, StoreError>;
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError>;
    fn exists(&self, path: &Path) -> bool;
    fn remove_file(&self, path: &Path) -> Result<(), StoreError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct StdLocalFs;

impl LocalFs for StdLocalFs {
    fn read_to_string(&self, path: &Path) -> Result<String, StoreError> {
        fs::read_to_string(path)
            .map_err(|error| StoreError::io(format!("cannot read {}: {error}", path.display())))
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|error| {
                StoreError::io(format!(
                    "cannot create local directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
        let tmp = path.with_extension(format!(
            "tmp.{}.{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        fs::write(&tmp, bytes)
            .map_err(|error| StoreError::io(format!("cannot write {}: {error}", tmp.display())))?;
        if let Err(error) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(StoreError::io(format!(
                "cannot replace {}: {error}",
                path.display()
            )));
        }
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn remove_file(&self, path: &Path) -> Result<(), StoreError> {
        fs::remove_file(path)
            .map_err(|error| StoreError::io(format!("cannot remove {}: {error}", path.display())))
    }
}

pub trait Clock: Send + Sync {
    fn now_unix_secs(&self) -> u64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock(pub u64);

impl Clock for FixedClock {
    fn now_unix_secs(&self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfCheckIssue {
    pub kind: String,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelfCheckReport {
    pub issues: Vec<SelfCheckIssue>,
}

impl SelfCheckReport {
    pub fn is_ok(&self) -> bool {
        self.issues.is_empty()
    }
}

/// Read-only local state self-check interface; CLI `doctor` output is not
/// changed in this batch.
pub trait StateSelfCheck {
    fn check(&self, state: &SyncStateV2) -> SelfCheckReport;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn std_local_fs_writes_atomically_and_fixed_clock_is_stable() {
        let path = std::env::temp_dir().join(format!(
            "cloudfile-store-fs-{}-{}.txt",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        let fs_impl = StdLocalFs;
        assert!(!fs_impl.exists(&path));
        fs_impl.write_atomic(&path, b"one").unwrap();
        assert!(fs_impl.exists(&path));
        fs_impl.write_atomic(&path, b"two").unwrap();
        assert_eq!(fs_impl.read_to_string(&path).unwrap(), "two");
        fs_impl.remove_file(&path).unwrap();
        assert!(!fs_impl.exists(&path));
        assert_eq!(FixedClock(123).now_unix_secs(), 123);
    }
}
