//! Isolated preview worker (architecture section 7, v0.5 roadmap stage 7).
//!
//! Consumes the `preview` task queue: decodes supported source images with
//! strict size/pixel limits, applies EXIF orientation, strips metadata by
//! re-encoding, renders `sm`/`md` thumbnails as lossless WebP with JPEG
//! fallback, stores bytes through the storage adapter and updates preview
//! metadata. Decoding is not performed in the API process.

use std::{future::Future, io::Cursor, time::Duration};

use bytes::Bytes;
use cloudfile::{
    preview::{self, PreviewError, PreviewOutput, PreviewPackSettings, PreviewVariant},
    task::{Task, TaskQueue, TaskStatus},
};
use cloudfile_storage::{ChecksumAlgorithm, S3Storage, StorageError};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits,
    codecs::{jpeg::JpegEncoder, webp::WebPEncoder},
    imageops::FilterType,
    metadata::Orientation,
};
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

const MAX_DECODE_EDGE: u32 = 8192;
const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct PreviewWorkerConfig {
    pub worker_id: String,
    pub lease: Duration,
    pub retry_base_delay: Duration,
    pub retry_max_delay: Duration,
    pub pack_settings: PreviewPackSettings,
}

impl Default for PreviewWorkerConfig {
    fn default() -> Self {
        Self {
            worker_id: format!("preview-worker-{}", Uuid::now_v7()),
            lease: Duration::from_secs(120),
            retry_base_delay: Duration::from_secs(5),
            retry_max_delay: Duration::from_secs(300),
            pack_settings: PreviewPackSettings::from_env(),
        }
    }
}

#[derive(Debug)]
pub enum PreviewWorkerError {
    Database(sqlx::Error),
    Preview(PreviewError),
}

impl From<sqlx::Error> for PreviewWorkerError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<PreviewError> for PreviewWorkerError {
    fn from(error: PreviewError) -> Self {
        Self::Preview(error)
    }
}

impl std::fmt::Display for PreviewWorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "preview worker database error: {error}"),
            Self::Preview(error) => write!(f, "preview worker error: {error}"),
        }
    }
}

