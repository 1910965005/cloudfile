#![forbid(unsafe_code)]

//! Upload and download engine for the shared cloudfile client kernel.
//!
//! Owns single/multipart/presigned uploads, fallback, concurrency, resume,
//! CRC64NVME, Range/version downloads, progress and cancellation. It depends
//! on `cloudfile-sdk` and `cloudfile-store` only and never reaches server
//! crates or the CLI UI layer.

pub mod download;
pub mod progress;
pub mod upload;

pub use download::{DownloadRequest, download_file};
pub use progress::{
    FileWriter, NoopProgress, ProgressSink, TokioFileWriter, TransferPhase, TransferProgress,
};
pub use upload::{
    UploadMode, UploadParams, UploadResult, collect_local_files, crc64_nvme_base64,
    guess_content_type, upload_file,
};
