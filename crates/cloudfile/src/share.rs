//! Public read-only share links (stage 11). New tokens are random UUIDv4
//! values stored directly for owner management while legacy links keep their
//! SHA-256 hash; public endpoints validate expiry, revocation and active node
//! state before exposing metadata or content.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    download::{DownloadError, ResolvedRange, parse_range_header},
    identity,
    spaces::{self, SpaceError, SpaceRole},
};

#[derive(Debug)]
pub enum ShareError {
    Database(sqlx::Error),
    Space(SpaceError),
    Validation(String),
    NotFound,
    Forbidden,
    PasswordRequired,
    InvalidPassword,
    Random(String),
    TooLarge(String),
    RangeNotSatisfiable(u64),
}

impl From<sqlx::Error> for ShareError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<SpaceError> for ShareError {
    fn from(error: SpaceError) -> Self {
        Self::Space(error)
    }
}

impl std::fmt::Display for ShareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Space(error) => write!(f, "space error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::PasswordRequired => f.write_str("share password is required"),
            Self::InvalidPassword => f.write_str("invalid share password"),
            Self::Random(message) => f.write_str(message),
            Self::TooLarge(message) => f.write_str(message),
            Self::RangeNotSatisfiable(_) => f.write_str("range not satisfiable"),
        }
    }
}

impl std::error::Error for ShareError {}

#[derive(Debug, Clone, FromRow)]
pub struct ShareLink {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub token_hash: String,
    pub token_prefix: String,
    pub token: Option<String>,
    pub permission: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub last_accessed_at: Option<DateTime<Utc>>,
    pub password_hash: Option<String>,
    pub max_downloads: Option<i64>,
    pub download_count: i64,
    pub max_views: Option<i64>,
    pub view_count: i64,
    pub pinned_version_id: Option<Uuid>,
}

pub const SHARE_LINK_COLUMNS: &str = "id, tenant_id, node_id, token_hash, token_prefix, token, \
    permission, expires_at, revoked_at, created_by, created_at, last_accessed_at, \
    password_hash, max_downloads, download_count, max_views, view_count, pinned_version_id";

#[derive(Debug, Clone)]
pub struct CreateShareLinkOptions {
    pub expires_at: Option<DateTime<Utc>>,
    pub password: Option<String>,
    pub max_downloads: Option<i64>,
    pub max_views: Option<i64>,
    pub pinned_version_id: Option<Uuid>,
}

#[derive(Debug, Clone)]
pub struct UpdateShareLinkOptions {
    pub expires_at: Option<DateTime<Utc>>,
    pub password: Option<String>,
    pub clear_password: bool,
    pub max_downloads: Option<i64>,
    pub max_views: Option<i64>,
    pub pinned_version_id: Option<Uuid>,
    pub revoked: bool,
}

#[derive(Debug, Clone)]
pub struct ShareUnlock {
    pub access_token: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PublicManifestEntry {
    pub path: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PublicManifest {
    pub name: String,
    pub entries: Vec<PublicManifestEntry>,
}

#[derive(Debug, Clone)]
pub struct PublicShare {
    pub link_id: Uuid,
    pub tenant_id: Uuid,
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: DateTime<Utc>,
    pub password_protected: bool,
}

#[derive(Debug, Clone)]
pub struct PublicShareEntry {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: DateTime<Utc>,
}

const PUBLIC_ARCHIVE_MAX_ENTRIES: usize = 10_000;
const PUBLIC_ARCHIVE_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024 - 1;

fn validate_limit(name: &str, value: Option<i64>) -> Result<Option<i64>, ShareError> {
    match value {
        None => Ok(None),
        Some(value) if (1..=1_000_000).contains(&value) => Ok(Some(value)),
        Some(_) => Err(ShareError::Validation(format!(
            "{name} must be between 1 and 1000000"
        ))),
    }
}

fn validate_share_password(password: Option<&str>) -> Result<Option<&str>, ShareError> {
    match password {
        None => Ok(None),
        Some(password) => {
            let length = password.chars().count();
            if !(4..=128).contains(&length) {
                return Err(ShareError::Validation(
                    "password must be between 4 and 128 characters".to_owned(),
                ));
            }
            Ok(Some(password))
        }
    }
}

fn generate_access_token() -> Result<String, ShareError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| ShareError::Random(format!("failed to generate access token: {error}")))?;
    Ok(format!("cfss_{}", URL_SAFE_NO_PAD.encode(bytes)))
}

