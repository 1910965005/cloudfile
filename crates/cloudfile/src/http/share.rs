use std::{
    io::Write,
    pin::Pin,
    task::{Context, Poll},
};

use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use flate2::{Compression, write::GzEncoder};
use http_body::{Body as HttpBody, Frame};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    download::{
        ContentDispositionMode, ResolvedRange, content_disposition, content_disposition_for,
        needs_inline_sandbox_csp, parse_disposition_mode,
    },
    http::{
        download::{range_not_satisfiable, stream_body},
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::{SCOPE_SPACES_READ, SCOPE_SPACES_WRITE},
    },
    identity,
    share::{
        self, ArchiveFormat, PublicArchiveEntry, PublicDownload, PublicShare, PublicShareEntry,
        PublicShareFile, ShareError, ShareLink,
    },
    state::AppState,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicShareContentQuery {
    /// Optional disposition: `attachment` (default) or `inline` (safe MIME allowlist only).
    pub disposition: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateShareLinkRequest {
    pub expires_at: Option<DateTime<Utc>>,
    pub password: Option<String>,
    pub max_downloads: Option<i64>,
    pub max_views: Option<i64>,
    pub pinned_version_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShareLinkDto {
    pub id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub token_prefix: String,
    pub permission: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_accessed_at: Option<DateTime<Utc>>,
    pub password_protected: bool,
    pub max_downloads: Option<i64>,
    pub download_count: i64,
    pub max_views: Option<i64>,
    pub view_count: i64,
    pub pinned_version_id: Option<Uuid>,
}

impl From<ShareLink> for ShareLinkDto {
    fn from(link: ShareLink) -> Self {
        Self {
            id: link.id,
            kind: link.kind,
            node_id: link.node_id,
            token_prefix: link.token_prefix,
            permission: link.permission,
            expires_at: link.expires_at,
            revoked_at: link.revoked_at,
            created_at: link.created_at,
            last_accessed_at: link.last_accessed_at,
            password_protected: link.password_hash.is_some(),
            max_downloads: link.max_downloads,
            download_count: link.download_count,
            max_views: link.max_views,
            view_count: link.view_count,
            pinned_version_id: link.pinned_version_id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedShareLinkResponse {
    /// Plaintext share token (also available later from owner link management).
    pub token: String,
    pub link: ShareLinkDto,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateShareLinkRequest {
    pub expires_at: Option<DateTime<Utc>>,
    /// New password to set; omit/None to keep the existing password.
    pub password: Option<String>,
    /// Remove the existing password.
    #[serde(default)]
    pub clear_password: bool,
    pub max_downloads: Option<i64>,
    pub max_views: Option<i64>,
    pub pinned_version_id: Option<Uuid>,
    /// Full desired revocation state (`false` re-enables an unexpired link).
    #[serde(default)]
    pub revoked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicShareDto {
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: DateTime<Utc>,
    pub password_protected: bool,
}

impl From<PublicShare> for PublicShareDto {
    fn from(value: PublicShare) -> Self {
        Self {
            kind: value.kind,
            node_id: value.node_id,
            name: value.name,
            size_bytes: value.size_bytes,
            content_type: value.content_type,
            updated_at: value.updated_at,
            password_protected: value.password_protected,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicShareEntryDto {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl From<PublicShareEntry> for PublicShareEntryDto {
    fn from(value: PublicShareEntry) -> Self {
        Self {
            id: value.id,
            kind: value.kind,
            name: value.name,
            size_bytes: value.size_bytes,
            content_type: value.content_type,
            updated_at: value.updated_at,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicEntriesQuery {
    pub parent_id: Option<Uuid>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicDownloadQuery {
    /// Entry ID inside a folder share (mutually exclusive with path).
    pub entry: Option<Uuid>,
    /// Path relative to the shared folder root (mutually exclusive with entry).
    pub path: Option<String>,
    /// Archive format for folders: zip (default) or tar.gz.
    pub format: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicUnlockRequest {
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicShareUnlockResponse {
    /// Plaintext short-lived share access token; also set as an HttpOnly cookie.
    pub access_token: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicManifestQuery {
    /// json (default) or aria2.
    pub format: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicManifestEntryDto {
    pub path: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicManifestDto {
    pub name: String,
    pub generated_at: DateTime<Utc>,
    pub entries: Vec<PublicManifestEntryDto>,
}

fn share_access_cookie(
    token: &str,
    access_token: &str,
    max_age_seconds: i64,
    secure_cookies: bool,
) -> String {
    let secure = if secure_cookies { "; Secure" } else { "" };
    format!(
        "{}={access_token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_seconds}{secure}",
        share::share_access_cookie_name(token)
    )
}

fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(value) = value.to_str() else {
            continue;
        };
        for pair in value.split(';') {
            let Some((cookie_name, raw)) = pair.trim().split_once('=') else {
                continue;
            };
            if cookie_name.trim() == name {
                let token = raw.trim();
                if !token.is_empty() {
                    return Some(token.to_owned());
                }
            }
        }
    }
    None
}

fn public_access_token(headers: &HeaderMap, token: &str) -> Option<String> {
    if let Some(value) = headers
        .get("x-share-access")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(value.to_owned());
    }
    let cookie_name = share::share_access_cookie_name(token);
    extract_cookie(headers, &cookie_name)
}

fn public_base_url(headers: &HeaderMap) -> String {
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(host) = host else {
        return String::new();
    };
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| *value == "http" || *value == "https")
        .unwrap_or("http");
    format!("{scheme}://{host}")
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

struct ArchiveBody {
    rx: tokio::sync::mpsc::Receiver<Result<Bytes, BoxError>>,
}

impl HttpBody for ArchiveBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(Ok(bytes))) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(error))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

async fn write_chunk(
    tx: &tokio::sync::mpsc::Sender<Result<Bytes, BoxError>>,
    bytes: impl Into<Bytes>,
) -> Result<(), BoxError> {
    let bytes = bytes.into();
    if bytes.is_empty() {
        return Ok(());
    }
    tx.send(Ok(bytes))
        .await
        .map_err(|error| Box::new(error) as BoxError)
}

fn archive_path(root_name: &str, relative: &str) -> String {
    // Legacy rows created before backslash names were rejected must still
    // produce portable archive entry names (zip-slip protection on Windows).
    let root_name = root_name.replace('\\', "_");
    let relative = relative.replace('\\', "_");
    format!("{root_name}/{relative}")
}

struct ZipCentralEntry {
    name: Vec<u8>,
    crc: u32,
    size: u32,
    offset: u32,
}

async fn write_zip_archive(
    storage: &cloudfile_storage::S3Storage,
    tx: &tokio::sync::mpsc::Sender<Result<Bytes, BoxError>>,
    root_name: &str,
    entries: &[PublicArchiveEntry],
) -> Result<(), BoxError> {
    let mut central = Vec::with_capacity(entries.len());
    let mut total_written: u64 = 0;
    let dos_date: u16 = 0x0021;
    let dos_time: u16 = 0;
    for entry in entries {
        let full_path = archive_path(root_name, &entry.path);
        let name = full_path.into_bytes();
        if name.len() > u16::MAX as usize {
            return Err(Box::new(std::io::Error::other(
                "archive entry name is too long",
            )));
        }
        let offset = u32::try_from(total_written)
            .map_err(|_| Box::new(std::io::Error::other("zip archive exceeds 4 GiB")))?;
        let mut header = Vec::with_capacity(30 + name.len());
        push_u32(&mut header, 0x0403_4b50);
        push_u16(&mut header, 20);
        push_u16(&mut header, 0x0808);
        push_u16(&mut header, 0);
        push_u16(&mut header, dos_time);
        push_u16(&mut header, dos_date);
        push_u32(&mut header, 0);
        push_u32(&mut header, 0);
        push_u32(&mut header, 0);
        push_u16(&mut header, u16::try_from(name.len()).unwrap_or(0));
        push_u16(&mut header, 0);
        header.extend_from_slice(&name);
        write_chunk(tx, header.clone()).await?;
        total_written += header.len() as u64;

        let mut hasher = crc32fast::Hasher::new();
        let mut written: u64 = 0;
        if let Some(key) = entry.object_key.as_deref() {
            let bucket = entry.bucket.as_deref().ok_or_else(|| {
                Box::new(std::io::Error::other("missing archive bucket")) as BoxError
            })?;
            if bucket != storage.bucket() {
                return Err(Box::new(std::io::Error::other(
                    "archive entry is stored in a different bucket",
                )));
            }
            let mut stream = storage.get_object_stream(key, None).await?;
            while let Some(chunk) = stream.next_chunk().await {
                let chunk = chunk?;
                if chunk.is_empty() {
                    continue;
                }
                hasher.update(&chunk);
                written += chunk.len() as u64;
                total_written += chunk.len() as u64;
                write_chunk(tx, chunk).await?;
            }
        }
        if written != entry.size_bytes.max(0) as u64 {
            return Err(Box::new(std::io::Error::other(
                "archive entry size mismatch",
            )));
        }
        let crc = hasher.finalize();
        let size = u32::try_from(written)
            .map_err(|_| Box::new(std::io::Error::other("zip entry exceeds 4 GiB")))?;
        let mut descriptor = Vec::with_capacity(16);
        push_u32(&mut descriptor, 0x0807_4b50);
        push_u32(&mut descriptor, crc);
        push_u32(&mut descriptor, size);
        push_u32(&mut descriptor, size);
        write_chunk(tx, descriptor).await?;
        total_written += 16;
        central.push(ZipCentralEntry {
            name,
            crc,
            size,
            offset,
        });
    }
    let central_offset = u32::try_from(total_written)
        .map_err(|_| Box::new(std::io::Error::other("zip archive exceeds 4 GiB")))?;
    let mut central_bytes = Vec::new();
    for entry in &central {
        push_u32(&mut central_bytes, 0x0201_4b50);
        push_u16(&mut central_bytes, 20);
        push_u16(&mut central_bytes, 20);
        push_u16(&mut central_bytes, 0x0808);
        push_u16(&mut central_bytes, 0);
        push_u16(&mut central_bytes, dos_time);
        push_u16(&mut central_bytes, dos_date);
        push_u32(&mut central_bytes, entry.crc);
        push_u32(&mut central_bytes, entry.size);
        push_u32(&mut central_bytes, entry.size);
        push_u16(
            &mut central_bytes,
            u16::try_from(entry.name.len()).unwrap_or(0),
        );
        push_u16(&mut central_bytes, 0);
        push_u16(&mut central_bytes, 0);
        push_u16(&mut central_bytes, 0);
        push_u16(&mut central_bytes, 0);
        push_u32(&mut central_bytes, 0);
        push_u32(&mut central_bytes, entry.offset);
        central_bytes.extend_from_slice(&entry.name);
    }
    let central_len = central_bytes.len();
    write_chunk(tx, central_bytes).await?;
    let mut end = Vec::with_capacity(22);
    push_u32(&mut end, 0x0605_4b50);
    push_u16(&mut end, 0);
    push_u16(&mut end, 0);
    push_u16(&mut end, u16::try_from(central.len()).unwrap_or(u16::MAX));
    push_u16(&mut end, u16::try_from(central.len()).unwrap_or(u16::MAX));
    push_u32(&mut end, u32::try_from(central_len).unwrap_or(u32::MAX));
    push_u32(&mut end, central_offset);
    push_u16(&mut end, 0);
    write_chunk(tx, end).await?;
    Ok(())
}

fn push_u16(buffer: &mut Vec<u8>, value: u16) {
    buffer.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(buffer: &mut Vec<u8>, value: u32) {
    buffer.extend_from_slice(&value.to_le_bytes());
}

fn tar_path_fields(path: &str) -> (Vec<u8>, Vec<u8>) {
    let bytes = path.as_bytes();
    if bytes.len() <= 100 {
        return (bytes.to_vec(), Vec::new());
    }
    if let Some(split) = path.rfind('/')
        && split <= 155
        && bytes.len() - split - 1 <= 100
    {
        return (bytes[split + 1..].to_vec(), bytes[..split].to_vec());
    }
    let mut end = 100;
    while end > 0 && !path.is_char_boundary(end) {
        end -= 1;
    }
    (bytes[..end].to_vec(), Vec::new())
}

fn tar_header(name: &str, size: u64) -> [u8; 512] {
    let mut header = [0u8; 512];
    let (name_bytes, prefix_bytes) = tar_path_fields(name);
    let copy_len = name_bytes.len().min(100);
    header[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
    let prefix_len = prefix_bytes.len().min(155);
    header[345..345 + prefix_len].copy_from_slice(&prefix_bytes[..prefix_len]);
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    let size_field = format!("{size:011o}\0");
    header[124..136].copy_from_slice(size_field.as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let checksum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    let checksum_field = format!("{checksum:06o}\0 ");
    header[148..156].copy_from_slice(checksum_field.as_bytes());
    header
}

async fn flush_gzip(
    encoder: &mut GzEncoder<Vec<u8>>,
    tx: &tokio::sync::mpsc::Sender<Result<Bytes, BoxError>>,
) -> Result<(), BoxError> {
    let inner = std::mem::take(encoder.get_mut());
    write_chunk(tx, inner).await
}

async fn write_tar_gz_archive(
    storage: &cloudfile_storage::S3Storage,
    tx: &tokio::sync::mpsc::Sender<Result<Bytes, BoxError>>,
    root_name: &str,
    entries: &[PublicArchiveEntry],
) -> Result<(), BoxError> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    for entry in entries {
        let full_path = archive_path(root_name, &entry.path);
        let header = tar_header(&full_path, entry.size_bytes.max(0) as u64);
        encoder.write_all(&header)?;
        flush_gzip(&mut encoder, tx).await?;
        let mut written: u64 = 0;
        if let Some(key) = entry.object_key.as_deref() {
            let bucket = entry.bucket.as_deref().ok_or_else(|| {
                Box::new(std::io::Error::other("missing archive bucket")) as BoxError
            })?;
            if bucket != storage.bucket() {
                return Err(Box::new(std::io::Error::other(
                    "archive entry is stored in a different bucket",
                )));
            }
            let mut stream = storage.get_object_stream(key, None).await?;
            while let Some(chunk) = stream.next_chunk().await {
                let chunk = chunk?;
                if chunk.is_empty() {
                    continue;
                }
                written += chunk.len() as u64;
                encoder.write_all(&chunk)?;
                flush_gzip(&mut encoder, tx).await?;
            }
        }
        if written != entry.size_bytes.max(0) as u64 {
            return Err(Box::new(std::io::Error::other(
                "archive entry size mismatch",
            )));
        }
        let padding = ((512 - (written % 512)) % 512) as usize;
        if padding > 0 {
            encoder.write_all(&vec![0u8; padding])?;
            flush_gzip(&mut encoder, tx).await?;
        }
    }
    encoder.write_all(&[0u8; 1024])?;
    let tail = encoder.finish()?;
    write_chunk(tx, tail).await?;
    Ok(())
}

/// Create a read-only public share link for an active file or folder.
#[utoipa::path(
    post,
    path = "/api/v1/nodes/{node_id}/share-links",
    tag = "shares",
    operation_id = "createShareLink",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    request_body = CreateShareLinkRequest,
    responses(
        (status = 201, description = "Share link created", body = CreatedShareLinkResponse),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn create_share_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
    Json(request): Json<CreateShareLinkRequest>,
) -> Result<(StatusCode, Json<CreatedShareLinkResponse>), ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let (link, token) = share::create_share_link(
        db,
        context.user.id,
        node_id,
        share::CreateShareLinkOptions {
            expires_at: request.expires_at,
            password: request.password,
            max_downloads: request.max_downloads,
            max_views: request.max_views,
            pinned_version_id: request.pinned_version_id,
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedShareLinkResponse {
            token,
            link: ShareLinkDto::from(link),
        }),
    ))
}

/// List active share links for a node.
#[utoipa::path(
    get,
    path = "/api/v1/nodes/{node_id}/share-links",
    tag = "shares",
    operation_id = "listShareLinks",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    responses(
        (status = 200, description = "Active share links", body = Vec<ShareLinkDto>),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn list_share_links(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<Json<Vec<ShareLinkDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let links = share::list_share_links(db, context.user.id, node_id).await?;
    Ok(Json(links.into_iter().map(ShareLinkDto::from).collect()))
}

/// Revoke a share link.
#[utoipa::path(
    delete,
    path = "/api/v1/share-links/{link_id}",
    tag = "shares",
    operation_id = "revokeShareLink",
    params(("link_id" = Uuid, Path, description = "Share link ID")),
    responses(
        (status = 204, description = "Share link revoked"),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Share link not found", body = ErrorResponse)
    )
)]
pub async fn revoke_share_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(link_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    share::revoke_share_link(db, context.user.id, link_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Update editable share link fields owned by the current user.
#[utoipa::path(
    put,
    path = "/api/v1/share-links/{link_id}",
    tag = "shares",
    operation_id = "updateShareLink",
    params(("link_id" = Uuid, Path, description = "Share link ID")),
    request_body = UpdateShareLinkRequest,
    responses(
        (status = 200, description = "Share link updated", body = PublicLinkItemDto),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "API token lacks spaces:write", body = ErrorResponse),
        (status = 404, description = "Share link not found", body = ErrorResponse)
    )
)]
pub async fn update_share_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(link_id): Path<Uuid>,
    Json(request): Json<UpdateShareLinkRequest>,
) -> Result<Json<PublicLinkItemDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let item = share::update_share_link(
        db,
        context.user.id,
        link_id,
        share::UpdateShareLinkOptions {
            expires_at: request.expires_at,
            password: request.password,
            clear_password: request.clear_password,
            max_downloads: request.max_downloads,
            max_views: request.max_views,
            pinned_version_id: request.pinned_version_id,
            revoked: request.revoked,
        },
    )
    .await?;
    Ok(Json(PublicLinkItemDto::from(item)))
}

/// Rotate a share link token owned by the current user.
#[utoipa::path(
    post,
    path = "/api/v1/share-links/{link_id}/rotate-token",
    tag = "shares",
    operation_id = "rotateShareLinkToken",
    params(("link_id" = Uuid, Path, description = "Share link ID")),
    responses(
        (status = 200, description = "Share link token rotated", body = PublicLinkItemDto),
        (status = 403, description = "API token lacks spaces:write", body = ErrorResponse),
        (status = 404, description = "Share link not found", body = ErrorResponse)
    )
)]
pub async fn rotate_share_link_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(link_id): Path<Uuid>,
) -> Result<Json<PublicLinkItemDto>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_WRITE)?;
    let item = share::rotate_share_link_token(db, context.user.id, link_id).await?;
    Ok(Json(PublicLinkItemDto::from(item)))
}

/// Resolve public share metadata. No authentication; token is capability.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}",
    tag = "shares",
    operation_id = "getPublicShare",
    params(("token" = String, Path, description = "Share token")),
    responses(
        (status = 200, description = "Shared node metadata", body = PublicShareDto),
        (status = 404, description = "Share not found, expired or revoked", body = ErrorResponse)
    )
)]
pub async fn get_public_share(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> Result<Json<PublicShareDto>, ApiError> {
    let db = database(&state)?;
    let access = public_access_token(&headers, &token);
    let share = share::resolve_public_share(db, &token, access.as_deref()).await?;
    Ok(Json(PublicShareDto::from(share)))
}

/// Unlock a password-protected public share. Returns a short-lived access
/// token and sets an HttpOnly cookie scoped to this share token.
#[utoipa::path(
    post,
    path = "/api/v1/public/shares/{token}/unlock",
    tag = "shares",
    operation_id = "unlockPublicShare",
    params(("token" = String, Path, description = "Share token")),
    request_body = PublicUnlockRequest,
    responses(
        (status = 200, description = "Share unlocked", body = PublicShareUnlockResponse),
        (status = 400, description = "Share is not password protected", body = ErrorResponse),
        (status = 401, description = "Invalid share password", body = ErrorResponse),
        (status = 404, description = "Share not found, expired or revoked", body = ErrorResponse)
    )
)]
pub async fn unlock_public_share(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Json(request): Json<PublicUnlockRequest>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let web = state.config().web.clone();
    let unlocked = share::unlock_share(
        db,
        &token,
        request.password.as_deref(),
        web.share_access_minutes,
    )
    .await?;
    let max_age = (unlocked.expires_at - Utc::now()).num_seconds().max(0);
    let cookie = share_access_cookie(&token, &unlocked.access_token, max_age, web.cookie_secure);
    let body = PublicShareUnlockResponse {
        access_token: unlocked.access_token,
        expires_at: unlocked.expires_at,
    };
    let mut response = Json(body).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie)
            .map_err(|_| ApiError::internal("failed to build share access cookie"))?,
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

/// List one level of a shared folder. No authentication.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/entries",
    tag = "shares",
    operation_id = "listPublicShareEntries",
    params(
        ("token" = String, Path, description = "Share token"),
        ("parentId" = Option<Uuid>, Query, description = "Folder ID under the shared root")
    ),
    responses(
        (status = 200, description = "Entries in shared folder", body = Vec<PublicShareEntryDto>),
        (status = 404, description = "Share or folder not found", body = ErrorResponse)
    )
)]
pub async fn list_public_share_entries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Query(query): Query<PublicEntriesQuery>,
) -> Result<Json<Vec<PublicShareEntryDto>>, ApiError> {
    let db = database(&state)?;
    let access = public_access_token(&headers, &token);
    let entries =
        share::list_public_folder_entries(db, &token, access.as_deref(), query.parent_id).await?;
    Ok(Json(
        entries.into_iter().map(PublicShareEntryDto::from).collect(),
    ))
}

