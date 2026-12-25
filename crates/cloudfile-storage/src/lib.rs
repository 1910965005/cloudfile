#![forbid(unsafe_code)]

//! Object storage adapters and compatibility helpers.
//!
//! Business modules depend on this crate instead of calling the AWS SDK
//! directly, which keeps endpoint, path-style and checksum decisions in one
//! place.

pub mod s3;

pub use s3::{
    ChecksumAlgorithm, CompleteResult, DeleteObjectsResult, ObjectMetadata, ObjectStream,
    PresignedRequest, S3Config, S3Storage, StorageError, UploadedPart,
};
