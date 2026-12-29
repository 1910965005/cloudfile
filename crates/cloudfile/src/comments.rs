//! Flat node comments with hard deletion and audit trail.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    authz::{self, Permission},
    identity,
    spaces::SpaceRole,
};

#[derive(Debug)]
pub enum CommentError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
}

impl From<sqlx::Error> for CommentError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<authz::AuthzError> for CommentError {
    fn from(error: authz::AuthzError) -> Self {
        match error {
            authz::AuthzError::Database(error) => Self::Database(error),
            authz::AuthzError::Validation(message) => Self::Validation(message),
            authz::AuthzError::NotFound => Self::NotFound,
            authz::AuthzError::Forbidden => Self::Forbidden,
        }
    }
}

impl std::fmt::Display for CommentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
        }
    }
}

impl std::error::Error for CommentError {}

#[derive(Debug, Clone)]
pub struct CommentView {
    pub id: Uuid,
    pub node_id: Uuid,
    pub author_id: Uuid,
    pub author_name: String,
    pub author_avatar_url: Option<String>,
    pub author_status_emoji: Option<String>,
    pub author_status_text: Option<String>,
    pub body: String,
    pub edited_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct CommentRow {
    id: Uuid,
    node_id: Uuid,
    author_id: Uuid,
    author_name: String,
    author_avatar_object_key: Option<String>,
    author_avatar_updated_at: Option<DateTime<Utc>>,
    author_status_emoji: Option<String>,
    author_status_text: Option<String>,
    body: String,
    edited_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    total_count: i64,
}

#[derive(Debug, Clone)]
pub struct CommentPage {
    pub total: i64,
    pub items: Vec<CommentView>,
}

#[derive(FromRow)]
struct CommentRecord {
    tenant_id: Uuid,
    node_id: Uuid,
    author_id: Uuid,
}

fn normalize_body(input: &str) -> Result<String, CommentError> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 4000 {
        return Err(CommentError::Validation(
            "comment body must be 1-4000 characters".to_owned(),
        ));
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
    {
        return Err(CommentError::Validation(
            "comment body contains unsupported control characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

async fn active_actor(
    conn: &mut PgConnection,
    actor_id: Uuid,
) -> Result<(Uuid, bool), CommentError> {
    sqlx::query_as::<_, (Uuid, bool)>(
        "SELECT tenant_id, is_platform_admin FROM app_user \
         WHERE id = $1 AND status = 'active'",
    )
    .bind(actor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(CommentError::Forbidden)
}

struct AuthorProfile {
    name: String,
    avatar_url: Option<String>,
    status_emoji: Option<String>,
    status_text: Option<String>,
}

#[derive(FromRow)]
struct AuthorProfileRow {
    display_name: String,
    avatar_object_key: Option<String>,
    avatar_updated_at: Option<DateTime<Utc>>,
    status_emoji: Option<String>,
    status_text: Option<String>,
}

async fn author_profile(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    author_id: Uuid,
) -> Result<AuthorProfile, CommentError> {
    let row = sqlx::query_as::<_, AuthorProfileRow>(
        "SELECT display_name, avatar_object_key, avatar_updated_at, status_emoji, status_text \
         FROM app_user WHERE id = $1 AND tenant_id = $2",
    )
    .bind(author_id)
    .bind(tenant_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(CommentError::NotFound)?;
    Ok(AuthorProfile {
        name: row.display_name,
        avatar_url: identity::avatar_url(
            author_id,
            row.avatar_object_key.is_some(),
            row.avatar_updated_at,
        ),
        status_emoji: row.status_emoji,
        status_text: row.status_text,
    })
}

async fn load_comment_for_update(
    conn: &mut PgConnection,
    actor_tenant: Uuid,
    comment_id: Uuid,
) -> Result<CommentRecord, CommentError> {
    sqlx::query_as::<_, CommentRecord>(
        "SELECT c.tenant_id, c.node_id, c.author_id \
         FROM node_comment c \
         JOIN node n ON n.id = c.node_id AND n.tenant_id = c.tenant_id \
         WHERE c.id = $1 AND c.tenant_id = $2 \
           AND n.kind IN ('file', 'folder') AND n.deleted_at IS NULL \
           AND n.staging_job_id IS NULL \
         FOR UPDATE OF c",
    )
    .bind(comment_id)
    .bind(actor_tenant)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(CommentError::NotFound)
}

/// Batch comment counts for many nodes in one query.
pub async fn comment_counts_for_nodes_conn(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    node_ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, i64>, sqlx::Error> {
    if node_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows = sqlx::query_as::<_, (Uuid, i64)>(
        "SELECT node_id, count(*)::bigint FROM node_comment \
         WHERE tenant_id = $1 AND node_id = ANY($2::uuid[]) \
         GROUP BY node_id",
    )
    .bind(tenant_id)
    .bind(node_ids)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().collect())
}

/// List comments for an accessible active node in chronological order.
pub async fn list_comments(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<CommentPage, CommentError> {
    let mut conn = pool.acquire().await?;
    let access =
        authz::require_permission_conn(&mut conn, actor_id, node_id, Permission::View).await?;
    let rows = sqlx::query_as::<_, CommentRow>(
        "SELECT c.id, c.node_id, c.author_id, u.display_name AS author_name, \
                u.avatar_object_key AS author_avatar_object_key, \
                u.avatar_updated_at AS author_avatar_updated_at, \
                u.status_emoji AS author_status_emoji, u.status_text AS author_status_text, \
                c.body, c.edited_at, c.created_at, c.updated_at, \
                count(*) OVER() AS total_count \
         FROM node_comment c \
         JOIN app_user u ON u.id = c.author_id AND u.tenant_id = c.tenant_id \
         WHERE c.tenant_id = $1 AND c.node_id = $2 \
         ORDER BY c.created_at ASC, c.id ASC \
         LIMIT $3 OFFSET $4",
    )
    .bind(access.tenant_id)
    .bind(node_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&mut *conn)
    .await?;
    let total = rows.first().map(|row| row.total_count).unwrap_or(0);
    let items = rows
        .into_iter()
        .map(|row| CommentView {
            id: row.id,
            node_id: row.node_id,
            author_id: row.author_id,
            author_name: row.author_name,
            author_avatar_url: identity::avatar_url(
                row.author_id,
                row.author_avatar_object_key.is_some(),
                row.author_avatar_updated_at,
            ),
            author_status_emoji: row.author_status_emoji,
            author_status_text: row.author_status_text,
            body: row.body,
            edited_at: row.edited_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
        .collect();
    Ok(CommentPage { total, items })
}

/// Create a comment on an active node (viewer+).
pub async fn create_comment(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    body: &str,
) -> Result<CommentView, CommentError> {
    let body = normalize_body(body)?;
    let mut tx = pool.begin().await?;
    let access =
        authz::require_permission_conn(&mut tx, actor_id, node_id, Permission::Comment).await?;
    let eligible: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE id = $1 AND tenant_id = $2 AND kind IN ('file', 'folder') \
           AND deleted_at IS NULL AND staging_job_id IS NULL)",
    )
    .bind(node_id)
    .bind(access.tenant_id)
    .fetch_one(&mut *tx)
    .await?;
    if !eligible {
        return Err(CommentError::NotFound);
    }
    let comment_id = Uuid::now_v7();
    let created = sqlx::query_as::<_, (Uuid, Option<DateTime<Utc>>, DateTime<Utc>, DateTime<Utc>)>(
        "INSERT INTO node_comment (id, tenant_id, node_id, author_id, body) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, edited_at, created_at, updated_at",
    )
    .bind(comment_id)
    .bind(access.tenant_id)
    .bind(node_id)
    .bind(actor_id)
    .bind(&body)
    .fetch_one(&mut *tx)
    .await?;
    let author = author_profile(&mut tx, access.tenant_id, actor_id).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("comment.created")
            .tenant(access.tenant_id)
            .actor(actor_id)
            .target("comment", comment_id)
            .metadata(json!({ "nodeId": node_id })),
    )
    .await?;
    tx.commit().await?;
    Ok(CommentView {
        id: created.0,
        node_id,
        author_id: actor_id,
        author_name: author.name,
        author_avatar_url: author.avatar_url,
        author_status_emoji: author.status_emoji,
        author_status_text: author.status_text,
        body,
        edited_at: created.1,
        created_at: created.2,
        updated_at: created.3,
    })
}

/// Edit a comment. Only its author may edit while they can still view the node.
pub async fn update_comment(
    pool: &PgPool,
    actor_id: Uuid,
    comment_id: Uuid,
    body: &str,
) -> Result<CommentView, CommentError> {
    let body = normalize_body(body)?;
    let mut tx = pool.begin().await?;
    let (actor_tenant, _) = active_actor(&mut tx, actor_id).await?;
    let current = load_comment_for_update(&mut tx, actor_tenant, comment_id).await?;
    if current.author_id != actor_id {
        return Err(CommentError::Forbidden);
    }
    authz::require_permission_conn(&mut tx, actor_id, current.node_id, Permission::Comment).await?;
    let updated = sqlx::query_as::<_, (Option<DateTime<Utc>>, DateTime<Utc>, DateTime<Utc>)>(
        "UPDATE node_comment \
         SET body = $2, edited_at = now(), updated_at = now() \
         WHERE id = $1 AND tenant_id = $3 \
         RETURNING edited_at, created_at, updated_at",
    )
    .bind(comment_id)
    .bind(&body)
    .bind(current.tenant_id)
    .fetch_one(&mut *tx)
    .await?;
    let author = author_profile(&mut tx, current.tenant_id, actor_id).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("comment.updated")
            .tenant(current.tenant_id)
            .actor(actor_id)
            .target("comment", comment_id)
            .metadata(json!({ "nodeId": current.node_id })),
    )
    .await?;
    tx.commit().await?;
    Ok(CommentView {
        id: comment_id,
        node_id: current.node_id,
        author_id: actor_id,
        author_name: author.name,
        author_avatar_url: author.avatar_url,
        author_status_emoji: author.status_emoji,
        author_status_text: author.status_text,
        body,
        edited_at: updated.0,
        created_at: updated.1,
        updated_at: updated.2,
    })
}

/// Hard-delete a comment. Authors may delete their own comments; space
/// admins/owners and platform admins may delete any comment in their tenant.
pub async fn delete_comment(
    pool: &PgPool,
    actor_id: Uuid,
    comment_id: Uuid,
) -> Result<(), CommentError> {
    let mut tx = pool.begin().await?;
    let (actor_tenant, platform_admin) = active_actor(&mut tx, actor_id).await?;
    let current = load_comment_for_update(&mut tx, actor_tenant, comment_id).await?;
    let mut allowed = platform_admin;
    if !allowed {
        let access =
            authz::require_permission_conn(&mut tx, actor_id, current.node_id, Permission::View)
                .await?;
        allowed = current.author_id == actor_id
            || matches!(access.base_role, Some(role) if role >= SpaceRole::Admin);
    }
    if !allowed {
        return Err(CommentError::Forbidden);
    }
    sqlx::query("DELETE FROM node_comment WHERE id = $1 AND tenant_id = $2")
        .bind(comment_id)
        .bind(current.tenant_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("comment.deleted")
            .tenant(current.tenant_id)
            .actor(actor_id)
            .target("comment", comment_id)
            .metadata(json!({
                "nodeId": current.node_id,
                "authorId": current.author_id,
                "deletedBy": actor_id,
                "hardDeleted": true,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