/// Download content of a file share. No authentication; token is capability.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/content",
    tag = "shares",
    operation_id = "getPublicShareContent",
    params(
        ("token" = String, Path, description = "Share token"),
        ("disposition" = Option<String>, Query, description = "Optional disposition: attachment (default) or inline (safe MIME allowlist only)"),
        ("range" = Option<String>, Header, description = "Optional bytes range, e.g. bytes=0-1023")
    ),
    responses(
        (status = 200, description = "Shared file content stream", body = String, content_type = "application/octet-stream"),
        (status = 206, description = "Partial shared file content stream", body = String, content_type = "application/octet-stream"),
        (status = 400, description = "Invalid Range header or disposition", body = ErrorResponse),
        (status = 404, description = "Share or file not found", body = ErrorResponse),
        (status = 416, description = "Range not satisfiable")
    )
)]
pub async fn get_public_share_content(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Query(query): Query<PublicShareContentQuery>,
) -> Result<Response, ApiError> {
    let disposition_mode = parse_disposition_mode(query.disposition.as_deref())?;
    let range_header = headers
        .get(header::RANGE)
        .map(|value| {
            value
                .to_str()
                .map_err(|_| ApiError::bad_request("Range header is not valid ASCII"))
        })
        .transpose()?;
    let db = database(&state)?;
    let access = public_access_token(&headers, &token);
    let (file, range) = match share::public_file_share_with_range(
        db,
        &token,
        access.as_deref(),
        range_header,
    )
    .await
    {
        Ok(result) => result,
        Err(ShareError::RangeNotSatisfiable(size)) => return range_not_satisfiable(size),
        Err(error) => return Err(error.into()),
    };
    shared_file_response(&state, file, range, disposition_mode).await
}

