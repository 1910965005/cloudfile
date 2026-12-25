//! Public read-only share links (stage 11). Tokens are high-entropy random
//! values stored only as SHA-256 hashes; public endpoints validate expiry,
//! revocation and active node state before exposing metadata or content.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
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
        }
    }
}

impl std::error::Error for ShareError {}

#[derive(Debug, Clone, FromRow)]
pub struct ShareLink {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub node_type: String,
    pub node_id: Uuid,
    pub token_hash: String,
    pub token_prefix: String,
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

pub const SHARE_LINK_COLUMNS: &str = "id, tenant_id, node_type, node_id, token_hash, token_prefix, \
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
    pub node_type: String,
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
    pub node_type: String,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub updated_at: DateTime<Utc>,
}

const PUBLIC_ARCHIVE_MAX_ENTRIES: usize = 10_000;
const PUBLIC_ARCHIVE_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024 - 1;

fn share_access_ttl_minutes() -> i64 {
    std::env::var("CLOUDFILE_SHARE_ACCESS_MINUTES")
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(30)
        .clamp(5, 1440)
}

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
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| ShareError::Random(format!("failed to generate share token: {error}")))?;
    Ok(format!("cfsh_{}", URL_SAFE_NO_PAD.encode(bytes)))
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
    node_type: &str,
    node_id: Uuid,
) -> Result<Option<(Uuid, Uuid)>, ShareError> {
    let row: Option<(Uuid, Uuid)> = match node_type {
        "file" => {
            sqlx::query_as(
                "SELECT tenant_id, space_id FROM file WHERE id = $1 AND deleted_at IS NULL",
            )
            .bind(node_id)
            .fetch_optional(&mut *conn)
            .await?
        }
        "folder" => {
            sqlx::query_as(
                "SELECT tenant_id, space_id FROM folder WHERE id = $1 AND deleted_at IS NULL",
            )
            .bind(node_id)
            .fetch_optional(&mut *conn)
            .await?
        }
        other => {
            return Err(ShareError::Validation(format!(
                "node type must be file or folder, got {other}"
            )));
        }
    };
    Ok(row.filter(|(tenant, _)| tenant_id.is_none_or(|expected| expected == *tenant)))
}

