#![forbid(unsafe_code)]

//! Upload and download engine for the shared cloudfile client kernel.
//!
//! Owns single/multipart/presigned uploads, fallback, concurrency, resume,
//! CRC64NVME, Range/version downloads, atomic local writes, progress and
//! cancellation. It depends on `cloudfile-sdk` and `cloudfile-store` only.

pub mod download;
pub mod progress;
pub mod upload;