/// Download a file within a shared folder. No authentication.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/entries/{file_id}/content",
    tag = "shares",
    operation_id = "getPublicSharedFileContent",
    params(
        ("token" = String, Path, description = "Share token"),
        ("file_id" = Uuid, Path, description = "File ID inside the shared folder"),
        ("disposition" = Option<String>, Query, description = "Optional disposition: attachment (default) or inline (safe MIME allowlist only)"),
        ("range" = Option<String>, Header, description = "Optional bytes range, e.g. bytes=0-1023")
    ),
    responses(
        (status = 200, description = "Shared file content stream", body = String, content_type = "application/octet-stream"),
        (status = 206, description = "Partial shared file content stream", body = String, content_type = "application/octet-stream"),
        (status = 400, description = "Invalid Range header or disposition", body = ErrorResponse),
        (status = 404, description = "Share or file not found", body = ErrorResponse),
        (status = 416, description = "Range not satisfiable")
    )
)]
pub async fn get_public_shared_file_content(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((token, file_id)): Path<(String, Uuid)>,
    Query(query): Query<PublicShareContentQuery>,
) -> Result<Response, ApiError> {
    let disposition_mode = parse_disposition_mode(query.disposition.as_deref())?;
    let range_header = headers
        .get(header::RANGE)
        .map(|value| {
            value
                .to_str()
                .map_err(|_| ApiError::bad_request("Range header is not valid ASCII"))
        })
        .transpose()?;
    let db = database(&state)?;
    let access = public_access_token(&headers, &token);
    let (file, range) = match share::public_folder_file_share_with_range(
        db,
        &token,
        access.as_deref(),
        file_id,
        range_header,
    )
    .await
    {
        Ok(result) => result,
        Err(ShareError::RangeNotSatisfiable(size)) => return range_not_satisfiable(size),
        Err(error) => return Err(error.into()),
    };
    shared_file_response(&state, file, range, disposition_mode).await
}

