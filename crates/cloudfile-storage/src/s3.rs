use std::{fmt, str::FromStr, time::Duration};

use aws_sdk_s3::{
    Client,
    config::{
        BehaviorVersion, Credentials, Region, RequestChecksumCalculation,
        ResponseChecksumValidation,
    },
    error::ProvideErrorMetadata,
    presigning::PresigningConfig,
    primitives::ByteStream,
    types::{
        ChecksumAlgorithm as SdkChecksumAlgorithm, ChecksumMode, ChecksumType,
        CompletedMultipartUpload, CompletedPart, Delete, ObjectIdentifier,
    },
};
use bytes::Bytes;
use http_body::Body as HttpBody;
use thiserror::Error;

/// Checksum algorithm negotiated with the object storage backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChecksumAlgorithm {
    Crc64Nvme,
    Crc32C,
    Sha256,
}

impl ChecksumAlgorithm {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Crc64Nvme => "CRC64NVME",
            Self::Crc32C => "CRC32C",
            Self::Sha256 => "SHA-256",
        }
    }

    fn sdk(self) -> SdkChecksumAlgorithm {
        match self {
            Self::Crc64Nvme => SdkChecksumAlgorithm::Crc64Nvme,
            Self::Crc32C => SdkChecksumAlgorithm::Crc32C,
            Self::Sha256 => SdkChecksumAlgorithm::Sha256,
        }
    }

    fn supports_full_object_multipart(self) -> bool {
        matches!(self, Self::Crc64Nvme | Self::Crc32C)
    }
}

impl fmt::Display for ChecksumAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ChecksumAlgorithm {
    type Err = StorageError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_uppercase().replace('_', "-").as_str() {
            "CRC64NVME" | "CRC64-NVME" => Ok(Self::Crc64Nvme),
            "CRC32C" => Ok(Self::Crc32C),
            "SHA256" | "SHA-256" => Ok(Self::Sha256),
            other => Err(StorageError::InvalidConfig(format!(
                "unsupported checksum algorithm: {other}"
            ))),
        }
    }
}

/// Configuration required to reach one S3-compatible bucket.
#[derive(Debug, Clone)]
pub struct S3Config {
    pub endpoint: String,
    /// Endpoint used when signing browser-facing presigned URLs. May be a
    /// public hostname while `endpoint` stays on the private network.
    pub public_endpoint: Option<String>,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub force_path_style: bool,
    pub checksum_algorithm: ChecksumAlgorithm,
}

impl S3Config {
    /// Load storage settings from `CLOUDFILE_S3_*` environment variables.
    pub fn from_env() -> Result<Self, StorageError> {
        fn required(name: &str) -> Result<String, StorageError> {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| StorageError::InvalidConfig(format!("{name} is required")))
        }

        let checksum_algorithm = std::env::var("CLOUDFILE_S3_CHECKSUM")
            .unwrap_or_else(|_| "CRC64NVME".to_owned())
            .parse()?;
        let force_path_style = std::env::var("CLOUDFILE_S3_FORCE_PATH_STYLE")
            .map(|value| !matches!(value.as_str(), "0" | "false" | "FALSE"))
            .unwrap_or(true);

        let public_endpoint = std::env::var("CLOUDFILE_S3_PUBLIC_ENDPOINT")
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_owned())
            .filter(|value| !value.is_empty());

        Ok(Self {
            endpoint: required("CLOUDFILE_S3_ENDPOINT")?,
            public_endpoint,
            region: std::env::var("CLOUDFILE_S3_REGION").unwrap_or_else(|_| "us-east-1".to_owned()),
            bucket: std::env::var("CLOUDFILE_S3_BUCKET").unwrap_or_else(|_| "cloudfile".to_owned()),
            access_key_id: required("CLOUDFILE_S3_ACCESS_KEY_ID")?,
            secret_access_key: required("CLOUDFILE_S3_SECRET_ACCESS_KEY")?,
            force_path_style,
            checksum_algorithm,
        })
    }
}