/// Create a read-only share link for an active file/folder. Returns the record
/// and the plaintext token (the only time the plaintext is available).
pub async fn create_share_link(
    pool: &PgPool,
    actor_id: Uuid,
    node_type: &str,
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
    let Some((tenant_id, space_id)) = node_space_active(&mut tx, None, node_type, node_id).await?
    else {
        return Err(ShareError::NotFound);
    };
    let role = spaces::space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(ShareError::NotFound)?;
    if role < SpaceRole::Editor {
        return Err(ShareError::Forbidden);
    }
    if let Some(version_id) = options.pinned_version_id {
        if node_type != "file" {
            return Err(ShareError::Validation(
                "pinnedVersionId is only supported for file shares".to_owned(),
            ));
        }
        let belongs: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM file_version \
             WHERE id = $1 AND tenant_id = $2 AND file_id = $3)",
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
    let link = sqlx::query_as::<_, ShareLink>(
        "INSERT INTO share_link \
         (id, tenant_id, node_type, node_id, token_hash, token_prefix, permission, \
          expires_at, created_by, password_hash, max_downloads, max_views, pinned_version_id) \
         VALUES ($1, $2, $3, $4, $5, $6, 'read', $7, $8, $9, $10, $11, $12) \
         RETURNING id, tenant_id, node_type, node_id, token_hash, token_prefix, \
                   permission, expires_at, revoked_at, created_by, created_at, last_accessed_at, \
                   password_hash, max_downloads, download_count, max_views, view_count, \
                   pinned_version_id",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(node_type)
    .bind(node_id)
    .bind(&token_hash)
    .bind(&prefix)
    .bind(options.expires_at)
    .bind(actor_id)
    .bind(&password_hash)
    .bind(max_downloads)
    .bind(max_views)
    .bind(options.pinned_version_id)
    .fetch_one(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("share_link.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("share_link", link.id)
            .metadata(json!({
                "nodeType": node_type,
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
    node_type: &str,
    node_id: Uuid,
) -> Result<Vec<ShareLink>, ShareError> {
    let mut tx = pool.begin().await?;
    let Some((tenant_id, space_id)) = node_space_active(&mut tx, None, node_type, node_id).await?
    else {
        return Err(ShareError::NotFound);
    };
    let role = spaces::space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(ShareError::NotFound)?;
    if role < SpaceRole::Editor {
        return Err(ShareError::Forbidden);
    }
    let links = sqlx::query_as::<_, ShareLink>(
        "SELECT id, tenant_id, node_type, node_id, token_hash, token_prefix, \
                permission, expires_at, revoked_at, created_by, created_at, last_accessed_at, \
                password_hash, max_downloads, download_count, max_views, view_count, \
                pinned_version_id \
         FROM share_link \
         WHERE tenant_id = $1 AND node_type = $2 AND node_id = $3 AND revoked_at IS NULL \
         ORDER BY created_at DESC",
    )
    .bind(tenant_id)
    .bind(node_type)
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
    let Some((tenant_id, node_type, node_id)) = sqlx::query_as::<_, (Uuid, String, Uuid)>(
        "SELECT tenant_id, node_type, node_id FROM share_link \
         WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
    )
    .bind(link_id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Err(ShareError::NotFound);
    };
    let space_id: Option<Uuid> = match node_type.as_str() {
        "file" => {
            sqlx::query_scalar("SELECT space_id FROM file WHERE id = $1 AND tenant_id = $2")
                .bind(node_id)
                .bind(tenant_id)
                .fetch_optional(&mut *tx)
                .await?
        }
        "folder" => {
            sqlx::query_scalar("SELECT space_id FROM folder WHERE id = $1 AND tenant_id = $2")
                .bind(node_id)
                .bind(tenant_id)
                .fetch_optional(&mut *tx)
                .await?
        }
        _ => None,
    };
    if let Some(space_id) = space_id {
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
            .metadata(json!({ "nodeType": node_type, "nodeId": node_id })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn active_link_by_token(pool: &PgPool, token: &str) -> Result<ShareLink, ShareError> {
    let hash = hash_share_token(token);
    let link = sqlx::query_as::<_, ShareLink>(
        "SELECT id, tenant_id, node_type, node_id, token_hash, token_prefix, \
                permission, expires_at, revoked_at, created_by, created_at, last_accessed_at, \
                password_hash, max_downloads, download_count, max_views, view_count, \
                pinned_version_id \
         FROM share_link WHERE token_hash = $1",
    )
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
    let expires_at = Utc::now() + chrono::Duration::minutes(share_access_ttl_minutes());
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
    let result = match link.node_type.as_str() {
        "file" => sqlx::query_as::<_, (Uuid, String, i64, Option<String>, DateTime<Utc>)>(
            "SELECT f.id, f.name, COALESCE(v.size_bytes, f.size_bytes), \
                    COALESCE(v.content_type, f.content_type), f.updated_at \
             FROM file f \
             LEFT JOIN file_version v ON v.id = $3 AND v.tenant_id = f.tenant_id \
                                      AND v.file_id = f.id \
             WHERE f.id = $1 AND f.tenant_id = $2 AND f.deleted_at IS NULL \
               AND (f.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM folder p WHERE p.tenant_id = f.tenant_id \
                     AND p.id = f.parent_id AND p.deleted_at IS NULL))",
        )
        .bind(link.node_id)
        .bind(link.tenant_id)
        .bind(link.pinned_version_id)
        .fetch_optional(pool)
        .await?
        .map(|(id, name, size_bytes, content_type, updated_at)| {
            (
                id,
                name,
                Some(size_bytes),
                content_type,
                updated_at,
                "file".to_owned(),
            )
        }),
        "folder" => sqlx::query_as::<_, (Uuid, String, DateTime<Utc>)>(
            "SELECT fo.id, fo.name, fo.updated_at FROM folder fo \
             WHERE fo.id = $1 AND fo.tenant_id = $2 AND fo.deleted_at IS NULL \
               AND (fo.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM folder p WHERE p.tenant_id = fo.tenant_id \
                     AND p.id = fo.parent_id AND p.deleted_at IS NULL))",
        )
        .bind(link.node_id)
        .bind(link.tenant_id)
        .fetch_optional(pool)
        .await?
        .map(|(id, name, updated_at)| (id, name, None, None, updated_at, "folder".to_owned())),
        _ => None,
    };
    let Some((id, name, size_bytes, content_type, updated_at, node_type)) = result else {
        return Err(ShareError::NotFound);
    };
    consume_view(pool, &link).await?;
    Ok(PublicShare {
        link_id: link.id,
        tenant_id: link.tenant_id,
        node_type,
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
             SELECT id, parent_id FROM folder \
             WHERE id = $1 AND tenant_id = $3 AND deleted_at IS NULL \
             UNION ALL \
             SELECT p.id, p.parent_id FROM folder p \
             JOIN ancestors a ON p.id = a.parent_id \
             WHERE p.tenant_id = $3 AND p.deleted_at IS NULL \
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
    if link.node_type != "folder" {
        return Err(ShareError::Validation(
            "share link does not point to a folder".to_owned(),
        ));
    }
    let root_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM folder \
         WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL)",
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
        "SELECT id, 'folder'::text, name, NULL::bigint, NULL::text, updated_at \
             FROM folder \
             WHERE tenant_id = $1 AND parent_id = $2 AND deleted_at IS NULL \
             UNION ALL \
             SELECT id, 'file'::text, name, size_bytes, content_type, updated_at \
             FROM file \
             WHERE tenant_id = $1 AND parent_id = $2 AND deleted_at IS NULL \
             ORDER BY 3 ASC",
    )
    .bind(link.tenant_id)
    .bind(parent)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, node_type, name, size_bytes, content_type, updated_at)| PublicShareEntry {
                id,
                node_type,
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
) -> Result<PublicShareFile, ShareError> {
    let link = authorize_public_link(pool, token, access_token).await?;
    let resolved_file_id = match (link.node_type.as_str(), file_id) {
        ("file", None) => link.node_id,
        ("file", Some(_)) => {
            return Err(ShareError::Validation(
                "use the share link content endpoint for a file share".to_owned(),
            ));
        }
        ("folder", Some(file_id)) => {
            let parent_id: Option<Uuid> = sqlx::query_scalar(
                "SELECT parent_id FROM file \
                 WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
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
             JOIN file f ON f.id = v.file_id AND f.tenant_id = v.tenant_id \
             LEFT JOIN blob b ON b.id = v.blob_id AND b.tenant_id = f.tenant_id \
             WHERE v.id = $3 AND f.id = $1 AND f.tenant_id = $2 \
               AND f.deleted_at IS NULL AND v.version_no IS NOT NULL \
               AND (f.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM folder p WHERE p.tenant_id = f.tenant_id \
                     AND p.id = f.parent_id AND p.deleted_at IS NULL)) \
               AND (b.id IS NULL OR b.status = 'committed')",
        )
        .bind(resolved_file_id)
        .bind(link.tenant_id)
        .bind(version_id)
        .fetch_optional(pool)
        .await?
    } else {
        sqlx::query_as(
            "SELECT f.name, f.size_bytes, f.content_type, b.bucket, b.object_key \
             FROM file f LEFT JOIN blob b ON b.id = f.blob_id AND b.tenant_id = f.tenant_id \
             WHERE f.id = $1 AND f.tenant_id = $2 AND f.deleted_at IS NULL \
               AND (f.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM folder p WHERE p.tenant_id = f.tenant_id \
                     AND p.id = f.parent_id AND p.deleted_at IS NULL)) \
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
    consume_download(pool, &link).await?;
    record_public_audit(
        pool,
        &link,
        "share_link.downloaded",
        json!({
            "nodeType": link.node_type,
            "nodeId": resolved_file_id,
            "pinnedVersionId": link.pinned_version_id,
        }),
    )
    .await?;
    Ok(PublicShareFile {
        file_id: resolved_file_id,
        name,
        size_bytes,
        content_type,
        bucket,
        object_key,
    })
}

pub async fn public_file_share(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
) -> Result<PublicShareFile, ShareError> {
    load_public_file(pool, token, access_token, None).await
}

pub async fn public_folder_file_share(
    pool: &PgPool,
    token: &str,
    access_token: Option<&str>,
    file_id: Uuid,
) -> Result<PublicShareFile, ShareError> {
    load_public_file(pool, token, access_token, Some(file_id)).await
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
    let folder: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM folder \
         WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
    )
    .bind(entry_id)
    .bind(link.tenant_id)
    .fetch_optional(pool)
    .await?;
    if let Some((id, name)) = folder {
        if id == link.node_id || folder_within_share(pool, link.tenant_id, link.node_id, id).await?
        {
            return Ok((true, id, name));
        }
        return Err(ShareError::NotFound);
    }
    let file_parent: Option<Uuid> = sqlx::query_scalar(
        "SELECT parent_id FROM file \
         WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
    )
    .bind(entry_id)
    .bind(link.tenant_id)
    .fetch_optional(pool)
    .await?
    .flatten();
    let Some(parent_id) = file_parent else {
        return Err(ShareError::NotFound);
    };
    if !folder_within_share(pool, link.tenant_id, link.node_id, parent_id).await? {
        return Err(ShareError::NotFound);
    }
    let name: String = sqlx::query_scalar(
        "SELECT name FROM file WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
    )
    .bind(entry_id)
    .bind(link.tenant_id)
    .fetch_one(pool)
    .await?;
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
            "SELECT name FROM folder WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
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
        let folder: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT id, name FROM folder \
             WHERE tenant_id = $1 AND parent_id = $2 \
               AND lower(name) = lower($3) AND deleted_at IS NULL",
        )
        .bind(link.tenant_id)
        .bind(parent_id)
        .bind(segment)
        .fetch_optional(pool)
        .await?;
        if index != last_index {
            let Some((id, _)) = folder else {
                return Err(ShareError::NotFound);
            };
            parent_id = id;
            continue;
        }
        if let Some((id, name)) = folder {
            return Ok((true, id, name));
        }
        let file: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT id, name FROM file \
             WHERE tenant_id = $1 AND parent_id = $2 \
               AND lower(name) = lower($3) AND deleted_at IS NULL",
        )
        .bind(link.tenant_id)
        .bind(parent_id)
        .bind(segment)
        .fetch_optional(pool)
        .await?;
        if let Some((id, name)) = file {
            return Ok((false, id, name));
        }
        return Err(ShareError::NotFound);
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
             SELECT id, name, name::text AS rel_path FROM folder \
             WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL \
             UNION ALL \
             SELECT f.id, f.name, sub.rel_path || '/' || f.name FROM folder f \
             JOIN sub ON f.parent_id = sub.id \
             WHERE f.tenant_id = $2 AND f.deleted_at IS NULL \
         ) \
         SELECT sub.rel_path || '/' || file.name AS path, file.size_bytes, \
                file.content_type, blob.bucket, blob.object_key \
         FROM sub \
         JOIN file ON file.parent_id = sub.id AND file.tenant_id = $2 \
                  AND file.deleted_at IS NULL \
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
    if link.node_type == "file" {
        if entry_id.is_some() || path.is_some() {
            return Err(ShareError::Validation(
                "entry/path selection is only supported for folder shares".to_owned(),
            ));
        }
        let file = load_public_file(pool, token, access_token, None).await?;
        return Ok(PublicDownload::File(file));
    }
    if link.node_type != "folder" {
        return Err(ShareError::NotFound);
    }
    let root_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM folder \
         WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL)",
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
            "SELECT name FROM folder WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
        )
        .bind(link.node_id)
        .bind(link.tenant_id)
        .fetch_one(pool)
        .await?;
        (true, link.node_id, name)
    };
    if !target.0 {
        let file = load_public_file(pool, token, access_token, Some(target.1)).await?;
        return Ok(PublicDownload::File(file));
    }
    let entries = collect_archive_entries(pool, link.tenant_id, target.1).await?;
    consume_download(pool, &link).await?;
    record_public_audit(
        pool,
        &link,
        "share_link.downloaded",
        json!({
            "nodeType": "folder",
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
    if link.node_type != "folder" {
        return Err(ShareError::Validation(
            "manifest is only available for folder shares".to_owned(),
        ));
    }
    let name: Option<String> = sqlx::query_scalar(
        "SELECT name FROM folder WHERE id = $1 AND tenant_id = $2 AND deleted_at IS NULL",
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
    pub node_type: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub permission: String,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct OutgoingShareItem {
    pub grant_id: Uuid,
    pub node_type: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub grantee_name: Option<String>,
    pub permission: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct PublicLinkItem {
    pub id: Uuid,
    pub node_type: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Option<Uuid>,
    pub space_name: Option<String>,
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
    pub pinned_version_no: Option<i32>,
}

#[derive(Debug, Clone, FromRow)]
pub struct NodeGrantItem {
    pub id: Uuid,
    pub node_type: String,
    pub node_id: Uuid,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub grantee_name: Option<String>,
    pub permission: String,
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
        "SELECT 'folder'::text AS node_type, f.id AS node_id, f.name, f.space_id, \
                s.name AS space_name, f.parent_id, NULL::bigint AS size_bytes, \
                NULL::text AS content_type, g.permission, g.grantee_type, \
                g.grantee_id, f.updated_at \
         FROM node_grant g \
         JOIN folder f ON g.node_type = 'folder' AND f.id = g.node_id \
                      AND f.tenant_id = g.tenant_id AND f.deleted_at IS NULL \
         JOIN space s ON s.id = f.space_id AND s.tenant_id = f.tenant_id \
         JOIN app_user u ON u.id = $1 AND u.tenant_id = g.tenant_id AND u.status = 'active' \
         WHERE ((g.grantee_type = 'user' AND g.grantee_id = $1) \
             OR (g.grantee_type = 'team' AND EXISTS ( \
                 SELECT 1 FROM team_member tm \
                 WHERE tm.team_id = g.grantee_id AND tm.user_id = $1 \
                   AND tm.tenant_id = g.tenant_id))) \
           AND (f.parent_id IS NULL OR EXISTS ( \
               SELECT 1 FROM folder pf \
               WHERE pf.id = f.parent_id AND pf.tenant_id = f.tenant_id \
                 AND pf.deleted_at IS NULL)) \
         UNION ALL \
         SELECT 'file'::text, f.id, f.name, f.space_id, s.name, f.parent_id, \
                f.size_bytes, f.content_type, g.permission, g.grantee_type, \
                g.grantee_id, f.updated_at \
         FROM node_grant g \
         JOIN file f ON g.node_type = 'file' AND f.id = g.node_id \
                    AND f.tenant_id = g.tenant_id AND f.deleted_at IS NULL \
         JOIN space s ON s.id = f.space_id AND s.tenant_id = f.tenant_id \
         JOIN app_user u ON u.id = $1 AND u.tenant_id = g.tenant_id AND u.status = 'active' \
         WHERE ((g.grantee_type = 'user' AND g.grantee_id = $1) \
             OR (g.grantee_type = 'team' AND EXISTS ( \
                 SELECT 1 FROM team_member tm \
                 WHERE tm.team_id = g.grantee_id AND tm.user_id = $1 \
                   AND tm.tenant_id = g.tenant_id))) \
           AND (f.parent_id IS NULL OR EXISTS ( \
               SELECT 1 FROM folder pf \
               WHERE pf.id = f.parent_id AND pf.tenant_id = f.tenant_id \
                 AND pf.deleted_at IS NULL)) \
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
        "SELECT g.id AS grant_id, g.node_type, g.node_id, f.name, f.space_id, \
                s.name AS space_name, f.parent_id, g.grantee_type, g.grantee_id, \
                CASE WHEN g.grantee_type = 'user' \
                     THEN (SELECT display_name FROM app_user WHERE id = g.grantee_id) \
                     ELSE (SELECT name FROM team WHERE id = g.grantee_id) END AS grantee_name, \
                g.permission, g.created_at, g.updated_at \
         FROM node_grant g \
         JOIN folder f ON g.node_type = 'folder' AND f.id = g.node_id \
                      AND f.tenant_id = g.tenant_id AND f.deleted_at IS NULL \
         JOIN space s ON s.id = f.space_id AND s.tenant_id = f.tenant_id \
         WHERE g.tenant_id = (SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active') \
           AND (g.created_by = $1 OR EXISTS ( \
               SELECT 1 FROM space_member sm \
               WHERE sm.space_id = f.space_id AND sm.tenant_id = g.tenant_id \
                 AND sm.user_id = $1 AND sm.role IN ('owner', 'admin'))) \
         UNION ALL \
         SELECT g.id, g.node_type, g.node_id, f.name, f.space_id, s.name, f.parent_id, \
                g.grantee_type, g.grantee_id, \
                CASE WHEN g.grantee_type = 'user' \
                     THEN (SELECT display_name FROM app_user WHERE id = g.grantee_id) \
                     ELSE (SELECT name FROM team WHERE id = g.grantee_id) END, \
                g.permission, g.created_at, g.updated_at \
         FROM node_grant g \
         JOIN file f ON g.node_type = 'file' AND f.id = g.node_id \
                    AND f.tenant_id = g.tenant_id AND f.deleted_at IS NULL \
         JOIN space s ON s.id = f.space_id AND s.tenant_id = f.tenant_id \
         WHERE g.tenant_id = (SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active') \
           AND (g.created_by = $1 OR EXISTS ( \
               SELECT 1 FROM space_member sm \
               WHERE sm.space_id = f.space_id AND sm.tenant_id = g.tenant_id \
                 AND sm.user_id = $1 AND sm.role IN ('owner', 'admin'))) \
         ORDER BY created_at DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(actor_id)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Active public link metadata created by the actor (no plaintext tokens).
pub async fn list_my_public_links(
    pool: &PgPool,
    actor_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<Vec<PublicLinkItem>, ShareError> {
    let rows = sqlx::query_as::<_, PublicLinkItem>(
        "SELECT sl.id, sl.node_type, sl.node_id, \
                COALESCE(f.name, fo.name, '(deleted node)') AS name, \
                COALESCE(f.space_id, fo.space_id) AS space_id, \
                s.name AS space_name, sl.token_prefix, sl.permission, \
                sl.expires_at, sl.revoked_at, sl.created_at, sl.last_accessed_at, \
                (sl.password_hash IS NOT NULL) AS password_protected, \
                sl.max_downloads, sl.download_count, sl.max_views, sl.view_count, \
                sl.pinned_version_id, pv.version_no AS pinned_version_no \
         FROM share_link sl \
         LEFT JOIN file f ON sl.node_type = 'file' AND f.id = sl.node_id \
                         AND f.tenant_id = sl.tenant_id AND f.deleted_at IS NULL \
         LEFT JOIN folder fo ON sl.node_type = 'folder' AND fo.id = sl.node_id \
                            AND fo.tenant_id = sl.tenant_id AND fo.deleted_at IS NULL \
         LEFT JOIN file_version pv ON pv.id = sl.pinned_version_id \
                                  AND pv.tenant_id = sl.tenant_id \
         LEFT JOIN space s ON s.id = COALESCE(f.space_id, fo.space_id) \
                          AND s.tenant_id = sl.tenant_id \
         WHERE sl.created_by = $1 \
           AND sl.revoked_at IS NULL \
           AND sl.tenant_id = (SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active') \
         ORDER BY sl.created_at DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(actor_id)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// List grants on a node. Requires space admin/owner role on the node's space.
pub async fn list_node_grants(
    pool: &PgPool,
    actor_id: Uuid,
    node_type: &str,
    node_id: Uuid,
) -> Result<Vec<NodeGrantItem>, ShareError> {
    let mut tx = pool.begin().await?;
    let Some((tenant_id, space_id)) = node_space_active(&mut tx, None, node_type, node_id).await?
    else {
        return Err(ShareError::NotFound);
    };
    let role = spaces::space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(ShareError::NotFound)?;
    if role < SpaceRole::Admin {
        return Err(ShareError::Forbidden);
    }
    let rows = sqlx::query_as::<_, NodeGrantItem>(
        "SELECT g.id, g.node_type, g.node_id, g.grantee_type, g.grantee_id, \
                CASE WHEN g.grantee_type = 'user' \
                     THEN (SELECT display_name FROM app_user WHERE id = g.grantee_id) \
                     ELSE (SELECT name FROM team WHERE id = g.grantee_id) END AS grantee_name, \
                g.permission, g.created_at, g.updated_at \
         FROM node_grant g \
         WHERE g.tenant_id = $1 AND g.node_type = $2 AND g.node_id = $3 \
         ORDER BY g.created_at DESC",
    )
    .bind(tenant_id)
    .bind(node_type)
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