pub fn share_access_cookie_name(token: &str) -> String {
    let suffix: String = token
        .chars()
        .take(16)
        .filter(|value| value.is_ascii_alphanumeric() || *value == '_' || *value == '-')
        .collect();
    format!("cf_share_{suffix}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    TarGz,
}

impl ArchiveFormat {
    pub fn parse(value: Option<&str>) -> Result<Self, ShareError> {
        match value.unwrap_or("zip").trim().to_ascii_lowercase().as_str() {
            "" | "zip" => Ok(Self::Zip),
            "tar.gz" | "tgz" => Ok(Self::TarGz),
            other => Err(ShareError::Validation(format!(
                "archive format must be zip or tar.gz, got {other}"
            ))),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PublicArchiveEntry {
    /// Relative path within the archive root (uses `/` separators).
    pub path: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub bucket: Option<String>,
    pub object_key: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PublicDownload {
    File(PublicShareFile),
    Folder {
        name: String,
        format: ArchiveFormat,
        entries: Vec<PublicArchiveEntry>,
    },
}

type PublicShareRow = (
    Uuid,
    String,
    String,
    Option<i64>,
    Option<String>,
    DateTime<Utc>,
);

type PublicEntryRow = (
    Uuid,
    String,
    String,
    Option<i64>,
    Option<String>,
    DateTime<Utc>,
);

type PublicFileRow = (String, i64, Option<String>, String, Option<String>);

type ArchiveEntryRow = (String, i64, Option<String>, Option<String>, Option<String>);

#[derive(Debug, Clone)]
pub struct PublicShareFile {
    pub file_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub bucket: String,
    pub object_key: Option<String>,
}

fn generate_token() -> Result<String, ShareError> {
    Ok(Uuid::new_v4().to_string())
}

pub fn hash_share_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn token_prefix(token: &str) -> String {
    token.chars().take(12).collect()
}

async fn node_space_active(
    conn: &mut PgConnection,
    tenant_id: Option<Uuid>,
    node_id: Uuid,
) -> Result<Option<(Uuid, Uuid, String)>, ShareError> {
    let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT tenant_id, space_id, kind FROM node \
         WHERE id = $1 AND deleted_at IS NULL \
           AND (kind = 'file' OR staging_job_id IS NULL)",
    )
    .bind(node_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.filter(|(tenant, _, _)| tenant_id.is_none_or(|expected| expected == *tenant)))
}

/// Create a read-only share link for an active file/folder. Returns the record
/// and the plaintext token (the only time the plaintext is available).
pub async fn create_share_link(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    options: CreateShareLinkOptions,
) -> Result<(ShareLink, String), ShareError> {
    if let Some(expires_at) = options.expires_at
        && expires_at <= Utc::now()
    {
        return Err(ShareError::Validation(
            "expiresAt must be in the future".to_owned(),
        ));
    }
    let password = validate_share_password(options.password.as_deref())?;
    let max_downloads = validate_limit("maxDownloads", options.max_downloads)?;
    let max_views = validate_limit("maxViews", options.max_views)?;
    let mut tx = pool.begin().await?;
    let Some((tenant_id, space_id, kind)) = node_space_active(&mut tx, None, node_id).await? else {
        return Err(ShareError::NotFound);
    };
    let role = spaces::space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(ShareError::NotFound)?;
    if role < SpaceRole::Editor {
        return Err(ShareError::Forbidden);
    }
    if let Some(version_id) = options.pinned_version_id {
        if kind != "file" {
            return Err(ShareError::Validation(
                "pinnedVersionId is only supported for file shares".to_owned(),
            ));
        }
        let belongs: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM file_version \
             WHERE id = $1 AND tenant_id = $2 AND node_id = $3)",
        )
        .bind(version_id)
        .bind(tenant_id)
        .bind(node_id)
        .fetch_one(&mut *tx)
        .await?;
        if !belongs {
            return Err(ShareError::Validation(
                "pinnedVersionId does not belong to this file".to_owned(),
            ));
        }
    }
    let password_hash = match password {
        Some(password) => Some(
            identity::hash_password(password)
                .map_err(|error| ShareError::Random(format!("password hash failed: {error}")))?,
        ),
        None => None,
    };
    let token = generate_token()?;
    let token_hash = hash_share_token(&token);
    let prefix = token_prefix(&token);
    let link_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO share_link \
         (id, tenant_id, node_id, token_hash, token_prefix, token, permission, \
          expires_at, created_by, password_hash, max_downloads, max_views, pinned_version_id) \
         VALUES ($1, $2, $3, $4, $5, $6, 'read', $7, $8, $9, $10, $11, $12)",
    )
    .bind(link_id)
    .bind(tenant_id)
    .bind(node_id)
    .bind(&token_hash)
    .bind(&prefix)
    .bind(&token)
    .bind(options.expires_at)
    .bind(actor_id)
    .bind(&password_hash)
    .bind(max_downloads)
    .bind(max_views)
    .bind(options.pinned_version_id)
    .execute(&mut *tx)
    .await?;
    let link = sqlx::query_as::<_, ShareLink>(
        "SELECT sl.id, sl.tenant_id, n.kind, sl.node_id, sl.token_hash, sl.token_prefix, sl.token, \
                sl.permission, sl.expires_at, sl.revoked_at, sl.created_by, sl.created_at, \
                sl.last_accessed_at, sl.password_hash, sl.max_downloads, sl.download_count, \
                sl.max_views, sl.view_count, sl.pinned_version_id \
         FROM share_link sl JOIN node n ON n.id = sl.node_id AND n.tenant_id = sl.tenant_id \
         WHERE sl.id = $1",
    )
    .bind(link_id)
    .fetch_one(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("share_link.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("share_link", link.id)
            .metadata(json!({
                "kind": kind,
                "nodeId": node_id,
                "tokenPrefix": prefix,
                "expiresAt": options.expires_at,
                "passwordProtected": password_hash.is_some(),
                "maxDownloads": max_downloads,
                "maxViews": max_views,
                "pinnedVersionId": options.pinned_version_id,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok((link, token))
}

/// List active (non-revoked) share links for a node. Requires editor role.
pub async fn list_share_links(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<Vec<ShareLink>, ShareError> {
    let mut tx = pool.begin().await?;
    let Some((tenant_id, space_id, _)) = node_space_active(&mut tx, None, node_id).await? else {
        return Err(ShareError::NotFound);
    };
    let role = spaces::space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(ShareError::NotFound)?;
    if role < SpaceRole::Editor {
        return Err(ShareError::Forbidden);
    }
    let links = sqlx::query_as::<_, ShareLink>(
        "SELECT sl.id, sl.tenant_id, n.kind, sl.node_id, sl.token_hash, sl.token_prefix, sl.token, \
                sl.permission, sl.expires_at, sl.revoked_at, sl.created_by, sl.created_at, \
                sl.last_accessed_at, sl.password_hash, sl.max_downloads, sl.download_count, \
                sl.max_views, sl.view_count, sl.pinned_version_id \
         FROM share_link sl JOIN node n ON n.id = sl.node_id AND n.tenant_id = sl.tenant_id \
         WHERE sl.tenant_id = $1 AND sl.node_id = $2 AND sl.revoked_at IS NULL \
         ORDER BY sl.created_at DESC",
    )
    .bind(tenant_id)
    .bind(node_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(links)
}

/// Revoke a share link. Requires editor role on the linked node's space.
pub async fn revoke_share_link(
    pool: &PgPool,
    actor_id: Uuid,
    link_id: Uuid,
) -> Result<(), ShareError> {
    let mut tx = pool.begin().await?;
    let Some((tenant_id, node_id)) = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT tenant_id, node_id FROM share_link \
         WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
    )
    .bind(link_id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Err(ShareError::NotFound);
    };
    let node_info: Option<(Uuid, String)> =
        sqlx::query_as("SELECT space_id, kind FROM node WHERE id = $1 AND tenant_id = $2")
            .bind(node_id)
            .bind(tenant_id)
            .fetch_optional(&mut *tx)
            .await?;
    let kind = node_info
        .as_ref()
        .map(|(_, k)| k.clone())
        .unwrap_or_default();
    if let Some((space_id, _)) = node_info {
        let role = spaces::space_role_for_user(&mut tx, space_id, actor_id)
            .await?
            .ok_or(ShareError::NotFound)?;
        if role < SpaceRole::Editor {
            return Err(ShareError::Forbidden);
        }
    } else {
        let created_by: Option<Uuid> =
            sqlx::query_scalar("SELECT created_by FROM share_link WHERE id = $1")
                .bind(link_id)
                .fetch_one(&mut *tx)
                .await?;
        if created_by != Some(actor_id) {
            return Err(ShareError::NotFound);
        }
    }
    sqlx::query("UPDATE share_link SET revoked_at = now() WHERE id = $1")
        .bind(link_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM share_access_session WHERE share_link_id = $1")
        .bind(link_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("share_link.revoked")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("share_link", link_id)
            .metadata(json!({ "kind": kind, "nodeId": node_id })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn active_link_by_token(pool: &PgPool, token: &str) -> Result<ShareLink, ShareError> {
    let hash = hash_share_token(token);
    let link = sqlx::query_as::<_, ShareLink>(
        "SELECT sl.id, sl.tenant_id, n.kind, sl.node_id, sl.token_hash, sl.token_prefix, \
                sl.token, sl.permission, sl.expires_at, sl.revoked_at, sl.created_by, \
                sl.created_at, sl.last_accessed_at, sl.password_hash, sl.max_downloads, \
                sl.download_count, sl.max_views, sl.view_count, sl.pinned_version_id \
         FROM share_link sl JOIN node n ON n.id = sl.node_id AND n.tenant_id = sl.tenant_id \
         WHERE sl.token = $1 OR sl.token_hash = $2",
    )
    .bind(token)
    .bind(hash)
    .fetch_optional(pool)
    .await?
    .ok_or(ShareError::NotFound)?;
    if link.revoked_at.is_some() {
        return Err(ShareError::NotFound);
    }
    if let Some(expires_at) = link.expires_at
        && expires_at <= Utc::now()
    {
        return Err(ShareError::NotFound);
    }
    Ok(link)
}

async fn authorize_public_link(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
) -> Result<ShareLink, ShareError> {
    let link = active_link_by_token(pool, token).await?;
    if link.password_hash.is_some() {
        let Some(access_token) = access_token.filter(|value| !value.trim().is_empty()) else {
            return Err(ShareError::PasswordRequired);
        };
        let hash = hash_share_token(access_token.trim());
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM share_access_session \
             WHERE share_link_id = $1 AND token_hash = $2 AND expires_at > now())",
        )
        .bind(link.id)
        .bind(hash)
        .fetch_one(pool)
        .await?;
        if !valid {
            return Err(ShareError::PasswordRequired);
        }
    }
    Ok(link)
}

fn validate_share_password_input(password: Option<&str>) -> Result<&str, ShareError> {
    let Some(password) = password else {
        return Err(ShareError::Validation("password is required".to_owned()));
    };
    if password.chars().count() > 128 {
        return Err(ShareError::Validation(
            "password must be at most 128 characters".to_owned(),
        ));
    }
    Ok(password)
}

/// Verify a share password and create a short-lived access session. The
/// plaintext access token is returned once; only its SHA-256 is stored.
pub async fn unlock_share(
    pool: &PgPool,
    token: &str,
    password: Option<&str>,
    access_ttl_minutes: i64,
) -> Result<ShareUnlock, ShareError> {
    let password = validate_share_password_input(password)?;
    let link = active_link_by_token(pool, token).await?;
    let Some(password_hash) = link.password_hash.as_deref() else {
        return Err(ShareError::Validation(
            "share link is not password protected".to_owned(),
        ));
    };
    if !identity::verify_password_hash(password, password_hash) {
        let mut conn = pool.acquire().await?;
        audit::record(
            &mut conn,
            &AuditEntry::new("share_link.unlock_failed")
                .tenant(link.tenant_id)
                .target("share_link", link.id)
                .metadata(json!({ "reason": "invalid_password" })),
        )
        .await?;
        return Err(ShareError::InvalidPassword);
    }
    let access_token = generate_access_token()?;
    let token_hash = hash_share_token(&access_token);
    let expires_at = Utc::now() + chrono::Duration::minutes(access_ttl_minutes);
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM share_access_session WHERE expires_at <= now()")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO share_access_session (id, share_link_id, token_hash, expires_at) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(link.id)
    .bind(token_hash)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("share_link.unlocked")
            .tenant(link.tenant_id)
            .target("share_link", link.id)
            .metadata(json!({ "expiresAt": expires_at })),
    )
    .await?;
    tx.commit().await?;
    Ok(ShareUnlock {
        access_token,
        expires_at,
    })
}

async fn consume_view(pool: &PgPool, link: &ShareLink) -> Result<(), ShareError> {
    let updated: Option<i64> = sqlx::query_scalar(
        "UPDATE share_link SET view_count = view_count + 1, last_accessed_at = now() \
         WHERE id = $1 AND revoked_at IS NULL \
           AND (max_views IS NULL OR view_count < max_views) \
         RETURNING view_count",
    )
    .bind(link.id)
    .fetch_optional(pool)
    .await?;
    if updated.is_none() {
        return Err(ShareError::NotFound);
    }
    Ok(())
}

async fn consume_download(pool: &PgPool, link: &ShareLink) -> Result<(), ShareError> {
    let updated: Option<i64> = sqlx::query_scalar(
        "UPDATE share_link SET download_count = download_count + 1, last_accessed_at = now() \
         WHERE id = $1 AND revoked_at IS NULL \
           AND (max_downloads IS NULL OR download_count < max_downloads) \
         RETURNING download_count",
    )
    .bind(link.id)
    .fetch_optional(pool)
    .await?;
    if updated.is_none() {
        return Err(ShareError::NotFound);
    }
    Ok(())
}

async fn record_public_audit(
    pool: &PgPool,
    link: &ShareLink,
    action: &str,
    metadata: serde_json::Value,
) -> Result<(), ShareError> {
    let mut conn = pool.acquire().await?;
    audit::record(
        &mut conn,
        &AuditEntry::new(action)
            .tenant(link.tenant_id)
            .target("share_link", link.id)
            .metadata(metadata),
    )
    .await?;
    Ok(())
}

/// Resolve a public share link to active file/folder metadata. Consumes one
/// view against `maxViews`; requires a valid access session when locked.
pub async fn resolve_public_share(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
) -> Result<PublicShare, ShareError> {
    let link = authorize_public_link(pool, token, access_token).await?;
    let result: Option<PublicShareRow> = sqlx::query_as(
            "SELECT n.id, n.kind, n.name, \
                    CASE WHEN n.kind = 'file' THEN COALESCE(v.size_bytes, n.size_bytes) ELSE NULL END, \
                    CASE WHEN n.kind = 'file' THEN COALESCE(v.content_type, n.content_type) ELSE NULL END, \
                    n.updated_at \
             FROM node n \
             LEFT JOIN file_version v ON n.kind = 'file' AND v.id = $3 \
                                      AND v.tenant_id = n.tenant_id AND v.node_id = n.id \
             WHERE n.id = $1 AND n.tenant_id = $2 AND n.deleted_at IS NULL \
               AND (n.kind = 'file' OR n.staging_job_id IS NULL) \
               AND (n.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM node p WHERE p.tenant_id = n.tenant_id \
                     AND p.id = n.parent_id AND p.kind = 'folder' AND p.deleted_at IS NULL))",
        )
        .bind(link.node_id)
        .bind(link.tenant_id)
        .bind(link.pinned_version_id)
        .fetch_optional(pool)
        .await?;
    let Some((id, node_kind, name, size_bytes, content_type, updated_at)) = result else {
        return Err(ShareError::NotFound);
    };
    consume_view(pool, &link).await?;
    Ok(PublicShare {
        link_id: link.id,
        tenant_id: link.tenant_id,
        kind: node_kind,
        node_id: id,
        name,
        size_bytes,
        content_type,
        updated_at,
        password_protected: link.password_hash.is_some(),
    })
}

async fn folder_within_share(
    pool: &PgPool,
    tenant_id: Uuid,
    root_folder_id: Uuid,
    candidate_folder_id: Uuid,
) -> Result<bool, ShareError> {
    let contained: bool = sqlx::query_scalar(
        "WITH RECURSIVE ancestors AS ( \
             SELECT id, parent_id FROM node \
             WHERE id = $1 AND tenant_id = $3 AND kind = 'folder' AND deleted_at IS NULL \
             UNION ALL \
             SELECT p.id, p.parent_id FROM node p \
             JOIN ancestors a ON p.id = a.parent_id \
             WHERE p.tenant_id = $3 AND p.kind = 'folder' AND p.deleted_at IS NULL \
         ) SELECT EXISTS(SELECT 1 FROM ancestors WHERE id = $2)",
    )
    .bind(candidate_folder_id)
    .bind(root_folder_id)
    .bind(tenant_id)
    .fetch_one(pool)
    .await?;
    Ok(contained)
}

/// List one folder level inside a shared folder. `parent_id` defaults to the
/// shared root folder and must be the root or a descendant of it.
pub async fn list_public_folder_entries(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
    parent_id: Option<Uuid>,
) -> Result<Vec<PublicShareEntry>, ShareError> {
    let link = authorize_public_link(pool, token, access_token).await?;
    if link.kind != "folder" {
        return Err(ShareError::Validation(
            "share link does not point to a folder".to_owned(),
        ));
    }
    let root_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL \
           AND staging_job_id IS NULL)",
    )
    .bind(link.node_id)
    .bind(link.tenant_id)
    .fetch_one(pool)
    .await?;
    if !root_exists {
        return Err(ShareError::NotFound);
    }
    let parent = parent_id.unwrap_or(link.node_id);
    if parent != link.node_id
        && !folder_within_share(pool, link.tenant_id, link.node_id, parent).await?
    {
        return Err(ShareError::NotFound);
    }
    let rows: Vec<PublicEntryRow> = sqlx::query_as(
        "SELECT id, kind, name, size_bytes, content_type, updated_at \
         FROM node \
         WHERE tenant_id = $1 AND parent_id = $2 AND deleted_at IS NULL \
           AND (kind = 'file' OR staging_job_id IS NULL) \
         ORDER BY lower(name), id",
    )
    .bind(link.tenant_id)
    .bind(parent)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, kind, name, size_bytes, content_type, updated_at)| PublicShareEntry {
                id,
                kind,
                name,
                size_bytes,
                content_type,
                updated_at,
            },
        )
        .collect())
}

async fn load_public_file(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
    file_id: Option<Uuid>,
    range_header: Option<&str>,
) -> Result<(PublicShareFile, Option<ResolvedRange>), ShareError> {
    let link = authorize_public_link(pool, token, access_token).await?;
    let resolved_file_id = match (link.kind.as_str(), file_id) {
        ("file", None) => link.node_id,
        ("file", Some(_)) => {
            return Err(ShareError::Validation(
                "use the share link content endpoint for a file share".to_owned(),
            ));
        }
        ("folder", Some(file_id)) => {
            let parent_id: Option<Uuid> = sqlx::query_scalar(
                "SELECT parent_id FROM node \
                 WHERE id = $1 AND tenant_id = $2 AND kind = 'file' AND deleted_at IS NULL",
            )
            .bind(file_id)
            .bind(link.tenant_id)
            .fetch_optional(pool)
            .await?
            .flatten();
            let Some(parent_id) = parent_id else {
                return Err(ShareError::NotFound);
            };
            if !folder_within_share(pool, link.tenant_id, link.node_id, parent_id).await? {
                return Err(ShareError::NotFound);
            }
            file_id
        }
        ("folder", None) => {
            return Err(ShareError::Validation(
                "folder shares require an entry file id".to_owned(),
            ));
        }
        _ => return Err(ShareError::NotFound),
    };
    let row: Option<PublicFileRow> = if let Some(version_id) = link.pinned_version_id {
        sqlx::query_as(
            "SELECT f.name, v.size_bytes, COALESCE(v.content_type, f.content_type), \
                    b.bucket, b.object_key \
             FROM file_version v \
             JOIN node f ON f.id = v.node_id AND f.tenant_id = v.tenant_id AND f.kind = 'file' \
             LEFT JOIN blob b ON b.id = v.blob_id AND b.tenant_id = f.tenant_id \
             WHERE v.id = $3 AND f.id = $1 AND f.tenant_id = $2 \
               AND f.deleted_at IS NULL AND v.version_no IS NOT NULL \
               AND (f.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM node p WHERE p.tenant_id = f.tenant_id \
                     AND p.id = f.parent_id AND p.kind = 'folder' AND p.deleted_at IS NULL)) \
               AND (b.id IS NULL OR b.status = 'committed')",
        )
        .bind(resolved_file_id)
        .bind(link.tenant_id)
        .bind(version_id)
        .fetch_optional(pool)
        .await?
    } else {
        sqlx::query_as(
            "SELECT f.name, COALESCE(f.size_bytes, 0), f.content_type, b.bucket, b.object_key \
             FROM node f LEFT JOIN blob b ON b.id = f.blob_id AND b.tenant_id = f.tenant_id \
             WHERE f.id = $1 AND f.tenant_id = $2 AND f.kind = 'file' AND f.deleted_at IS NULL \
               AND (f.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM node p WHERE p.tenant_id = f.tenant_id \
                     AND p.id = f.parent_id AND p.kind = 'folder' AND p.deleted_at IS NULL)) \
               AND (b.id IS NULL OR b.status = 'committed')",
        )
        .bind(resolved_file_id)
        .bind(link.tenant_id)
        .fetch_optional(pool)
        .await?
    };
    let Some((name, size_bytes, content_type, bucket, object_key)) = row else {
        return Err(ShareError::NotFound);
    };
    let size_u64 = u64::try_from(size_bytes)
        .map_err(|_| ShareError::Validation("stored object size is invalid".to_owned()))?;
    let range = match parse_range_header(range_header, size_u64) {
        Ok(range) => range,
        Err(DownloadError::RangeNotSatisfiable(size)) => {
            return Err(ShareError::RangeNotSatisfiable(size));
        }
        Err(DownloadError::Validation(message)) => {
            return Err(ShareError::Validation(message));
        }
        Err(other) => return Err(ShareError::Validation(other.to_string())),
    };
    let should_count = range.is_none_or(|r| r.start == 0)
        || (link.max_downloads.is_some() && link.download_count == 0);
    if should_count {
        consume_download(pool, &link).await?;
        let audit_meta = match range {
            Some(r) => json!({
                "kind": link.kind,
                "nodeId": resolved_file_id,
                "pinnedVersionId": link.pinned_version_id,
                "range": { "start": r.start, "end": r.end },
            }),
            None => json!({
                "kind": link.kind,
                "nodeId": resolved_file_id,
                "pinnedVersionId": link.pinned_version_id,
            }),
        };
        record_public_audit(pool, &link, "share_link.downloaded", audit_meta).await?;
    } else if link
        .max_downloads
        .is_some_and(|max| link.download_count > max)
    {
        return Err(ShareError::NotFound);
    }
    Ok((
        PublicShareFile {
            file_id: resolved_file_id,
            name,
            size_bytes,
            content_type,
            bucket,
            object_key,
        },
        range,
    ))
}

pub async fn public_file_share(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
) -> Result<PublicShareFile, ShareError> {
    load_public_file(pool, token, access_token, None, None)
        .await
        .map(|(file, _)| file)
}

pub async fn public_file_share_with_range(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
    range_header: Option<&str>,
) -> Result<(PublicShareFile, Option<ResolvedRange>), ShareError> {
    load_public_file(pool, token, access_token, None, range_header).await
}

pub async fn public_folder_file_share(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
    file_id: Uuid,
) -> Result<PublicShareFile, ShareError> {
    load_public_file(pool, token, access_token, Some(file_id), None)
        .await
        .map(|(file, _)| file)
}

pub async fn public_folder_file_share_with_range(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
    file_id: Uuid,
    range_header: Option<&str>,
) -> Result<(PublicShareFile, Option<ResolvedRange>), ShareError> {
    load_public_file(pool, token, access_token, Some(file_id), range_header).await
}

fn validate_relative_path(path: &str) -> Result<Vec<String>, ShareError> {
    if path.len() > 4096 {
        return Err(ShareError::Validation(
            "path is too long (max 4096 bytes)".to_owned(),
        ));
    }
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut segments = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.contains('\\')
            || segment.contains('\0')
            || segment.chars().count() > 255
        {
            return Err(ShareError::Validation("invalid relative path".to_owned()));
        }
        segments.push(segment.to_owned());
    }
    Ok(segments)
}

async fn resolve_entry_in_share(
    pool: &PgPool,
    link: &ShareLink,
    entry_id: Uuid,
) -> Result<(bool, Uuid, String), ShareError> {
    let row: Option<(String, Option<Uuid>, String)> = sqlx::query_as(
        "SELECT kind, parent_id, name FROM node \
         WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL \
           AND (kind = 'file' OR staging_job_id IS NULL)",
    )
    .bind(entry_id)
    .bind(link.tenant_id)
    .fetch_optional(pool)
    .await?;
    let Some((kind, parent_id, name)) = row else {
        return Err(ShareError::NotFound);
    };
    if kind == "folder" {
        if entry_id == link.node_id
            || folder_within_share(pool, link.tenant_id, link.node_id, entry_id).await?
        {
            return Ok((true, entry_id, name));
        }
        return Err(ShareError::NotFound);
    }
    let Some(parent_id) = parent_id else {
        return Err(ShareError::NotFound);
    };
    if !folder_within_share(pool, link.tenant_id, link.node_id, parent_id).await? {
        return Err(ShareError::NotFound);
    }
    Ok((false, entry_id, name))
}

async fn resolve_path_in_share(
    pool: &PgPool,
    link: &ShareLink,
    path: &str,
) -> Result<(bool, Uuid, String), ShareError> {
    let segments = validate_relative_path(path)?;
    if segments.is_empty() {
        let root_name: String = sqlx::query_scalar(
            "SELECT name FROM node \
             WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL \
               AND staging_job_id IS NULL",
        )
        .bind(link.node_id)
        .bind(link.tenant_id)
        .fetch_optional(pool)
        .await?
        .ok_or(ShareError::NotFound)?;
        return Ok((true, link.node_id, root_name));
    }
    let mut parent_id = link.node_id;
    let last_index = segments.len() - 1;
    for (index, segment) in segments.iter().enumerate() {
        let row: Option<(Uuid, String, String)> = sqlx::query_as(
            "SELECT id, kind, name FROM node \
             WHERE tenant_id = $1 AND parent_id = $2 \
               AND lower(name) = lower($3) AND deleted_at IS NULL \
               AND (kind = 'file' OR staging_job_id IS NULL)",
        )
        .bind(link.tenant_id)
        .bind(parent_id)
        .bind(segment)
        .fetch_optional(pool)
        .await?;
        if index != last_index {
            let Some((id, kind, _)) = row else {
                return Err(ShareError::NotFound);
            };
            if kind != "folder" {
                return Err(ShareError::NotFound);
            }
            parent_id = id;
            continue;
        }
        let Some((id, kind, name)) = row else {
            return Err(ShareError::NotFound);
        };
        return Ok((kind == "folder", id, name));
    }
    Err(ShareError::NotFound)
}

async fn collect_archive_entries(
    pool: &PgPool,
    tenant_id: Uuid,
    folder_id: Uuid,
) -> Result<Vec<PublicArchiveEntry>, ShareError> {
    let rows: Vec<ArchiveEntryRow> = sqlx::query_as(
        "WITH RECURSIVE sub AS ( \
             SELECT id, name, name::text AS rel_path FROM node \
             WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL \
             UNION ALL \
             SELECT f.id, f.name, sub.rel_path || '/' || f.name FROM node f \
             JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 AND f.kind = 'folder' AND f.deleted_at IS NULL \
         ) \
         SELECT sub.rel_path || '/' || file.name AS path, COALESCE(file.size_bytes, 0), \
                file.content_type, blob.bucket, blob.object_key \
         FROM sub \
         JOIN node file ON file.parent_id = sub.id AND file.tenant_id = $2 \
                       AND file.kind = 'file' AND file.deleted_at IS NULL \
         LEFT JOIN blob ON blob.id = file.blob_id AND blob.tenant_id = file.tenant_id \
                       AND blob.status = 'committed' \
         ORDER BY path ASC",
    )
    .bind(folder_id)
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;
    if rows.len() > PUBLIC_ARCHIVE_MAX_ENTRIES {
        return Err(ShareError::TooLarge(format!(
            "shared folder contains more than {PUBLIC_ARCHIVE_MAX_ENTRIES} files"
        )));
    }
    let mut total_bytes = 0u64;
    let mut entries = Vec::with_capacity(rows.len());
    for (path, size_bytes, content_type, bucket, object_key) in rows {
        let size = size_bytes.max(0) as u64;
        total_bytes = total_bytes.saturating_add(size);
        if total_bytes > PUBLIC_ARCHIVE_MAX_BYTES {
            return Err(ShareError::TooLarge(
                "shared folder archive exceeds the maximum archive size".to_owned(),
            ));
        }
        entries.push(PublicArchiveEntry {
            path,
            size_bytes,
            content_type,
            bucket,
            object_key: match object_key {
                Some(key) => Some(key),
                None => {
                    if size_bytes > 0 {
                        return Err(ShareError::NotFound);
                    }
                    None
                }
            },
        });
    }
    Ok(entries)
}

/// Resolve a public download request into either a single file or a folder
/// archive listing. `entry` and `path` select an item inside a folder share.
pub async fn resolve_public_download(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
    entry_id: Option<Uuid>,
    path: Option<&str>,
    format: Option<&str>,
) -> Result<PublicDownload, ShareError> {
    if entry_id.is_some() && path.is_some() {
        return Err(ShareError::Validation(
            "entry and path are mutually exclusive".to_owned(),
        ));
    }
    let archive_format = ArchiveFormat::parse(format)?;
    let link = authorize_public_link(pool, token, access_token).await?;
    if link.kind == "file" {
        if entry_id.is_some() || path.is_some() {
            return Err(ShareError::Validation(
                "entry/path selection is only supported for folder shares".to_owned(),
            ));
        }
        let (file, _) = load_public_file(pool, token, access_token, None, None).await?;
        return Ok(PublicDownload::File(file));
    }
    if link.kind != "folder" {
        return Err(ShareError::NotFound);
    }
    let root_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL \
           AND staging_job_id IS NULL)",
    )
    .bind(link.node_id)
    .bind(link.tenant_id)
    .fetch_one(pool)
    .await?;
    if !root_exists {
        return Err(ShareError::NotFound);
    }
    let target = if let Some(entry_id) = entry_id {
        resolve_entry_in_share(pool, &link, entry_id).await?
    } else if let Some(path) = path {
        resolve_path_in_share(pool, &link, path).await?
    } else {
        let name: String = sqlx::query_scalar(
            "SELECT name FROM node \
             WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL \
               AND staging_job_id IS NULL",
        )
        .bind(link.node_id)
        .bind(link.tenant_id)
        .fetch_one(pool)
        .await?;
        (true, link.node_id, name)
    };
    if !target.0 {
        let (file, _) = load_public_file(pool, token, access_token, Some(target.1), None).await?;
        return Ok(PublicDownload::File(file));
    }
    let entries = collect_archive_entries(pool, link.tenant_id, target.1).await?;
    consume_download(pool, &link).await?;
    record_public_audit(
        pool,
        &link,
        "share_link.downloaded",
        json!({
            "kind": "folder",
            "nodeId": target.1,
            "entryId": target.1,
            "format": archive_format.extension(),
            "files": entries.len(),
        }),
    )
    .await?;
    Ok(PublicDownload::Folder {
        name: target.2,
        format: archive_format,
        entries,
    })
}