impl std::error::Error for PreviewWorkerError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskOutcome {
    Idle,
    Completed {
        task_id: Uuid,
        kind: String,
    },
    Failed {
        task_id: Uuid,
        kind: String,
        attempts: i32,
        dead: bool,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeneratePayload {
    blob_id: Uuid,
    variant: String,
    spec_version: i32,
    generator_version: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CleanupPayload {
    blob_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackSealPayload {
    tenant_id: Uuid,
}

#[derive(Debug)]
struct GeneratedPreview {
    bytes: Vec<u8>,
    content_type: &'static str,
    extension: &'static str,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone)]
pub struct PreviewWorker {
    pool: PgPool,
    storage: S3Storage,
    queue: TaskQueue,
    config: PreviewWorkerConfig,
}

impl PreviewWorker {
    pub fn new(pool: PgPool, storage: S3Storage, config: PreviewWorkerConfig) -> Self {
        let queue = TaskQueue::new(pool.clone());
        Self {
            pool,
            storage,
            queue,
            config,
        }
    }

    pub fn config(&self) -> &PreviewWorkerConfig {
        &self.config
    }

    pub fn queue(&self) -> &TaskQueue {
        &self.queue
    }

    pub async fn process_one(&self) -> Result<TaskOutcome, PreviewWorkerError> {
        let queues = vec!["preview".to_owned()];
        let Some(task) = self
            .queue
            .claim_for_queues(&self.config.worker_id, self.config.lease, Some(&queues))
            .await?
        else {
            return Ok(TaskOutcome::Idle);
        };
        match execute_task(&self.pool, &self.storage, &task, &self.config.pack_settings).await {
            Ok(()) => {
                let completed = self.queue.complete(task.id, &self.config.worker_id).await?;
                if !completed {
                    tracing::warn!(
                        task_id = %task.id,
                        kind = %task.kind,
                        "preview task lease was lost before completion"
                    );
                } else {
                    tracing::info!(
                        task_id = %task.id,
                        kind = %task.kind,
                        attempts = task.attempts,
                        "preview task completed"
                    );
                }
                Ok(TaskOutcome::Completed {
                    task_id: task.id,
                    kind: task.kind,
                })
            }
            Err(message) => {
                let delay = self.retry_delay(task.attempts);
                let failed = self
                    .queue
                    .fail(task.id, &self.config.worker_id, &message, delay)
                    .await?;
                match failed {
                    Some(failed) => {
                        let dead = failed.status == TaskStatus::Dead;
                        if dead {
                            tracing::error!(
                                task_id = %task.id,
                                kind = %task.kind,
                                attempts = failed.attempts,
                                error = %message,
                                "preview task dead-lettered"
                            );
                        } else {
                            tracing::warn!(
                                task_id = %task.id,
                                kind = %task.kind,
                                attempts = failed.attempts,
                                error = %message,
                                "preview task failed; retry scheduled"
                            );
                        }
                        Ok(TaskOutcome::Failed {
                            task_id: task.id,
                            kind: task.kind,
                            attempts: failed.attempts,
                            dead,
                        })
                    }
                    None => {
                        tracing::warn!(
                            task_id = %task.id,
                            kind = %task.kind,
                            "preview task lease was lost before failure was recorded"
                        );
                        Ok(TaskOutcome::Failed {
                            task_id: task.id,
                            kind: task.kind,
                            attempts: task.attempts,
                            dead: false,
                        })
                    }
                }
            }
        }
    }

    pub async fn run_until_idle(&self) -> Result<usize, PreviewWorkerError> {
        let mut processed = 0;
        loop {
            match self.process_one().await? {
                TaskOutcome::Idle => break,
                TaskOutcome::Completed { .. } | TaskOutcome::Failed { .. } => {
                    processed += 1;
                }
            }
        }
        Ok(processed)
    }

    pub async fn run_forever<F>(
        &self,
        poll_interval: Duration,
        shutdown: F,
    ) -> Result<(), PreviewWorkerError>
    where
        F: Future<Output = ()>,
    {
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                outcome = self.process_one() => {
                    match outcome {
                        Ok(TaskOutcome::Idle) => {
                            tokio::select! {
                                _ = &mut shutdown => break,
                                _ = tokio::time::sleep(poll_interval) => {}
                            }
                        }
                        Ok(_) => {}
                        Err(error) => {
                            tracing::error!(error = %error, "preview worker task claim failed");
                            tokio::select! {
                                _ = &mut shutdown => break,
                                _ = tokio::time::sleep(poll_interval) => {}
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn retry_delay(&self, attempts: i32) -> Duration {
        let base_ms = u64::try_from(self.config.retry_base_delay.as_millis()).unwrap_or(u64::MAX);
        if base_ms == 0 {
            return Duration::ZERO;
        }
        let max_ms = u64::try_from(self.config.retry_max_delay.as_millis()).unwrap_or(u64::MAX);
        let exponent = (attempts.saturating_sub(1)).clamp(0, 20) as u32;
        let exponential = base_ms.saturating_mul(1u64 << exponent).min(max_ms);
        let jitter_window = (exponential / 4).max(1);
        let jitter = (Uuid::now_v7().as_u128() as u64) % jitter_window;
        Duration::from_millis(exponential.saturating_add(jitter).min(max_ms))
    }
}

async fn execute_task(
    pool: &PgPool,
    storage: &S3Storage,
    task: &Task,
    pack_settings: &PreviewPackSettings,
) -> Result<(), String> {
    match task.kind.as_str() {
        "preview.generate" => {
            let payload: GeneratePayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid preview.generate payload: {error}"))?;
            let variant =
                PreviewVariant::parse(&payload.variant).map_err(|error| error.to_string())?;
            let Some(asset) = preview::claim_preview_generation(
                pool,
                payload.blob_id,
                variant,
                payload.spec_version,
                payload.generator_version,
            )
            .await
            .map_err(|error| error.to_string())?
            else {
                return Ok(());
            };
            match generate_and_store(pool, storage, payload.blob_id, variant).await {
                Ok(output) => {
                    if let Err(error) = preview::complete_preview_generation(
                        pool,
                        asset.tenant_id,
                        asset.id,
                        &output,
                        pack_settings,
                    )
                    .await
                    {
                        let _ = storage.delete_object(&output.storage_key).await;
                        let _ =
                            preview::fail_preview_generation(pool, asset.id, &error.to_string())
                                .await;
                        return Err(error.to_string());
                    }
                    Ok(())
                }
                Err(message) => {
                    let _ = preview::fail_preview_generation(pool, asset.id, &message).await;
                    Err(message)
                }
            }
        }
        "preview.cleanup" => {
            let payload: CleanupPayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid preview.cleanup payload: {error}"))?;
            preview::cleanup_previews_for_blob(pool, storage, payload.blob_id)
                .await
                .map_err(|error| error.to_string())?;
            Ok(())
        }
        "preview.pack.seal" => {
            let payload: PackSealPayload = serde_json::from_value(task.payload.clone())
                .map_err(|error| format!("invalid preview.pack.seal payload: {error}"))?;
            let summary =
                preview::seal_ready_previews(pool, storage, payload.tenant_id, pack_settings)
                    .await
                    .map_err(|error| error.to_string())?;
            tracing::info!(
                tenant_id = %payload.tenant_id,
                packs_sealed = summary.packs_sealed,
                assets_packed = summary.assets_packed,
                "preview pack sealing completed"
            );
            Ok(())
        }
        "preview.pack.gc" => {
            let removed = preview::gc_empty_packs(pool, storage)
                .await
                .map_err(|error| error.to_string())?;
            tracing::info!(
                packs_removed = removed,
                "preview pack garbage collection completed"
            );
            Ok(())
        }
        other => Err(format!("unsupported preview task kind: {other}")),
    }
}

async fn generate_and_store(
    pool: &PgPool,
    storage: &S3Storage,
    blob_id: Uuid,
    variant: PreviewVariant,
) -> Result<PreviewOutput, String> {
    let source = preview::load_preview_source(pool, blob_id)
        .await
        .map_err(|error| error.to_string())?;
    if source.status != "committed" {
        return Err("source blob is not committed".to_owned());
    }
    if source.bucket != storage.bucket() {
        return Err("source blob is stored in a different bucket".to_owned());
    }
    if source.size_bytes > preview::PREVIEW_MAX_SOURCE_BYTES {
        return Err(format!(
            "source image exceeds {} bytes",
            preview::PREVIEW_MAX_SOURCE_BYTES
        ));
    }
    let bytes = storage
        .get_object(&source.object_key)
        .await
        .map_err(|error| match error {
            StorageError::NotFound(_) => "source image object is missing".to_owned(),
            other => other.to_string(),
        })?;
    let generated = generate_preview(&bytes, variant)?;
    let key = preview::preview_object_key(blob_id, variant, generated.extension);
    let stored = storage
        .put_object(&key, Bytes::from(generated.bytes.clone()))
        .await
        .map_err(|error| error.to_string())?;
    let (checksum_algorithm, checksum_value) = match storage.checksum_algorithm() {
        ChecksumAlgorithm::Crc64Nvme => (Some("CRC64NVME".to_owned()), stored.checksum_crc64_nvme),
        ChecksumAlgorithm::Crc32C => (Some("CRC32C".to_owned()), stored.checksum_crc32_c),
        ChecksumAlgorithm::Sha256 => (Some("SHA-256".to_owned()), stored.checksum_sha256),
    };
    Ok(PreviewOutput {
        content_type: generated.content_type.to_owned(),
        width: i32::try_from(generated.width)
            .map_err(|_| "preview width is out of range".to_owned())?,
        height: i32::try_from(generated.height)
            .map_err(|_| "preview height is out of range".to_owned())?,
        byte_length: i64::try_from(generated.bytes.len())
            .map_err(|_| "preview length is out of range".to_owned())?,
        storage_bucket: storage.bucket().to_owned(),
        storage_key: key,
        checksum_algorithm,
        checksum_value,
    })
}

fn generate_preview(source: &[u8], variant: PreviewVariant) -> Result<GeneratedPreview, String> {
    if source.is_empty() {
        return Err("source image is empty".to_owned());
    }
    if i64::try_from(source.len()).unwrap_or(i64::MAX) > preview::PREVIEW_MAX_SOURCE_BYTES {
        return Err("source image is too large".to_owned());
    }
    let reader = ImageReader::new(Cursor::new(source))
        .with_guessed_format()
        .map_err(|error| format!("failed to inspect image format: {error}"))?;
    let format = reader
        .format()
        .ok_or_else(|| "unsupported or unknown image format".to_owned())?;
    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif
    ) {
        return Err(format!(
            "image format {format:?} is not supported for previews"
        ));
    }
    let (width, height) = reader
        .into_dimensions()
        .map_err(|error| format!("failed to read image dimensions: {error}"))?;
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels > preview::PREVIEW_MAX_SOURCE_PIXELS {
        return Err(format!(
            "source image has too many pixels ({pixels} > {})",
            preview::PREVIEW_MAX_SOURCE_PIXELS
        ));
    }

    let mut reader = ImageReader::new(Cursor::new(source))
        .with_guessed_format()
        .map_err(|error| format!("failed to inspect image format: {error}"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_EDGE);
    limits.max_image_height = Some(MAX_DECODE_EDGE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| format!("failed to initialize image decoder: {error}"))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|error| format!("failed to decode image: {error}"))?;
    image.apply_orientation(orientation);

    let max_edge = variant.max_edge();
    let resized = if image.width() > max_edge || image.height() > max_edge {
        image.resize(max_edge, max_edge, FilterType::Lanczos3)
    } else {
        image
    };
    let width = resized.width();
    let height = resized.height();

    let mut webp = Vec::new();
    let webp_encoder = WebPEncoder::new_lossless(&mut webp);
    if resized.write_with_encoder(webp_encoder).is_ok() && !webp.is_empty() {
        return Ok(GeneratedPreview {
            bytes: webp,
            content_type: "image/webp",
            extension: "webp",
            width,
            height,
        });
    }

    let mut jpeg = Vec::new();
    let jpeg_encoder = JpegEncoder::new_with_quality(&mut jpeg, 82);
    resized
        .write_with_encoder(jpeg_encoder)
        .map_err(|error| format!("failed to encode preview image: {error}"))?;
    Ok(GeneratedPreview {
        bytes: jpeg,
        content_type: "image/jpeg",
        extension: "jpg",
        width,
        height,
    })
}

pub fn storage_from_env() -> Result<S3Storage, cloudfile_storage::StorageError> {
    Ok(S3Storage::new(cloudfile_storage::S3Config::from_env()?))
}
