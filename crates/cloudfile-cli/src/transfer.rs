//! CLI compatibility wrapper over the shared `cloudfile-transfer` engine.

use std::path::{Path, PathBuf};

use cloudfile_client::transfer::{
    NoopProgress, UploadMode, UploadParams as KernelUploadParams,
    collect_local_files as kernel_collect_local_files, upload_file as kernel_upload_file,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    args::UploadModeArg,
    client::ApiClient,
    error::{CliError, CliResult},
    output::Output,
};

pub use cloudfile_client::transfer::{crc64_nvme_base64, guess_content_type};

#[derive(Debug, Clone)]
pub struct UploadParams {
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: Option<String>,
    pub content_type: Option<String>,
    pub target_file_id: Option<Uuid>,
    pub resume: Option<Uuid>,
    pub mode: UploadModeArg,
    pub transfers: usize,
}

#[derive(Debug, Clone)]
pub struct UploadResult {
    pub file: Value,
    pub file_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub upload_id: Uuid,
    pub mode: String,
    pub strategy: String,
    pub resumed: bool,
}

fn kernel_mode(mode: UploadModeArg) -> UploadMode {
    match mode {
        UploadModeArg::Auto => UploadMode::Auto,
        UploadModeArg::Proxy => UploadMode::Proxy,
        UploadModeArg::Direct => UploadMode::Direct,
    }
}

pub async fn upload_file(
    client: &ApiClient,
    _output: &Output,
    local_path: &Path,
    params: &UploadParams,
) -> CliResult<UploadResult> {
    let kernel_params = KernelUploadParams {
        space_id: params.space_id,
        parent_id: params.parent_id,
        name: params.name.clone(),
        content_type: params.content_type.clone(),
        target_file_id: params.target_file_id,
        resume: params.resume,
        mode: kernel_mode(params.mode),
        transfers: params.transfers,
    };
    let result = kernel_upload_file(
        client.sdk(),
        local_path,
        &kernel_params,
        &NoopProgress,
        None,
    )
    .await
    .map_err(CliError::from)?;
    let file = serde_json::to_value(&result.file)?;
    Ok(UploadResult {
        file,
        file_id: result.file_id,
        name: result.name,
        size_bytes: result.size_bytes,
        upload_id: result.upload_id,
        mode: result.mode,
        strategy: result.strategy,
        resumed: result.resumed,
    })
}

/// Recursively collect local files as (absolute path, relative path from root).
pub fn collect_local_files(root: &Path) -> CliResult<Vec<(PathBuf, String)>> {
    kernel_collect_local_files(root).map_err(CliError::from)
}

/// Sleep helper used by sync retry loops.
pub async fn sleep_backoff(attempt: usize) {
    let ms = 300_u64.saturating_mul(1_u64 << attempt.min(5)).min(8_000);
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}