/// Download a public share. Files stream their bytes; folders stream a ZIP
/// (default) or tar.gz archive. `entry`/`path` select a descendant within a
/// folder share; `?download=1` on the page URL redirects here at the edge.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/download",
    tag = "shares",
    operation_id = "downloadPublicShare",
    params(
        ("token" = String, Path, description = "Share token"),
        ("entry" = Option<Uuid>, Query, description = "Entry ID inside folder share"),
        ("path" = Option<String>, Query, description = "Relative path inside folder share"),
        ("format" = Option<String>, Query, description = "Folder archive format: zip or tar.gz")
    ),
    responses(
        (status = 200, description = "File bytes or archive stream", body = String, content_type = "application/octet-stream"),
        (status = 400, description = "Invalid selection/format", body = ErrorResponse),
        (status = 404, description = "Share or entry not found", body = ErrorResponse),
        (status = 413, description = "Archive exceeds limits", body = ErrorResponse)
    )
)]
pub async fn download_public_share(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Query(query): Query<PublicDownloadQuery>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    let access = public_access_token(&headers, &token);
    match share::resolve_public_download(
        db,
        &token,
        access.as_deref(),
        query.entry,
        query.path.as_deref(),
        query.format.as_deref(),
    )
    .await?
    {
        PublicDownload::File(file) => {
            shared_file_response(&state, file, None, ContentDispositionMode::Attachment).await
        }
        PublicDownload::Folder {
            name,
            format,
            entries,
        } => {
            let filename = format!("{name}.{}", format.extension());
            let content_type = match format {
                ArchiveFormat::Zip => "application/zip",
                ArchiveFormat::TarGz => "application/gzip",
            };
            let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, BoxError>>(8);
            let storage = storage.clone();
            let root_name = name.clone();
            tokio::spawn(async move {
                let result = match format {
                    ArchiveFormat::Zip => {
                        write_zip_archive(&storage, &tx, &root_name, &entries).await
                    }
                    ArchiveFormat::TarGz => {
                        write_tar_gz_archive(&storage, &tx, &root_name, &entries).await
                    }
                };
                if let Err(error) = result {
                    let _ = tx
                        .send(Err(
                            Box::new(std::io::Error::other(error.to_string())) as BoxError
                        ))
                        .await;
                }
            });
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, content_type)
                .header(header::CONTENT_DISPOSITION, content_disposition(&filename))
                .header(header::CACHE_CONTROL, "private, no-store")
                .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
                .body(Body::new(ArchiveBody { rx }))
                .map_err(|_| ApiError::internal("failed to build public archive response"))
        }
    }
}