/// Errors surfaced by the storage adapter. Detailed provider errors are kept
/// in the string while callers branch on higher-level variants.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("invalid storage configuration: {0}")]
    InvalidConfig(String),
    #[error("object not found: {0}")]
    NotFound(String),
    #[error("multipart upload not found: {0}")]
    NoSuchUpload(String),
    #[error("object storage request failed: {0}")]
    Backend(String),
    #[error("presigning request failed: {0}")]
    Presign(String),
    #[error("invalid object storage response: {0}")]
    InvalidResponse(String),
}

impl StorageError {
    fn backend(error: impl fmt::Display) -> Self {
        Self::Backend(error.to_string())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteObjectsResult {
    pub deleted: Vec<String>,
    pub failed: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectMetadata {
    pub content_length: u64,
    pub etag: Option<String>,
    pub checksum_crc64_nvme: Option<String>,
    pub checksum_crc32_c: Option<String>,
    pub checksum_sha256: Option<String>,
    pub checksum_type: Option<String>,
}

#[derive(Debug)]
pub struct ObjectStream {
    pub content_length: u64,
    pub content_range: Option<String>,
    pub etag: Option<String>,
    pub content_type: Option<String>,
    body: ByteStream,
}

impl ObjectStream {
    /// Read the next body chunk, preserving backpressure from the caller.
    pub async fn next_chunk(&mut self) -> Option<Result<Bytes, StorageError>> {
        self.body.next().await.map(|chunk| {
            chunk.map_err(|error| {
                StorageError::InvalidResponse(format!("failed to read object body: {error}"))
            })
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadedPart {
    pub part_number: i32,
    pub etag: String,
    pub checksum_crc64_nvme: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompleteResult {
    pub etag: Option<String>,
    pub checksum_crc64_nvme: Option<String>,
    pub checksum_crc32_c: Option<String>,
    pub checksum_sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PresignedRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// S3-compatible storage adapter used by the rest of cloudfile.
#[derive(Debug, Clone)]
pub struct S3Storage {
    client: Client,
    presign_client: Client,
    bucket: String,
    checksum_algorithm: ChecksumAlgorithm,
}

impl S3Storage {
    pub fn new(config: S3Config) -> Self {
        let credentials = Credentials::new(
            config.access_key_id.clone(),
            config.secret_access_key.clone(),
            None,
            None,
            "cloudfile-config",
        );
        let build_client = |endpoint: String| {
            let sdk_config = aws_sdk_s3::Config::builder()
                .behavior_version(BehaviorVersion::latest())
                .region(Region::new(config.region.clone()))
                .endpoint_url(endpoint)
                .credentials_provider(credentials.clone())
                .force_path_style(config.force_path_style)
                // Checksums are requested explicitly per operation so that
                // presigned URLs and streaming calls stay predictable.
                .request_checksum_calculation(RequestChecksumCalculation::WhenRequired)
                .response_checksum_validation(ResponseChecksumValidation::WhenSupported)
                .build();
            Client::from_conf(sdk_config)
        };
        let client = build_client(config.endpoint.clone());
        let presign_client = match config.public_endpoint.clone() {
            Some(endpoint) if endpoint != config.endpoint => build_client(endpoint),
            _ => client.clone(),
        };

        Self {
            client,
            presign_client,
            bucket: config.bucket,
            checksum_algorithm: config.checksum_algorithm,
        }
    }

    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    pub fn checksum_algorithm(&self) -> ChecksumAlgorithm {
        self.checksum_algorithm
    }

    /// Verify that the configured bucket is reachable.
    pub async fn check_bucket(&self) -> Result<(), StorageError> {
        self.client
            .head_bucket()
            .bucket(&self.bucket)
            .send()
            .await
            .map_err(StorageError::backend)?;
        Ok(())
    }

    /// Create the configured bucket if it does not exist yet.
    pub async fn ensure_bucket(&self) -> Result<(), StorageError> {
        match self.client.head_bucket().bucket(&self.bucket).send().await {
            Ok(_) => return Ok(()),
            Err(error) if error.as_service_error().is_some_and(|e| e.is_not_found()) => {}
            Err(error) => return Err(StorageError::backend(error)),
        }

        match self
            .client
            .create_bucket()
            .bucket(&self.bucket)
            .send()
            .await
        {
            Ok(_) => Ok(()),
            Err(error)
                if error.as_service_error().is_some_and(|e| {
                    e.is_bucket_already_owned_by_you() || e.is_bucket_already_exists()
                }) =>
            {
                Ok(())
            }
            Err(error) => Err(StorageError::backend(error)),
        }
    }

    pub async fn put_object(&self, key: &str, body: Bytes) -> Result<CompleteResult, StorageError> {
        let output = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(ByteStream::from(body))
            .checksum_algorithm(self.checksum_algorithm.sdk())
            .send()
            .await
            .map_err(StorageError::backend)?;

        Ok(CompleteResult {
            etag: output.e_tag().map(str::to_owned),
            checksum_crc64_nvme: output.checksum_crc64_nvme().map(str::to_owned),
            checksum_crc32_c: output.checksum_crc32_c().map(str::to_owned),
            checksum_sha256: output.checksum_sha256().map(str::to_owned),
        })
    }

    /// Stream a PutObject request body to object storage without buffering
    /// the whole object in memory. `content_length` must be the exact body
    /// length when known so the backend can enforce request framing.
    pub async fn put_object_stream<B>(
        &self,
        key: &str,
        body: B,
        content_length: Option<u64>,
    ) -> Result<CompleteResult, StorageError>
    where
        B: HttpBody<Data = Bytes> + Send + Sync + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let mut request = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(ByteStream::from_body_1_x(body))
            .checksum_algorithm(self.checksum_algorithm.sdk());
        if let Some(content_length) = content_length {
            request = request.content_length(
                i64::try_from(content_length)
                    .map_err(|_| StorageError::InvalidConfig("object is too large".to_owned()))?,
            );
        }
        let output = request.send().await.map_err(StorageError::backend)?;
        Ok(CompleteResult {
            etag: output.e_tag().map(str::to_owned),
            checksum_crc64_nvme: output.checksum_crc64_nvme().map(str::to_owned),
            checksum_crc32_c: output.checksum_crc32_c().map(str::to_owned),
            checksum_sha256: output.checksum_sha256().map(str::to_owned),
        })
    }

    pub async fn get_object(&self, key: &str) -> Result<Bytes, StorageError> {
        let output = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(StorageError::backend)?;
        collect_body(output.body).await
    }

    /// Read an inclusive byte range (`Range: bytes=start-end`).
    pub async fn get_object_range(
        &self,
        key: &str,
        start: u64,
        end_inclusive: u64,
    ) -> Result<Bytes, StorageError> {
        if end_inclusive < start {
            return Err(StorageError::InvalidConfig(
                "range end must not precede range start".to_owned(),
            ));
        }
        let output = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .range(format!("bytes={start}-{end_inclusive}"))
            .send()
            .await
            .map_err(StorageError::backend)?;
        collect_body(output.body).await
    }

    /// Stream an object or an inclusive byte range without buffering it in
    /// memory. The caller owns backpressure on the returned body.
    pub async fn get_object_stream(
        &self,
        key: &str,
        range: Option<(u64, u64)>,
    ) -> Result<ObjectStream, StorageError> {
        let mut request = self.client.get_object().bucket(&self.bucket).key(key);
        if let Some((start, end_inclusive)) = range {
            if end_inclusive < start {
                return Err(StorageError::InvalidConfig(
                    "range end must not precede range start".to_owned(),
                ));
            }
            request = request.range(format!("bytes={start}-{end_inclusive}"));
        }
        let output = request.send().await.map_err(|error| {
            if error.as_service_error().is_some_and(|e| e.is_no_such_key()) {
                StorageError::NotFound(key.to_owned())
            } else {
                StorageError::backend(error)
            }
        })?;
        let content_length = output
            .content_length()
            .and_then(|value| u64::try_from(value).ok())
            .ok_or_else(|| {
                StorageError::InvalidResponse(
                    "GetObject response is missing content-length".to_owned(),
                )
            })?;
        Ok(ObjectStream {
            content_length,
            content_range: output.content_range().map(str::to_owned),
            etag: output.e_tag().map(str::to_owned),
            content_type: output.content_type().map(str::to_owned),
            body: output.body,
        })
    }

    pub async fn head_object(&self, key: &str) -> Result<ObjectMetadata, StorageError> {
        let output = self
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(key)
            .checksum_mode(ChecksumMode::Enabled)
            .send()
            .await
            .map_err(|error| {
                if error.as_service_error().is_some_and(|e| e.is_not_found()) {
                    StorageError::NotFound(key.to_owned())
                } else {
                    StorageError::backend(error)
                }
            })?;

        let content_length = output
            .content_length()
            .and_then(|value| u64::try_from(value).ok())
            .ok_or_else(|| {
                StorageError::InvalidResponse("HEAD response is missing content-length".to_owned())
            })?;

        Ok(ObjectMetadata {
            content_length,
            etag: output.e_tag().map(str::to_owned),
            checksum_crc64_nvme: output.checksum_crc64_nvme().map(str::to_owned),
            checksum_crc32_c: output.checksum_crc32_c().map(str::to_owned),
            checksum_sha256: output.checksum_sha256().map(str::to_owned),
            checksum_type: output
                .checksum_type()
                .map(|value| value.as_str().to_owned()),
        })
    }

    pub async fn delete_object(&self, key: &str) -> Result<(), StorageError> {
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(StorageError::backend)?;
        Ok(())
    }

    /// Copy an object within the configured bucket using server-side
    /// CopyObject, falling back to a bounded streaming GET/PUT copy when the
    /// backend does not support CopyObject. The fallback never buffers the
    /// whole object in memory.
    pub async fn copy_object_with_fallback(
        &self,
        source_key: &str,
        destination_key: &str,
        expected_size: Option<u64>,
    ) -> Result<CompleteResult, StorageError> {
        match self.copy_object(source_key, destination_key).await {
            Ok(result) => Ok(result),
            Err(copy_error) => {
                tracing::warn!(
                    error = %copy_error,
                    source = %source_key,
                    "CopyObject failed; falling back to streaming GET/PUT copy"
                );
                self.copy_object_streaming(source_key, destination_key, expected_size)
                    .await
            }
        }
    }

    async fn copy_object_streaming(
        &self,
        source_key: &str,
        destination_key: &str,
        expected_size: Option<u64>,
    ) -> Result<CompleteResult, StorageError> {
        let output = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(source_key)
            .send()
            .await
            .map_err(|error| {
                if error.as_service_error().is_some_and(|e| e.is_no_such_key()) {
                    StorageError::NotFound(source_key.to_owned())
                } else {
                    StorageError::backend(error)
                }
            })?;
        let content_length = output
            .content_length()
            .and_then(|value| u64::try_from(value).ok())
            .ok_or_else(|| {
                StorageError::InvalidResponse(
                    "GetObject response is missing content-length".to_owned(),
                )
            })?;
        if let Some(expected) = expected_size
            && content_length != expected
        {
            return Err(StorageError::InvalidResponse(format!(
                "source object length {content_length} does not match expected {expected}"
            )));
        }
        let request = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(destination_key)
            .body(output.body)
            .checksum_algorithm(self.checksum_algorithm.sdk())
            .content_length(
                i64::try_from(expected_size.unwrap_or(content_length))
                    .map_err(|_| StorageError::InvalidConfig("object is too large".to_owned()))?,
            );
        let output = request.send().await.map_err(StorageError::backend)?;
        Ok(CompleteResult {
            etag: output.e_tag().map(str::to_owned),
            checksum_crc64_nvme: output.checksum_crc64_nvme().map(str::to_owned),
            checksum_crc32_c: output.checksum_crc32_c().map(str::to_owned),
            checksum_sha256: output.checksum_sha256().map(str::to_owned),
        })
    }

    /// Copy an object within the configured bucket using server-side
    /// CopyObject, avoiding a download/upload round trip.
    pub async fn copy_object(
        &self,
        source_key: &str,
        destination_key: &str,
    ) -> Result<CompleteResult, StorageError> {
        let copy_source = format!("{}/{}", self.bucket, source_key);
        let output = self
            .client
            .copy_object()
            .bucket(&self.bucket)
            .key(destination_key)
            .copy_source(copy_source)
            .send()
            .await
            .map_err(StorageError::backend)?;
        Ok(CompleteResult {
            etag: output
                .copy_object_result()
                .and_then(|result| result.e_tag())
                .map(str::to_owned),
            checksum_crc64_nvme: None,
            checksum_crc32_c: None,
            checksum_sha256: None,
        })
    }

    /// Delete objects in batches of at most 1000 keys using S3 DeleteObjects.
    /// The result reports per-key failures; absent keys are idempotent.
    pub async fn delete_objects(
        &self,
        keys: &[String],
    ) -> Result<DeleteObjectsResult, StorageError> {
        let mut result = DeleteObjectsResult::default();
        for chunk in keys.chunks(1000) {
            if chunk.is_empty() {
                continue;
            }
            let objects = chunk
                .iter()
                .map(|key| {
                    ObjectIdentifier::builder()
                        .key(key)
                        .build()
                        .map_err(|error| {
                            StorageError::InvalidConfig(format!(
                                "failed to build delete identifier: {error}"
                            ))
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let delete = Delete::builder()
                .set_objects(Some(objects))
                .quiet(true)
                .build()
                .map_err(|error| {
                    StorageError::InvalidConfig(format!("failed to build delete request: {error}"))
                })?;
            let output = self
                .client
                .delete_objects()
                .bucket(&self.bucket)
                .delete(delete)
                .send()
                .await
                .map_err(StorageError::backend)?;
            let mut failed_keys = std::collections::BTreeSet::new();
            for item in output.errors() {
                let key = item.key().unwrap_or_default().to_owned();
                let message = item
                    .message()
                    .unwrap_or("object deletion failed")
                    .to_owned();
                failed_keys.insert(key.clone());
                result.failed.push((key, message));
            }
            for key in chunk {
                if !failed_keys.contains(key) {
                    result.deleted.push(key.clone());
                }
            }
        }
        Ok(result)
    }

    pub async fn create_multipart_upload(&self, key: &str) -> Result<String, StorageError> {
        let mut request = self
            .client
            .create_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .checksum_algorithm(self.checksum_algorithm.sdk());
        if self.checksum_algorithm.supports_full_object_multipart() {
            request = request.checksum_type(ChecksumType::FullObject);
        }
        let output = request.send().await.map_err(StorageError::backend)?;
        output.upload_id().map(str::to_owned).ok_or_else(|| {
            StorageError::InvalidResponse(
                "CreateMultipartUpload response is missing upload ID".to_owned(),
            )
        })
    }

    pub async fn upload_part(
        &self,
        key: &str,
        upload_id: &str,
        part_number: i32,
        body: Bytes,
    ) -> Result<UploadedPart, StorageError> {
        let content_length = i64::try_from(body.len())
            .map_err(|_| StorageError::InvalidConfig("part is too large".to_owned()))?;
        let output = self
            .client
            .upload_part()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .part_number(part_number)
            .content_length(content_length)
            .body(ByteStream::from(body))
            .checksum_algorithm(self.checksum_algorithm.sdk())
            .send()
            .await
            .map_err(|error| {
                if error
                    .as_service_error()
                    .is_some_and(|service| service.code() == Some("NoSuchUpload"))
                {
                    StorageError::NoSuchUpload(format!("{key} ({upload_id})"))
                } else {
                    StorageError::backend(error)
                }
            })?;

        let etag = output.e_tag().map(str::to_owned).ok_or_else(|| {
            StorageError::InvalidResponse("UploadPart response is missing ETag".to_owned())
        })?;

        Ok(UploadedPart {
            part_number,
            etag,
            checksum_crc64_nvme: output.checksum_crc64_nvme().map(str::to_owned),
            size: None,
        })
    }

    /// Stream one logical part to S3 UploadPart using an exact declared size.
    pub async fn upload_part_stream<B>(
        &self,
        key: &str,
        upload_id: &str,
        part_number: i32,
        body: B,
        content_length: u64,
    ) -> Result<UploadedPart, StorageError>
    where
        B: HttpBody<Data = Bytes> + Send + Sync + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let content_length = i64::try_from(content_length)
            .map_err(|_| StorageError::InvalidConfig("part is too large".to_owned()))?;
        let output = self
            .client
            .upload_part()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .part_number(part_number)
            .content_length(content_length)
            .body(ByteStream::from_body_1_x(body))
            .checksum_algorithm(self.checksum_algorithm.sdk())
            .send()
            .await
            .map_err(|error| {
                if error
                    .as_service_error()
                    .is_some_and(|service| service.code() == Some("NoSuchUpload"))
                {
                    StorageError::NoSuchUpload(format!("{key} ({upload_id})"))
                } else {
                    StorageError::backend(error)
                }
            })?;

        let etag = output.e_tag().map(str::to_owned).ok_or_else(|| {
            StorageError::InvalidResponse("UploadPart response is missing ETag".to_owned())
        })?;
        Ok(UploadedPart {
            part_number,
            etag,
            checksum_crc64_nvme: output.checksum_crc64_nvme().map(str::to_owned),
            size: Some(content_length.max(0) as u64),
        })
    }

    /// List every uploaded part, following `NextPartNumberMarker` pagination.
    pub async fn list_parts(
        &self,
        key: &str,
        upload_id: &str,
    ) -> Result<Vec<UploadedPart>, StorageError> {
        let mut parts = Vec::new();
        let mut marker: Option<String> = None;

        loop {
            let mut request = self
                .client
                .list_parts()
                .bucket(&self.bucket)
                .key(key)
                .upload_id(upload_id)
                .max_parts(1000);
            if let Some(marker) = marker.as_deref() {
                request = request.part_number_marker(marker);
            }
            let output = request.send().await.map_err(|error| {
                if error
                    .as_service_error()
                    .is_some_and(|service| service.code() == Some("NoSuchUpload"))
                {
                    StorageError::NoSuchUpload(format!("{key} ({upload_id})"))
                } else {
                    StorageError::backend(error)
                }
            })?;

            parts.extend(output.parts().iter().map(|part| UploadedPart {
                part_number: part.part_number().unwrap_or_default(),
                etag: part.e_tag().unwrap_or_default().to_owned(),
                checksum_crc64_nvme: part.checksum_crc64_nvme().map(str::to_owned),
                size: part.size().and_then(|value| u64::try_from(value).ok()),
            }));

            if !output.is_truncated().unwrap_or(false) {
                break;
            }
            marker = output.next_part_number_marker().map(str::to_owned);
            if marker.is_none() {
                break;
            }
        }

        Ok(parts)
    }

    pub async fn complete_multipart_upload(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[UploadedPart],
        full_checksum: Option<&str>,
        object_size: Option<u64>,
    ) -> Result<CompleteResult, StorageError> {
        let completed_parts = parts
            .iter()
            .map(|part| {
                CompletedPart::builder()
                    .part_number(part.part_number)
                    .e_tag(&part.etag)
                    .build()
            })
            .collect::<Vec<_>>();
        let multipart_upload = CompletedMultipartUpload::builder()
            .set_parts(Some(completed_parts))
            .build();

        let mut request = self
            .client
            .complete_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .multipart_upload(multipart_upload);

        if let Some(object_size) = object_size {
            request = request.mpu_object_size(
                i64::try_from(object_size)
                    .map_err(|_| StorageError::InvalidConfig("object is too large".to_owned()))?,
            );
        }

        if self.checksum_algorithm.supports_full_object_multipart() {
            request = request.checksum_type(ChecksumType::FullObject);
            if let Some(checksum) = full_checksum {
                request = match self.checksum_algorithm {
                    ChecksumAlgorithm::Crc64Nvme => request.checksum_crc64_nvme(checksum),
                    ChecksumAlgorithm::Crc32C => request.checksum_crc32_c(checksum),
                    ChecksumAlgorithm::Sha256 => {
                        unreachable!("SHA-256 has no full-object multipart checksum")
                    }
                };
            }
        }

        let output = request.send().await.map_err(|error| {
            if error
                .as_service_error()
                .is_some_and(|service| service.code() == Some("NoSuchUpload"))
            {
                StorageError::NoSuchUpload(format!("{key} ({upload_id})"))
            } else {
                StorageError::backend(error)
            }
        })?;
        Ok(CompleteResult {
            etag: output.e_tag().map(str::to_owned),
            checksum_crc64_nvme: output.checksum_crc64_nvme().map(str::to_owned),
            checksum_crc32_c: output.checksum_crc32_c().map(str::to_owned),
            checksum_sha256: output.checksum_sha256().map(str::to_owned),
        })
    }

    /// List in-progress multipart uploads whose object key exactly matches
    /// `key`. Used by crash recovery when the DB row never recorded the S3
    /// multipart upload ID.
    pub async fn list_multipart_uploads_for_key(
        &self,
        key: &str,
    ) -> Result<Vec<String>, StorageError> {
        let mut upload_ids = Vec::new();
        let mut key_marker: Option<String> = None;
        let mut upload_id_marker: Option<String> = None;
        loop {
            let mut request = self
                .client
                .list_multipart_uploads()
                .bucket(&self.bucket)
                .prefix(key);
            if let Some(marker) = key_marker.as_deref() {
                request = request.key_marker(marker);
            }
            if let Some(marker) = upload_id_marker.as_deref() {
                request = request.upload_id_marker(marker);
            }
            let output = request.send().await.map_err(StorageError::backend)?;
            for upload in output.uploads() {
                if upload.key() == Some(key)
                    && let Some(upload_id) = upload.upload_id()
                {
                    upload_ids.push(upload_id.to_owned());
                }
            }
            if !output.is_truncated().unwrap_or(false) {
                break;
            }
            key_marker = output.next_key_marker().map(str::to_owned);
            upload_id_marker = output.next_upload_id_marker().map(str::to_owned);
            if key_marker.is_none() && upload_id_marker.is_none() {
                break;
            }
        }
        Ok(upload_ids)
    }

    /// Abort every unfinished multipart upload for an exact object key.
    pub async fn abort_multipart_uploads_for_key(&self, key: &str) -> Result<usize, StorageError> {
        let upload_ids = self.list_multipart_uploads_for_key(key).await?;
        let mut aborted = 0;
        for upload_id in &upload_ids {
            self.abort_multipart_upload(key, upload_id).await?;
            aborted += 1;
        }
        Ok(aborted)
    }

    pub async fn abort_multipart_upload(
        &self,
        key: &str,
        upload_id: &str,
    ) -> Result<(), StorageError> {
        match self
            .client
            .abort_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .send()
            .await
        {
            Ok(_) => Ok(()),
            Err(error)
                if error
                    .as_service_error()
                    .is_some_and(|service| service.code() == Some("NoSuchUpload")) =>
            {
                Ok(())
            }
            Err(error) => Err(StorageError::backend(error)),
        }
    }

    pub async fn presign_put(
        &self,
        key: &str,
        expires_in: Duration,
    ) -> Result<PresignedRequest, StorageError> {
        self.presign_put_with_checksum(key, None, expires_in).await
    }

    /// Presign a single PutObject request, optionally binding an expected
    /// checksum header into the signature so the backend rejects tampered or
    /// truncated bodies.
    pub async fn presign_put_with_checksum(
        &self,
        key: &str,
        checksum: Option<&str>,
        expires_in: Duration,
    ) -> Result<PresignedRequest, StorageError> {
        let config = presign_config(expires_in)?;
        let mut request = self
            .presign_client
            .put_object()
            .bucket(&self.bucket)
            .key(key);
        if let Some(checksum) = checksum {
            request = request.checksum_algorithm(self.checksum_algorithm.sdk());
            request = match self.checksum_algorithm {
                ChecksumAlgorithm::Crc64Nvme => request.checksum_crc64_nvme(checksum),
                ChecksumAlgorithm::Crc32C => request.checksum_crc32_c(checksum),
                ChecksumAlgorithm::Sha256 => request.checksum_sha256(checksum),
            };
        }
        let request = request
            .presigned(config)
            .await
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        Ok(presigned("PUT", &request))
    }

    pub async fn presign_get(
        &self,
        key: &str,
        expires_in: Duration,
    ) -> Result<PresignedRequest, StorageError> {
        self.presign_get_with_options(key, None, None, expires_in)
            .await
    }

    /// Presign a GetObject request and optionally override response metadata
    /// such as `Content-Disposition` for browser downloads.
    pub async fn presign_get_with_options(
        &self,
        key: &str,
        content_disposition: Option<&str>,
        content_type: Option<&str>,
        expires_in: Duration,
    ) -> Result<PresignedRequest, StorageError> {
        let config = presign_config(expires_in)?;
        let mut request = self
            .presign_client
            .get_object()
            .bucket(&self.bucket)
            .key(key);
        if let Some(value) = content_disposition {
            request = request.response_content_disposition(value);
        }
        if let Some(value) = content_type {
            request = request.response_content_type(value);
        }
        let request = request
            .presigned(config)
            .await
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        Ok(presigned("GET", &request))
    }

    /// Presign an UploadPart request.
    ///
    /// Multipart uploads created with a checksum algorithm require the client
    /// to send the part checksum with the part. The checksum header is part of
    /// the signature, so callers must compute it before requesting the URL.
    pub async fn presign_upload_part(
        &self,
        key: &str,
        upload_id: &str,
        part_number: i32,
        part_checksum: &str,
        expires_in: Duration,
    ) -> Result<PresignedRequest, StorageError> {
        let config = presign_config(expires_in)?;
        let mut request = self
            .presign_client
            .upload_part()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .part_number(part_number)
            .checksum_algorithm(self.checksum_algorithm.sdk());
        request = match self.checksum_algorithm {
            ChecksumAlgorithm::Crc64Nvme => request.checksum_crc64_nvme(part_checksum),
            ChecksumAlgorithm::Crc32C => request.checksum_crc32_c(part_checksum),
            ChecksumAlgorithm::Sha256 => request.checksum_sha256(part_checksum),
        };
        let request = request
            .presigned(config)
            .await
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        Ok(presigned("PUT", &request))
    }
}

async fn collect_body(body: ByteStream) -> Result<Bytes, StorageError> {
    body.collect()
        .await
        .map(|aggregated| aggregated.into_bytes())
        .map_err(|error| StorageError::InvalidResponse(format!("failed to read body: {error}")))
}

fn presign_config(expires_in: Duration) -> Result<PresigningConfig, StorageError> {
    PresigningConfig::expires_in(expires_in)
        .map_err(|error| StorageError::Presign(error.to_string()))
}

fn presigned(
    method: &'static str,
    request: &aws_sdk_s3::presigning::PresignedRequest,
) -> PresignedRequest {
    PresignedRequest {
        method,
        url: request.uri().to_owned(),
        headers: request
            .headers()
            .filter(|(name, _)| !name.eq_ignore_ascii_case("host"))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(public_endpoint: Option<&str>) -> S3Config {
        S3Config {
            endpoint: "http://internal-storage:9000".to_owned(),
            public_endpoint: public_endpoint.map(str::to_owned),
            region: "us-east-1".to_owned(),
            bucket: "bucket".to_owned(),
            access_key_id: "access".to_owned(),
            secret_access_key: "secret".to_owned(),
            force_path_style: true,
            checksum_algorithm: ChecksumAlgorithm::Crc64Nvme,
        }
    }

    #[tokio::test]
    async fn presigned_urls_use_public_endpoint_and_checksum_header() {
        let storage = S3Storage::new(test_config(Some("https://uploads.example.test")));
        let signed = storage
            .presign_put_with_checksum("blobs/test", Some("AAAAAAAAAAA="), Duration::from_secs(60))
            .await
            .expect("presigning does not require network access");
        assert!(
            signed
                .url
                .starts_with("https://uploads.example.test/bucket/blobs/test?"),
            "unexpected presigned URL: {}",
            signed.url
        );
        assert!(signed.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("x-amz-checksum-crc64nvme") && value == "AAAAAAAAAAA="
        }));
    }
}
