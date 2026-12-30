//! Progress, cancellation and injectable atomic file-writer boundaries.

use std::path::Path;

use cloudfile_sdk::error::KernelError;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferPhase {
    Preparing,
    Uploading,
    Downloading,
    Verifying,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProgress {
    pub label: String,
    pub phase: TransferPhase,
    pub bytes: u64,
    pub total_bytes: Option<u64>,
}

pub trait ProgressSink: Send + Sync {
    fn report(&self, progress: TransferProgress);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopProgress;

impl ProgressSink for NoopProgress {
    fn report(&self, _progress: TransferProgress) {}
}

/// Injectable local file writer. The async trait is intentionally kept
/// object-unsafe for now; platform shells can use their own implementations.
#[allow(async_fn_in_trait)]
pub trait FileWriter: Send + Sync {
    async fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), KernelError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TokioFileWriter;

impl FileWriter for TokioFileWriter {
    async fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), KernelError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("download");
        let temp = path.with_file_name(format!(".{file_name}.tmp.{}", Uuid::now_v7().simple()));
        tokio::fs::write(&temp, bytes).await?;
        if let Err(error) = tokio::fs::rename(&temp, path).await {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(error.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tokio_file_writer_replaces_file_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "cloudfile-transfer-writer-{}",
            Uuid::now_v7().simple()
        ));
        let path = dir.join("nested").join("output.bin");
        TokioFileWriter.write_atomic(&path, b"first").await.unwrap();
        assert_eq!(tokio::fs::read(&path).await.unwrap(), b"first");
        TokioFileWriter
            .write_atomic(&path, b"second")
            .await
            .unwrap();
        assert_eq!(tokio::fs::read(&path).await.unwrap(), b"second");
        let mut entries = tokio::fs::read_dir(path.parent().unwrap()).await.unwrap();
        assert!(entries.next_entry().await.unwrap().is_some());
        assert!(entries.next_entry().await.unwrap().is_none());
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
}
