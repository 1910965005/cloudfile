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
    spaces::{self, SpaceError, SpaceRole},
};

#[derive(Debug)]
pub enum ShareError {
    Database(sqlx::Error),
    Space(SpaceError),
    Validation(String),
    NotFound,
    Forbidden,
    Random(String),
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
            Self::Random(message) => f.write_str(message),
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

type PublicEntryRow = (
    Uuid,
    String,
    String,
    Option<i64>,
    Option<String>,
    DateTime<Utc>,
);

type PublicFileRow = (String, i64, Option<String>, String, Option<String>);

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
    expires_at: Option<DateTime<Utc>>,
) -> Result<(ShareLink, String), ShareError> {
    if let Some(expires_at) = expires_at
        && expires_at <= Utc::now()
    {
        return Err(ShareError::Validation(
            "expiresAt must be in the future".to_owned(),
        ));
    }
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
    let token = generate_token()?;
    let token_hash = hash_share_token(&token);
    let prefix = token_prefix(&token);
    let link = sqlx::query_as::<_, ShareLink>(
        "INSERT INTO share_link \
         (id, tenant_id, node_type, node_id, token_hash, token_prefix, permission, \
          expires_at, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, 'read', $7, $8) \
         RETURNING id, tenant_id, node_type, node_id, token_hash, token_prefix, \
                   permission, expires_at, revoked_at, created_by, created_at, last_accessed_at",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(node_type)
    .bind(node_id)
    .bind(&token_hash)
    .bind(&prefix)
    .bind(expires_at)
    .bind(actor_id)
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
                "expiresAt": expires_at,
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
                permission, expires_at, revoked_at, created_by, created_at, last_accessed_at \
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
                permission, expires_at, revoked_at, created_by, created_at, last_accessed_at \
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

/// Resolve a public share link to active file/folder metadata.
pub async fn resolve_public_share(pool: &PgPool, token: &str) -> Result<PublicShare, ShareError> {
    let link = active_link_by_token(pool, token).await?;
    let result = match link.node_type.as_str() {
        "file" => sqlx::query_as::<_, (Uuid, String, i64, Option<String>, DateTime<Utc>)>(
            "SELECT f.id, f.name, f.size_bytes, f.content_type, f.updated_at \
             FROM file f \
             WHERE f.id = $1 AND f.tenant_id = $2 AND f.deleted_at IS NULL \
               AND (f.parent_id IS NULL OR EXISTS ( \
                   SELECT 1 FROM folder p WHERE p.tenant_id = f.tenant_id \
                     AND p.id = f.parent_id AND p.deleted_at IS NULL))",
        )
        .bind(link.node_id)
        .bind(link.tenant_id)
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
    Ok(PublicShare {
        link_id: link.id,
        tenant_id: link.tenant_id,
        node_type,
        node_id: id,
        name,
        size_bytes,
        content_type,
        updated_at,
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
    parent_id: Option<Uuid>,
) -> Result<Vec<PublicShareEntry>, ShareError> {
    let link = active_link_by_token(pool, token).await?;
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
    file_id: Option<Uuid>,
) -> Result<PublicShareFile, ShareError> {
    let link = active_link_by_token(pool, token).await?;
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
    let row: Option<PublicFileRow> = sqlx::query_as(
        "SELECT f.name, f.size_bytes, f.content_type, b.bucket, b.object_key \
         FROM file f LEFT JOIN blob b ON b.id = f.blob_id AND b.tenant_id = f.tenant_id \
         WHERE f.id = $1 AND f.tenant_id = $2 AND f.deleted_at IS NULL \
           AND (b.id IS NULL OR b.status = 'committed')",
    )
    .bind(resolved_file_id)
    .bind(link.tenant_id)
    .fetch_optional(pool)
    .await?;
    let Some((name, size_bytes, content_type, bucket, object_key)) = row else {
        return Err(ShareError::NotFound);
    };
    sqlx::query("UPDATE share_link SET last_accessed_at = now() WHERE id = $1")
        .bind(link.id)
        .execute(pool)
        .await?;
    let mut conn = pool.acquire().await?;
    audit::record(
        &mut conn,
        &AuditEntry::new("share_link.downloaded")
            .tenant(link.tenant_id)
            .target("share_link", link.id)
            .metadata(json!({ "nodeType": link.node_type, "nodeId": resolved_file_id })),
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

pub async fn public_file_share(pool: &PgPool, token: &str) -> Result<PublicShareFile, ShareError> {
    load_public_file(pool, token, None).await
}

pub async fn public_folder_file_share(
    pool: &PgPool,
    token: &str,
    file_id: Uuid,
) -> Result<PublicShareFile, ShareError> {
    load_public_file(pool, token, Some(file_id)).await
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