/// Recursive manifest for a folder share, as JSON or aria2 input text.
#[utoipa::path(
    get,
    path = "/api/v1/public/shares/{token}/manifest",
    tag = "shares",
    operation_id = "getPublicShareManifest",
    params(
        ("token" = String, Path, description = "Share token"),
        ("format" = Option<String>, Query, description = "Manifest format: json (default) or aria2")
    ),
    responses(
        (status = 200, description = "Recursive manifest", body = PublicManifestDto),
        (status = 400, description = "Invalid format or non-folder share", body = ErrorResponse),
        (status = 404, description = "Share not found or unavailable", body = ErrorResponse),
        (status = 413, description = "Manifest exceeds limits", body = ErrorResponse)
    )
)]
pub async fn get_public_manifest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Query(query): Query<PublicManifestQuery>,
) -> Result<Response, ApiError> {
    let db = database(&state)?;
    let access = public_access_token(&headers, &token);
    let manifest = share::public_manifest(db, &token, access.as_deref()).await?;
    let format = query
        .format
        .as_deref()
        .unwrap_or("json")
        .trim()
        .to_ascii_lowercase();
    let base = public_base_url(&headers);
    match format.as_str() {
        "" | "json" => {
            let entries = manifest
                .entries
                .iter()
                .map(|entry| {
                    let encoded: String =
                        url::form_urlencoded::byte_serialize(entry.path.as_bytes()).collect();
                    PublicManifestEntryDto {
                        path: entry.path.clone(),
                        size_bytes: entry.size_bytes,
                        content_type: entry.content_type.clone(),
                        download_url: format!("{base}/s/{token}/download?path={encoded}"),
                    }
                })
                .collect();
            let body = PublicManifestDto {
                name: manifest.name,
                generated_at: Utc::now(),
                entries,
            };
            let mut response = Json(body).into_response();
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            );
            Ok(response)
        }
        "aria2" => {
            let mut text = String::new();
            for entry in &manifest.entries {
                let encoded: String =
                    url::form_urlencoded::byte_serialize(entry.path.as_bytes()).collect();
                text.push_str(&format!(
                    "{base}/s/{token}/download?path={encoded}\n  out={}\n",
                    entry.path
                ));
            }
            let mut response = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::CACHE_CONTROL, "private, no-store")
                .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
                .body(Body::from(text))
                .map_err(|_| ApiError::internal("failed to build manifest response"))?;
            response.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&content_disposition(&format!("{}.aria2", manifest.name)))
                    .map_err(|_| ApiError::internal("failed to build manifest response"))?,
            );
            Ok(response)
        }
        _ => Err(ApiError::bad_request("format must be json or aria2")),
    }
}