/// Recursive file listing for a shared folder. Does not read object bytes and
/// enforces the same entry/size caps as archive generation.
pub async fn public_manifest(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
) -> Result<PublicManifest, ShareError> {
    let link = authorize_public_link(pool, token, access_token).await?;
    if link.kind != "folder" {
        return Err(ShareError::Validation(
            "manifest is only available for folder shares".to_owned(),
        ));
    }
    let name: Option<String> = sqlx::query_scalar(
        "SELECT name FROM node \
         WHERE id = $1 AND tenant_id = $2 AND kind = 'folder' AND deleted_at IS NULL \
           AND staging_job_id IS NULL",
    )
    .bind(link.node_id)
    .bind(link.tenant_id)
    .fetch_optional(pool)
    .await?;
    let Some(name) = name else {
        return Err(ShareError::NotFound);
    };
    let entries = collect_archive_entries(pool, link.tenant_id, link.node_id)
        .await?
        .into_iter()
        .map(|entry| PublicManifestEntry {
            path: entry.path,
            size_bytes: entry.size_bytes,
            content_type: entry.content_type,
        })
        .collect();
    Ok(PublicManifest { name, entries })
}

#[derive(Debug, Clone, FromRow)]
pub struct ReceivedShareItem {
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
    pub grantor_user_id: Option<Uuid>,
    pub grantor_display_name: Option<String>,
    pub grantor_avatar_object_key: Option<String>,
    pub grantor_avatar_updated_at: Option<DateTime<Utc>>,
    pub grantor_status_emoji: Option<String>,
    pub grantor_status_text: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct OutgoingShareItem {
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

#[derive(Debug, Clone, FromRow)]
pub struct PublicLinkItem {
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

#[derive(Debug, Clone, FromRow)]
pub struct NodeGrantItem {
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

/// Direct node grants received by the actor (user or team grants, active nodes
/// only, excluding nodes whose parent folder is deleted).
pub async fn list_received_shares(
    pool: &PgPool,
    actor_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<Vec<ReceivedShareItem>, ShareError> {
    let rows = sqlx::query_as::<_, ReceivedShareItem>(
        "SELECT g.id AS grant_id, n.kind, n.id AS node_id, n.name, n.space_id, \
                s.name AS space_name, s.kind AS space_kind, n.parent_id, src.path AS source_path, \
                CASE WHEN n.kind = 'file' THEN n.size_bytes ELSE NULL::bigint END AS size_bytes, \
                CASE WHEN n.kind = 'file' THEN n.content_type ELSE NULL::text END AS content_type, \
                g.permission, g.effect, g.expires_at, g.grantee_type, g.grantee_id, \
                (SELECT t.name FROM team t \
                 WHERE g.grantee_type = 'team' AND t.id = g.grantee_id \
                   AND t.tenant_id = g.tenant_id) AS team_name, \
                gu.id AS grantor_user_id, gu.display_name AS grantor_display_name, \
                gu.avatar_object_key AS grantor_avatar_object_key, \
                gu.avatar_updated_at AS grantor_avatar_updated_at, \
                gu.status_emoji AS grantor_status_emoji, gu.status_text AS grantor_status_text, \
                n.updated_at \
         FROM node_grant g \
         JOIN node n ON n.id = g.node_id AND n.tenant_id = g.tenant_id AND n.deleted_at IS NULL \
         JOIN space s ON s.id = n.space_id AND s.tenant_id = n.tenant_id \
         JOIN app_user u ON u.id = $1 AND u.tenant_id = g.tenant_id AND u.status = 'active' \
         LEFT JOIN app_user gu ON gu.tenant_id = g.tenant_id \
             AND gu.id = COALESCE(g.created_by, s.owner_user_id) \
         LEFT JOIN LATERAL ( \
             WITH RECURSIVE chain(id, parent_id, name, depth) AS ( \
                 SELECT n2.id, n2.parent_id, n2.name, 0 \
                 FROM node n2 \
                 WHERE n2.id = n.id AND n2.tenant_id = n.tenant_id \
                 UNION ALL \
                 SELECT p.id, p.parent_id, p.name, chain.depth + 1 \
                 FROM node p \
                 JOIN chain ON p.id = chain.parent_id \
                 WHERE p.tenant_id = n.tenant_id \
             ) \
             SELECT '/' || string_agg(chain.name, '/' ORDER BY chain.depth DESC) AS path \
             FROM chain \
         ) src ON true \
         WHERE ((g.grantee_type = 'user' AND g.grantee_id = $1) \
             OR (g.grantee_type = 'team' AND EXISTS ( \
                 SELECT 1 FROM team_member tm \
                 WHERE tm.team_id = g.grantee_id AND tm.user_id = $1 \
                   AND tm.tenant_id = g.tenant_id))) \
           AND g.effect = 'allow' \
           AND (g.expires_at IS NULL OR g.expires_at > now()) \
           AND (n.parent_id IS NULL OR EXISTS ( \
               SELECT 1 FROM node pf \
               WHERE pf.id = n.parent_id AND pf.tenant_id = n.tenant_id \
                 AND pf.kind = 'folder' AND pf.deleted_at IS NULL)) \
           AND (n.kind = 'file' OR n.staging_job_id IS NULL) \
         ORDER BY updated_at DESC, name ASC \
         LIMIT $2 OFFSET $3",
    )
    .bind(actor_id)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Node grants that the actor can manage (space owner/admin or grant creator).
pub async fn list_outgoing_shares(
    pool: &PgPool,
    actor_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<Vec<OutgoingShareItem>, ShareError> {
    let rows = sqlx::query_as::<_, OutgoingShareItem>(
        "SELECT g.id AS grant_id, n.kind, n.id AS node_id, n.name, n.space_id, \
                s.name AS space_name, n.parent_id, g.grantee_type, g.grantee_id, \
                CASE WHEN g.grantee_type = 'user' \
                     THEN (SELECT display_name FROM app_user WHERE id = g.grantee_id) \
                     ELSE (SELECT name FROM team WHERE id = g.grantee_id) END AS grantee_name, \
                g.permission, g.effect, g.expires_at, g.created_at, g.updated_at \
         FROM node_grant g \
         JOIN node n ON n.id = g.node_id AND n.tenant_id = g.tenant_id AND n.deleted_at IS NULL \
         JOIN space s ON s.id = n.space_id AND s.tenant_id = n.tenant_id \
         WHERE g.tenant_id = (SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active') \
           AND (n.kind = 'file' OR n.staging_job_id IS NULL) \
           AND (g.created_by = $1 OR EXISTS ( \
               SELECT 1 FROM space_member sm \
               WHERE sm.space_id = n.space_id AND sm.tenant_id = g.tenant_id \
                 AND sm.user_id = $1 AND sm.role IN ('owner', 'admin'))) \
         ORDER BY g.created_at DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(actor_id)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Public link metadata created by the actor. `include_revoked` also returns
/// revoked links so the owner can manage or re-enable them.
pub async fn list_my_public_links(
    pool: &PgPool,
    actor_id: Uuid,
    limit: i64,
    offset: i64,
    include_revoked: bool,
) -> Result<Vec<PublicLinkItem>, ShareError> {
    let rows = sqlx::query_as::<_, PublicLinkItem>(
        "SELECT sl.id, n.kind, sl.node_id, n.name, n.space_id, s.name AS space_name, \
                sl.token_prefix, sl.token, sl.permission, sl.expires_at, sl.revoked_at, \
                sl.created_at, sl.last_accessed_at, \
                (sl.password_hash IS NOT NULL) AS password_protected, \
                sl.max_downloads, sl.download_count, sl.max_views, sl.view_count, \
                sl.pinned_version_id, pv.version_no AS pinned_version_no \
         FROM share_link sl \
         JOIN node n ON n.id = sl.node_id AND n.tenant_id = sl.tenant_id \
         LEFT JOIN file_version pv ON pv.id = sl.pinned_version_id \
                                  AND pv.tenant_id = sl.tenant_id \
         LEFT JOIN space s ON s.id = n.space_id AND s.tenant_id = sl.tenant_id \
         WHERE sl.created_by = $1 \
           AND ($2::boolean OR sl.revoked_at IS NULL) \
           AND sl.tenant_id = (SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active') \
         ORDER BY sl.created_at DESC \
         LIMIT $3 OFFSET $4",
    )
    .bind(actor_id)
    .bind(include_revoked)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

async fn fetch_public_link_item(
    conn: &mut PgConnection,
    link_id: Uuid,
) -> Result<PublicLinkItem, ShareError> {
    sqlx::query_as::<_, PublicLinkItem>(
        "SELECT sl.id, n.kind, sl.node_id, n.name, n.space_id, s.name AS space_name, \
                sl.token_prefix, sl.token, sl.permission, sl.expires_at, sl.revoked_at, \
                sl.created_at, sl.last_accessed_at, \
                (sl.password_hash IS NOT NULL) AS password_protected, \
                sl.max_downloads, sl.download_count, sl.max_views, sl.view_count, \
                sl.pinned_version_id, pv.version_no AS pinned_version_no \
         FROM share_link sl \
         JOIN node n ON n.id = sl.node_id AND n.tenant_id = sl.tenant_id \
         LEFT JOIN file_version pv ON pv.id = sl.pinned_version_id \
                                  AND pv.tenant_id = sl.tenant_id \
         LEFT JOIN space s ON s.id = n.space_id AND s.tenant_id = sl.tenant_id \
         WHERE sl.id = $1",
    )
    .bind(link_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ShareError::NotFound)
}

#[derive(Debug, FromRow)]
struct ShareLinkUpdateRow {
    tenant_id: Uuid,
    node_id: Uuid,
    created_by: Option<Uuid>,
    revoked_at: Option<DateTime<Utc>>,
    download_count: i64,
    view_count: i64,
    password_hash: Option<String>,
    node_kind: Option<String>,
}

/// Update a share link owned by the actor. The payload is a full replacement
/// for editable fields; count observations and timestamps are read-only.
pub async fn update_share_link(
    pool: &PgPool,
    actor_id: Uuid,
    link_id: Uuid,
    options: UpdateShareLinkOptions,
) -> Result<PublicLinkItem, ShareError> {
    if options.clear_password && options.password.is_some() {
        return Err(ShareError::Validation(
            "password and clearPassword cannot be used together".to_owned(),
        ));
    }
    let password = validate_share_password(options.password.as_deref())?;
    let max_downloads = validate_limit("maxDownloads", options.max_downloads)?;
    let max_views = validate_limit("maxViews", options.max_views)?;

    let mut tx = pool.begin().await?;
    let existing = sqlx::query_as::<_, ShareLinkUpdateRow>(
        "SELECT sl.tenant_id, sl.node_id, sl.created_by, sl.revoked_at, \
                sl.download_count, sl.view_count, sl.password_hash, n.kind AS node_kind \
         FROM share_link sl LEFT JOIN node n ON n.id = sl.node_id AND n.tenant_id = sl.tenant_id \
         WHERE sl.id = $1 FOR UPDATE OF sl",
    )
    .bind(link_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ShareError::NotFound)?;
    let tenant_id = existing.tenant_id;
    let node_id = existing.node_id;
    let created_by = existing.created_by;
    let old_revoked_at = existing.revoked_at;
    let download_count = existing.download_count;
    let view_count = existing.view_count;
    let old_password_hash = existing.password_hash;
    let node_kind = existing.node_kind;
    if created_by != Some(actor_id) {
        return Err(ShareError::NotFound);
    }
    if let Some(limit) = max_downloads
        && limit < download_count
    {
        return Err(ShareError::Validation(
            "maxDownloads cannot be lower than the current download count".to_owned(),
        ));
    }
    if let Some(limit) = max_views
        && limit < view_count
    {
        return Err(ShareError::Validation(
            "maxViews cannot be lower than the current view count".to_owned(),
        ));
    }
    if !options.revoked
        && let Some(expires_at) = options.expires_at
        && expires_at <= Utc::now()
    {
        return Err(ShareError::Validation(
            "expiresAt must be in the future".to_owned(),
        ));
    }
    if let Some(version_id) = options.pinned_version_id {
        if node_kind.as_deref() != Some("file") {
            return Err(ShareError::Validation(
                "pinnedVersionId is only supported for file shares".to_owned(),
            ));
        }
        let belongs: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM file_version \
             WHERE id = $1 AND tenant_id = $2 AND node_id = $3)",
        )
        .bind(version_id)
        .bind(tenant_id)
        .bind(node_id)
        .fetch_one(&mut *tx)
        .await?;
        if !belongs {
            return Err(ShareError::Validation(
                "pinnedVersionId does not belong to this file".to_owned(),
            ));
        }
    }
    let password_hash = if options.clear_password {
        None
    } else if let Some(password) = password {
        Some(
            identity::hash_password(password)
                .map_err(|error| ShareError::Random(format!("password hash failed: {error}")))?,
        )
    } else {
        old_password_hash
    };
    let password_changed = options.clear_password || options.password.is_some();
    let revoked_at = if options.revoked {
        old_revoked_at.or(Some(Utc::now()))
    } else {
        None
    };
    sqlx::query(
        "UPDATE share_link SET expires_at = $2, password_hash = $3, \
                max_downloads = $4, max_views = $5, pinned_version_id = $6, revoked_at = $7 \
         WHERE id = $1",
    )
    .bind(link_id)
    .bind(options.expires_at)
    .bind(&password_hash)
    .bind(max_downloads)
    .bind(max_views)
    .bind(options.pinned_version_id)
    .bind(revoked_at)
    .execute(&mut *tx)
    .await?;
    if password_changed || options.revoked {
        sqlx::query("DELETE FROM share_access_session WHERE share_link_id = $1")
            .bind(link_id)
            .execute(&mut *tx)
            .await?;
    }
    audit::record(
        &mut tx,
        &AuditEntry::new("share_link.updated")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("share_link", link_id)
            .metadata(json!({
                "kind": node_kind,
                "nodeId": node_id,
                "revoked": options.revoked,
                "passwordChanged": password_changed,
                "expiresAt": options.expires_at,
                "maxDownloads": max_downloads,
                "maxViews": max_views,
                "pinnedVersionId": options.pinned_version_id,
            })),
    )
    .await?;
    let item = fetch_public_link_item(&mut tx, link_id).await?;
    tx.commit().await?;
    Ok(item)
}

/// Rotate the token of a link owned by the actor. Invalidates all active
/// password-unlock sessions and returns the updated link with its new token.
pub async fn rotate_share_link_token(
    pool: &PgPool,
    actor_id: Uuid,
    link_id: Uuid,
) -> Result<PublicLinkItem, ShareError> {
    let mut tx = pool.begin().await?;
    let existing: Option<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT tenant_id, node_id, created_by FROM share_link WHERE id = $1 FOR UPDATE",
    )
    .bind(link_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((tenant_id, node_id, created_by)) = existing else {
        return Err(ShareError::NotFound);
    };
    if created_by != Some(actor_id) {
        return Err(ShareError::NotFound);
    }
    let token = generate_token()?;
    let token_hash = hash_share_token(&token);
    let prefix = token_prefix(&token);
    sqlx::query(
        "UPDATE share_link SET token = $2, token_hash = $3, token_prefix = $4 WHERE id = $1",
    )
    .bind(link_id)
    .bind(&token)
    .bind(&token_hash)
    .bind(&prefix)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM share_access_session WHERE share_link_id = $1")
        .bind(link_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("share_link.token_rotated")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("share_link", link_id)
            .metadata(json!({
                "nodeId": node_id,
                "tokenPrefix": prefix,
            })),
    )
    .await?;
    let item = fetch_public_link_item(&mut tx, link_id).await?;
    tx.commit().await?;
    Ok(item)
}

/// List grants on a node. Requires space admin/owner role on the node's space.
pub async fn list_node_grants(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<Vec<NodeGrantItem>, ShareError> {
    let mut tx = pool.begin().await?;
    let Some((tenant_id, space_id, _)) = node_space_active(&mut tx, None, node_id).await? else {
        return Err(ShareError::NotFound);
    };
    let role = spaces::space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(ShareError::NotFound)?;
    if role < SpaceRole::Admin {
        return Err(ShareError::Forbidden);
    }
    let rows = sqlx::query_as::<_, NodeGrantItem>(
        "SELECT g.id, n.kind, g.node_id, g.grantee_type, g.grantee_id, \
                CASE WHEN g.grantee_type = 'user' \
                     THEN (SELECT display_name FROM app_user WHERE id = g.grantee_id) \
                     ELSE (SELECT name FROM team WHERE id = g.grantee_id) END AS grantee_name, \
                g.permission, g.effect, g.expires_at, g.created_at, g.updated_at \
         FROM node_grant g \
         JOIN node n ON n.id = g.node_id AND n.tenant_id = g.tenant_id \
         WHERE g.tenant_id = $1 AND g.node_id = $2 \
         ORDER BY g.created_at DESC",
    )
    .bind(tenant_id)
    .bind(node_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_token_hashing_is_stable_and_sha256_hex() {
        let hash = hash_share_token("cfsh_example");
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, hash_share_token("cfsh_example"));
        assert_ne!(hash, hash_share_token("cfsh_other"));
        assert_eq!(token_prefix("cfsh_1234567890abcdef"), "cfsh_1234567");
    }
}