async fn shared_file_response(
    state: &AppState,
    file: PublicShareFile,
    range: Option<ResolvedRange>,
    disposition_mode: ContentDispositionMode,
) -> Result<Response, ApiError> {
    let storage = state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))?;
    if file.bucket != storage.bucket() {
        return Err(ApiError::internal(
            "shared file is stored in a different bucket",
        ));
    }
    let size_u64 = u64::try_from(file.size_bytes)
        .map_err(|_| ApiError::internal("stored file size is invalid"))?;
    let (status, expected_length) = match range {
        Some(range) => (StatusCode::PARTIAL_CONTENT, range.length()),
        None => (StatusCode::OK, size_u64),
    };
    let content_type = file
        .content_type
        .unwrap_or_else(|| "application/octet-stream".to_owned());
    let (disposition_header, is_inline) =
        content_disposition_for(&file.name, &content_type, disposition_mode);
    let mut builder = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, &content_type)
        .header(header::CONTENT_LENGTH, expected_length.to_string())
        .header(header::CONTENT_DISPOSITION, disposition_header)
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if is_inline && needs_inline_sandbox_csp(&content_type) {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, "sandbox");
    }
    if let Some(range) = range {
        builder = builder.header(header::CONTENT_RANGE, range.content_range(size_u64));
    }
    let body = match file.object_key {
        None => Body::empty(),
        Some(key) => {
            let stream = storage
                .get_object_stream(&key, range.map(|r| (r.start, r.end)))
                .await
                .map_err(|error| match error {
                    cloudfile_storage::StorageError::NotFound(_) => {
                        ApiError::not_found("file content not found")
                    }
                    cloudfile_storage::StorageError::InvalidConfig(message) => {
                        tracing::error!(error = %message, "storage configuration is invalid");
                        ApiError::internal("storage is not configured correctly")
                    }
                    _ => ApiError::bad_gateway("object storage request failed"),
                })?;
            if stream.content_length != expected_length {
                return Err(ApiError::bad_gateway(
                    "object storage returned an unexpected content length",
                ));
            }
            stream_body(stream)
        }
    };
    builder
        .body(body)
        .map_err(|_| ApiError::internal("failed to build shared file response"))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShareListQuery {
    /// Page size (1-200, default 50).
    pub limit: Option<i64>,
    /// Offset (default 0).
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicLinkListQuery {
    /// Page size (1-200, default 50).
    pub limit: Option<i64>,
    /// Offset (default 0).
    pub offset: Option<i64>,
    /// Include revoked links for owner management (default false).
    pub include_revoked: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedByDto {
    pub user_id: Uuid,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedShareDto {
    pub grant_id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub space_kind: String,
    pub parent_id: Option<Uuid>,
    pub source_path: Option<String>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub permission: String,
    pub effect: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub team_name: Option<String>,
    pub shared_by: Option<SharedByDto>,
    pub updated_at: DateTime<Utc>,
}

impl From<share::ReceivedShareItem> for ReceivedShareDto {
    fn from(item: share::ReceivedShareItem) -> Self {
        let shared_by = item.grantor_user_id.map(|user_id| SharedByDto {
            user_id,
            avatar_url: identity::avatar_url(
                user_id,
                item.grantor_avatar_object_key.is_some(),
                item.grantor_avatar_updated_at,
            ),
            display_name: item
                .grantor_display_name
                .unwrap_or_else(|| "未知用户".to_owned()),
            status_emoji: item.grantor_status_emoji,
            status_text: item.grantor_status_text,
        });
        Self {
            grant_id: item.grant_id,
            kind: item.kind,
            node_id: item.node_id,
            name: item.name,
            space_id: item.space_id,
            space_name: item.space_name,
            space_kind: item.space_kind,
            parent_id: item.parent_id,
            source_path: item.source_path,
            size_bytes: item.size_bytes,
            content_type: item.content_type,
            permission: item.permission,
            effect: item.effect,
            expires_at: item.expires_at,
            grantee_type: item.grantee_type,
            grantee_id: item.grantee_id,
            team_name: item.team_name,
            shared_by,
            updated_at: item.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingShareDto {
    pub grant_id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub grantee_name: Option<String>,
    pub permission: String,
    pub effect: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<share::OutgoingShareItem> for OutgoingShareDto {
    fn from(item: share::OutgoingShareItem) -> Self {
        Self {
            grant_id: item.grant_id,
            kind: item.kind,
            node_id: item.node_id,
            name: item.name,
            space_id: item.space_id,
            space_name: item.space_name,
            parent_id: item.parent_id,
            grantee_type: item.grantee_type,
            grantee_id: item.grantee_id,
            grantee_name: item.grantee_name,
            permission: item.permission,
            effect: item.effect,
            expires_at: item.expires_at,
            created_at: item.created_at,
            updated_at: item.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicLinkItemDto {
    pub id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Option<Uuid>,
    pub space_name: Option<String>,
    pub token_prefix: String,
    pub token: Option<String>,
    pub permission: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_accessed_at: Option<DateTime<Utc>>,
    pub password_protected: bool,
    pub max_downloads: Option<i64>,
    pub download_count: i64,
    pub max_views: Option<i64>,
    pub view_count: i64,
    pub pinned_version_id: Option<Uuid>,
    pub pinned_version_no: Option<i32>,
}

impl From<share::PublicLinkItem> for PublicLinkItemDto {
    fn from(item: share::PublicLinkItem) -> Self {
        Self {
            id: item.id,
            kind: item.kind,
            node_id: item.node_id,
            name: item.name,
            space_id: item.space_id,
            space_name: item.space_name,
            token_prefix: item.token_prefix,
            token: item.token,
            permission: item.permission,
            expires_at: item.expires_at,
            revoked_at: item.revoked_at,
            created_at: item.created_at,
            last_accessed_at: item.last_accessed_at,
            password_protected: item.password_protected,
            max_downloads: item.max_downloads,
            download_count: item.download_count,
            max_views: item.max_views,
            view_count: item.view_count,
            pinned_version_id: item.pinned_version_id,
            pinned_version_no: item.pinned_version_no,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeGrantDto {
    pub id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub grantee_name: Option<String>,
    pub permission: String,
    pub effect: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<share::NodeGrantItem> for NodeGrantDto {
    fn from(item: share::NodeGrantItem) -> Self {
        Self {
            id: item.id,
            kind: item.kind,
            node_id: item.node_id,
            grantee_type: item.grantee_type,
            grantee_id: item.grantee_id,
            grantee_name: item.grantee_name,
            permission: item.permission,
            effect: item.effect,
            expires_at: item.expires_at,
            created_at: item.created_at,
            updated_at: item.updated_at,
        }
    }
}

/// List direct node grants received by the current user.
#[utoipa::path(
    get,
    path = "/api/v1/shares/received",
    tag = "shares",
    operation_id = "listReceivedShares",
    params(
        ("limit" = Option<i64>, Query, description = "Page size (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)")
    ),
    responses(
        (status = 200, description = "Received share roots", body = Vec<ReceivedShareDto>),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse)
    )
)]
pub async fn list_received_shares(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ShareListQuery>,
) -> Result<Json<Vec<ReceivedShareDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = share::list_received_shares(
        db,
        context.user.id,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
    .await?;
    Ok(Json(rows.into_iter().map(ReceivedShareDto::from).collect()))
}

/// List node grants managed by the current user.
#[utoipa::path(
    get,
    path = "/api/v1/shares/outgoing",
    tag = "shares",
    operation_id = "listOutgoingShares",
    params(
        ("limit" = Option<i64>, Query, description = "Page size (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)")
    ),
    responses(
        (status = 200, description = "Outgoing share grants", body = Vec<OutgoingShareDto>),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse)
    )
)]
pub async fn list_outgoing_shares(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ShareListQuery>,
) -> Result<Json<Vec<OutgoingShareDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = share::list_outgoing_shares(
        db,
        context.user.id,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
    )
    .await?;
    Ok(Json(rows.into_iter().map(OutgoingShareDto::from).collect()))
}

/// List the current user's public share links for owner management.
#[utoipa::path(
    get,
    path = "/api/v1/shares/public-links",
    tag = "shares",
    operation_id = "listMyPublicLinks",
    params(
        ("limit" = Option<i64>, Query, description = "Page size (1-200, default 50)"),
        ("offset" = Option<i64>, Query, description = "Offset (default 0)"),
        ("includeRevoked" = Option<bool>, Query, description = "Include revoked links (default false)")
    ),
    responses(
        (status = 200, description = "Public share links created by current user", body = Vec<PublicLinkItemDto>),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse)
    )
)]
pub async fn list_my_public_links(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PublicLinkListQuery>,
) -> Result<Json<Vec<PublicLinkItemDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = share::list_my_public_links(
        db,
        context.user.id,
        query.limit.unwrap_or(50),
        query.offset.unwrap_or(0),
        query.include_revoked.unwrap_or(false),
    )
    .await?;
    Ok(Json(
        rows.into_iter().map(PublicLinkItemDto::from).collect(),
    ))
}

/// List grants on a node (space owner/admin).
#[utoipa::path(
    get,
    path = "/api/v1/nodes/{node_id}/grants",
    tag = "shares",
    operation_id = "listNodeGrants",
    params(("node_id" = Uuid, Path, description = "Node ID")),
    responses(
        (status = 200, description = "Node grants", body = Vec<NodeGrantDto>),
        (status = 403, description = "Insufficient permission", body = ErrorResponse),
        (status = 404, description = "Node not found", body = ErrorResponse)
    )
)]
pub async fn list_node_grants(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(node_id): Path<Uuid>,
) -> Result<Json<Vec<NodeGrantDto>>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let rows = share::list_node_grants(db, context.user.id, node_id).await?;
    Ok(Json(rows.into_iter().map(NodeGrantDto::from).collect()))
}

#[allow(dead_code)]
fn _share_error_marker(_: ShareError) {}
