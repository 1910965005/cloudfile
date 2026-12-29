//! Space-level tag dictionary, personal tags and node tag assignments.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    authz::{self, Permission},
    spaces::{self, SpaceRole},
};

#[derive(Debug)]
pub enum TagError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
}

impl From<sqlx::Error> for TagError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<authz::AuthzError> for TagError {
    fn from(error: authz::AuthzError) -> Self {
        match error {
            authz::AuthzError::Database(error) => Self::Database(error),
            authz::AuthzError::Validation(message) => Self::Validation(message),
            authz::AuthzError::NotFound => Self::NotFound,
            authz::AuthzError::Forbidden => Self::Forbidden,
        }
    }
}

impl From<spaces::SpaceError> for TagError {
    fn from(error: spaces::SpaceError) -> Self {
        match error {
            spaces::SpaceError::Database(error) => Self::Database(error),
            spaces::SpaceError::Validation(message) => Self::Validation(message),
            spaces::SpaceError::NotFound => Self::NotFound,
            spaces::SpaceError::Forbidden => Self::Forbidden,
            spaces::SpaceError::Conflict(message) => Self::Conflict(message),
        }
    }
}

impl std::fmt::Display for TagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for TagError {}

fn map_write_error(error: sqlx::Error) -> TagError {
    if let sqlx::Error::Database(database) = &error
        && database.code().as_deref() == Some("23505")
    {
        return TagError::Conflict("a tag with that name already exists".to_owned());
    }
    TagError::Database(error)
}

#[derive(Debug, Clone, FromRow)]
pub struct Tag {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Option<Uuid>,
    pub owner_user_id: Option<Uuid>,
    pub name: String,
    pub color: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct NodeTags {
    pub space: Vec<Tag>,
    pub personal: Vec<Tag>,
}

fn validate_name(value: &str) -> Result<String, TagError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 64 {
        return Err(TagError::Validation(
            "tag name must be 1-64 characters".to_owned(),
        ));
    }
    if trimmed.chars().any(|ch| ch.is_control()) {
        return Err(TagError::Validation(
            "tag name must not contain control characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_color(value: Option<&str>) -> Result<Option<String>, TagError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.len() != 7
        || !value.starts_with('#')
        || !value[1..].chars().all(|ch| ch.is_ascii_hexdigit())
    {
        return Err(TagError::Validation(
            "color must be a #RRGGBB hex value".to_owned(),
        ));
    }
    Ok(Some(value.to_ascii_lowercase()))
}

async fn space_tag_access(
    conn: &mut PgConnection,
    actor_id: Uuid,
    space_id: Uuid,
    required: SpaceRole,
) -> Result<Uuid, TagError> {
    let tenant_id: Uuid = sqlx::query_scalar(
        "SELECT s.tenant_id FROM space s \
         JOIN app_user u ON u.id = $2 AND u.tenant_id = s.tenant_id AND u.status = 'active' \
         WHERE s.id = $1",
    )
    .bind(space_id)
    .bind(actor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(TagError::NotFound)?;
    let role = spaces::space_role_for_user(&mut *conn, space_id, actor_id)
        .await?
        .ok_or(TagError::NotFound)?;
    if role < required {
        return Err(TagError::Forbidden);
    }
    Ok(tenant_id)
}

async fn active_user_tenant(conn: &mut PgConnection, actor_id: Uuid) -> Result<Uuid, TagError> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active'",
    )
    .bind(actor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(TagError::Forbidden)
}

async fn tag_by_id_conn(conn: &mut PgConnection, tag_id: Uuid) -> Result<Tag, TagError> {
    sqlx::query_as::<_, Tag>(
        "SELECT id, tenant_id, space_id, owner_user_id, name, color, created_by, \
                created_at, updated_at \
         FROM tag WHERE id = $1",
    )
    .bind(tag_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(TagError::NotFound)
}

async fn ensure_tag_manage(
    conn: &mut PgConnection,
    actor_id: Uuid,
    tag: &Tag,
) -> Result<(), TagError> {
    if let Some(space_id) = tag.space_id {
        let tenant_id = space_tag_access(&mut *conn, actor_id, space_id, SpaceRole::Admin).await?;
        if tenant_id != tag.tenant_id {
            return Err(TagError::NotFound);
        }
        return Ok(());
    }
    let actor_tenant = active_user_tenant(&mut *conn, actor_id).await?;
    if tag.owner_user_id != Some(actor_id) || actor_tenant != tag.tenant_id {
        return Err(TagError::NotFound);
    }
    Ok(())
}

pub async fn list_space_tags(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
) -> Result<Vec<Tag>, TagError> {
    let mut conn = pool.acquire().await?;
    let tenant_id = space_tag_access(&mut conn, actor_id, space_id, SpaceRole::Viewer).await?;
    let tags = sqlx::query_as::<_, Tag>(
        "SELECT id, tenant_id, space_id, owner_user_id, name, color, created_by, \
                created_at, updated_at \
         FROM tag \
         WHERE tenant_id = $1 AND space_id = $2 ORDER BY lower(name), id",
    )
    .bind(tenant_id)
    .bind(space_id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(tags)
}

pub async fn create_space_tag(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    name: &str,
    color: Option<&str>,
) -> Result<Tag, TagError> {
    let name = validate_name(name)?;
    let color = validate_color(color)?;
    let mut tx = pool.begin().await?;
    let tenant_id = space_tag_access(&mut tx, actor_id, space_id, SpaceRole::Editor).await?;
    let tag = sqlx::query_as::<_, Tag>(
        "INSERT INTO tag (id, tenant_id, space_id, name, color, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         RETURNING id, tenant_id, space_id, owner_user_id, name, color, created_by, \
                   created_at, updated_at",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(space_id)
    .bind(&name)
    .bind(color.as_deref())
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;
    audit::record(
        &mut tx,
        &AuditEntry::new("tag.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("tag", tag.id)
            .metadata(json!({ "scope": "space", "spaceId": space_id, "name": name })),
    )
    .await?;
    tx.commit().await?;
    Ok(tag)
}

pub async fn list_personal_tags(pool: &PgPool, actor_id: Uuid) -> Result<Vec<Tag>, TagError> {
    let mut conn = pool.acquire().await?;
    let tenant_id = active_user_tenant(&mut conn, actor_id).await?;
    let tags = sqlx::query_as::<_, Tag>(
        "SELECT id, tenant_id, space_id, owner_user_id, name, color, created_by, \
                created_at, updated_at \
         FROM tag \
         WHERE tenant_id = $1 AND owner_user_id = $2 ORDER BY lower(name), id",
    )
    .bind(tenant_id)
    .bind(actor_id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(tags)
}

pub async fn create_personal_tag(
    pool: &PgPool,
    actor_id: Uuid,
    name: &str,
    color: Option<&str>,
) -> Result<Tag, TagError> {
    let name = validate_name(name)?;
    let color = validate_color(color)?;
    let mut tx = pool.begin().await?;
    let tenant_id = active_user_tenant(&mut tx, actor_id).await?;
    let tag = sqlx::query_as::<_, Tag>(
        "INSERT INTO tag (id, tenant_id, owner_user_id, name, color, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         RETURNING id, tenant_id, space_id, owner_user_id, name, color, created_by, \
                   created_at, updated_at",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(actor_id)
    .bind(&name)
    .bind(color.as_deref())
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;
    audit::record(
        &mut tx,
        &AuditEntry::new("tag.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("tag", tag.id)
            .metadata(json!({ "scope": "personal", "name": name })),
    )
    .await?;
    tx.commit().await?;
    Ok(tag)
}

pub async fn update_tag(
    pool: &PgPool,
    actor_id: Uuid,
    tag_id: Uuid,
    name: Option<&str>,
    color: Option<Option<&str>>,
) -> Result<Tag, TagError> {
    let new_name = name.map(validate_name).transpose()?;
    let new_color = match color {
        Some(value) => Some(validate_color(value)?),
        None => None,
    };
    let mut tx = pool.begin().await?;
    let current = tag_by_id_conn(&mut tx, tag_id).await?;
    ensure_tag_manage(&mut tx, actor_id, &current).await?;
    let name = new_name.unwrap_or_else(|| current.name.clone());
    let color = match new_color {
        Some(value) => value,
        None => current.color.clone(),
    };
    let updated = sqlx::query_as::<_, Tag>(
        "UPDATE tag SET name = $2, color = $3, updated_at = now() \
         WHERE id = $1 \
         RETURNING id, tenant_id, space_id, owner_user_id, name, color, created_by, \
                   created_at, updated_at",
    )
    .bind(tag_id)
    .bind(&name)
    .bind(color.as_deref())
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;
    audit::record(
        &mut tx,
        &AuditEntry::new("tag.updated")
            .tenant(current.tenant_id)
            .actor(actor_id)
            .target("tag", tag_id)
            .metadata(json!({ "from": current.name, "to": name })),
    )
    .await?;
    tx.commit().await?;
    Ok(updated)
}

pub async fn delete_tag(pool: &PgPool, actor_id: Uuid, tag_id: Uuid) -> Result<(), TagError> {
    let mut tx = pool.begin().await?;
    let current = tag_by_id_conn(&mut tx, tag_id).await?;
    ensure_tag_manage(&mut tx, actor_id, &current).await?;
    sqlx::query("DELETE FROM tag WHERE id = $1")
        .bind(tag_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("tag.deleted")
            .tenant(current.tenant_id)
            .actor(actor_id)
            .target("tag", tag_id)
            .metadata(json!({ "name": current.name })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn visible_node_tags_conn(
    conn: &mut PgConnection,
    actor_id: Uuid,
    tenant_id: Uuid,
    node_id: Uuid,
) -> Result<NodeTags, TagError> {
    let tags = sqlx::query_as::<_, Tag>(
        "SELECT t.id, t.tenant_id, t.space_id, t.owner_user_id, t.name, t.color, \
                t.created_by, t.created_at, t.updated_at \
         FROM node_tag nt JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
         WHERE nt.tenant_id = $1 AND nt.node_id = $2 \
           AND (t.space_id IS NOT NULL OR t.owner_user_id = $3) \
         ORDER BY (t.owner_user_id IS NOT NULL), lower(t.name), t.id",
    )
    .bind(tenant_id)
    .bind(node_id)
    .bind(actor_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut space = Vec::new();
    let mut personal = Vec::new();
    for tag in tags {
        if tag.space_id.is_some() {
            space.push(tag);
        } else {
            personal.push(tag);
        }
    }
    Ok(NodeTags { space, personal })
}

pub async fn get_node_tags(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<NodeTags, TagError> {
    let mut tx = pool.begin().await?;
    let access =
        authz::require_permission_conn(&mut tx, actor_id, node_id, Permission::View).await?;
    let tags = visible_node_tags_conn(&mut tx, actor_id, access.tenant_id, node_id).await?;
    tx.commit().await?;
    Ok(tags)
}

#[derive(FromRow)]
struct NodeTagRow {
    node_id: Uuid,
    id: Uuid,
    tenant_id: Uuid,
    space_id: Option<Uuid>,
    owner_user_id: Option<Uuid>,
    name: String,
    color: Option<String>,
    created_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Batch-load visible tags for many nodes in one query, grouped by node ID.
pub async fn visible_tags_for_nodes_conn(
    conn: &mut PgConnection,
    actor_id: Uuid,
    tenant_id: Uuid,
    node_ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, NodeTags>, sqlx::Error> {
    if node_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows = sqlx::query_as::<_, NodeTagRow>(
        "SELECT nt.node_id, t.id, t.tenant_id, t.space_id, t.owner_user_id, \
                t.name, t.color, t.created_by, t.created_at, t.updated_at \
         FROM node_tag nt \
         JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
         WHERE nt.tenant_id = $1 AND nt.node_id = ANY($2::uuid[]) \
           AND (t.space_id IS NOT NULL OR t.owner_user_id = $3) \
         ORDER BY nt.node_id, (t.owner_user_id IS NOT NULL), lower(t.name), t.id",
    )
    .bind(tenant_id)
    .bind(node_ids)
    .bind(actor_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut grouped: std::collections::HashMap<Uuid, NodeTags> = std::collections::HashMap::new();
    for row in rows {
        let tag = Tag {
            id: row.id,
            tenant_id: row.tenant_id,
            space_id: row.space_id,
            owner_user_id: row.owner_user_id,
            name: row.name,
            color: row.color,
            created_by: row.created_by,
            created_at: row.created_at,
            updated_at: row.updated_at,
        };
        let entry = grouped.entry(row.node_id).or_default();
        if tag.space_id.is_some() {
            entry.space.push(tag);
        } else {
            entry.personal.push(tag);
        }
    }
    Ok(grouped)
}

/// Replace requested tag groups on a node. Omitting a group leaves it intact.
/// Changing space tags requires editor; personal tags require only viewer.
pub async fn set_node_tags(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    space_tag_ids: Option<&[Uuid]>,
    personal_tag_ids: Option<&[Uuid]>,
) -> Result<NodeTags, TagError> {
    let mut tx = pool.begin().await?;
    let access =
        authz::require_permission_conn(&mut tx, actor_id, node_id, Permission::View).await?;
    let tenant_id = access.tenant_id;
    let space_id = access.space_id;

    if let Some(ids) = personal_tag_ids {
        validate_tag_id_list(ids)?;
        let unique = ids
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let owned: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint FROM tag \
             WHERE tenant_id = $1 AND owner_user_id = $2 AND space_id IS NULL \
               AND id = ANY($3::uuid[])",
        )
        .bind(tenant_id)
        .bind(actor_id)
        .bind(unique.iter().copied().collect::<Vec<_>>())
        .fetch_one(&mut *tx)
        .await?;
        if owned != i64::try_from(unique.len()).unwrap_or(i64::MAX) {
            return Err(TagError::NotFound);
        }
    }

    if let Some(ids) = space_tag_ids {
        validate_tag_id_list(ids)?;
        let mut requested = ids.to_vec();
        requested.sort_unstable();
        requested.dedup();
        let valid: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint FROM tag \
             WHERE tenant_id = $1 AND space_id = $2 AND id = ANY($3::uuid[])",
        )
        .bind(tenant_id)
        .bind(space_id)
        .bind(&requested)
        .fetch_one(&mut *tx)
        .await?;
        if valid != i64::try_from(requested.len()).unwrap_or(i64::MAX) {
            return Err(TagError::NotFound);
        }
        let existing: Vec<Uuid> = sqlx::query_scalar(
            "SELECT nt.tag_id FROM node_tag nt \
             JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
             WHERE nt.tenant_id = $1 AND nt.node_id = $2 AND t.space_id = $3 \
             ORDER BY nt.tag_id",
        )
        .bind(tenant_id)
        .bind(node_id)
        .bind(space_id)
        .fetch_all(&mut *tx)
        .await?;
        if requested != existing && !access.has(Permission::AssignSpaceTag) {
            return Err(TagError::Forbidden);
        }
        if requested != existing {
            sqlx::query(
                "DELETE FROM node_tag nt USING tag t \
                 WHERE nt.tag_id = t.id AND nt.tenant_id = t.tenant_id \
                   AND nt.tenant_id = $1 AND nt.node_id = $2 AND t.space_id = $3",
            )
            .bind(tenant_id)
            .bind(node_id)
            .bind(space_id)
            .execute(&mut *tx)
            .await?;
            for tag_id in requested {
                sqlx::query(
                    "INSERT INTO node_tag (tenant_id, node_id, tag_id, assigned_by) \
                     VALUES ($1, $2, $3, $4)",
                )
                .bind(tenant_id)
                .bind(node_id)
                .bind(tag_id)
                .bind(actor_id)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    if let Some(ids) = personal_tag_ids {
        sqlx::query(
            "DELETE FROM node_tag nt USING tag t \
             WHERE nt.tag_id = t.id AND nt.tenant_id = t.tenant_id \
               AND nt.tenant_id = $1 AND nt.node_id = $2 AND t.owner_user_id = $3",
        )
        .bind(tenant_id)
        .bind(node_id)
        .bind(actor_id)
        .execute(&mut *tx)
        .await?;
        let mut seen = std::collections::BTreeSet::new();
        for tag_id in ids {
            if seen.insert(*tag_id) {
                sqlx::query(
                    "INSERT INTO node_tag (tenant_id, node_id, tag_id, assigned_by) \
                     VALUES ($1, $2, $3, $4)",
                )
                .bind(tenant_id)
                .bind(node_id)
                .bind(tag_id)
                .bind(actor_id)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    let tags = visible_node_tags_conn(&mut tx, actor_id, tenant_id, node_id).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("node.tags_updated")
            .tenant(tenant_id)
            .actor(actor_id)
            .target(&access.kind, node_id)
            .metadata(json!({
                "spaceTagIds": space_tag_ids,
                "personalTagIds": personal_tag_ids,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(tags)
}

fn validate_tag_id_list(ids: &[Uuid]) -> Result<(), TagError> {
    if ids.len() > 100 {
        return Err(TagError::Validation(
            "at most 100 tags are allowed per group".to_owned(),
        ));
    }
    Ok(())
}

/// Copy space tags into the target space (reusing/creating by name) and copy
/// the actor's own personal tags. Used by single-file and async folder copies.
pub async fn copy_node_tags_conn(
    conn: &mut PgConnection,
    actor_id: Option<Uuid>,
    source_node_id: Uuid,
    target_node_id: Uuid,
    target_space_id: Uuid,
) -> Result<(), sqlx::Error> {
    let source: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT tenant_id, space_id FROM node WHERE id = $1")
            .bind(source_node_id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some((tenant_id, source_space_id)) = source else {
        return Ok(());
    };
    let space_tags: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT t.name, t.color FROM node_tag nt \
         JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
         WHERE nt.tenant_id = $1 AND nt.node_id = $2 AND t.space_id = $3 \
         ORDER BY lower(t.name), t.id",
    )
    .bind(tenant_id)
    .bind(source_node_id)
    .bind(source_space_id)
    .fetch_all(&mut *conn)
    .await?;
    for (name, color) in space_tags {
        let existing: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM tag \
             WHERE tenant_id = $1 AND space_id = $2 AND lower(name) = lower($3)",
        )
        .bind(tenant_id)
        .bind(target_space_id)
        .bind(&name)
        .fetch_optional(&mut *conn)
        .await?;
        let tag_id = match existing {
            Some(id) => id,
            None => {
                let id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO tag (id, tenant_id, space_id, name, color, created_by) \
                     VALUES ($1, $2, $3, $4, $5, $6)",
                )
                .bind(id)
                .bind(tenant_id)
                .bind(target_space_id)
                .bind(&name)
                .bind(color.as_deref())
                .bind(actor_id)
                .execute(&mut *conn)
                .await?;
                id
            }
        };
        sqlx::query(
            "INSERT INTO node_tag (tenant_id, node_id, tag_id, assigned_by) \
             VALUES ($1, $2, $3, $4) ON CONFLICT (node_id, tag_id) DO NOTHING",
        )
        .bind(tenant_id)
        .bind(target_node_id)
        .bind(tag_id)
        .bind(actor_id)
        .execute(&mut *conn)
        .await?;
    }
    if let Some(actor_id) = actor_id {
        let personal: Vec<Uuid> = sqlx::query_scalar(
            "SELECT nt.tag_id FROM node_tag nt \
             JOIN tag t ON t.id = nt.tag_id AND t.tenant_id = nt.tenant_id \
             WHERE nt.tenant_id = $1 AND nt.node_id = $2 \
               AND t.owner_user_id = $3 AND t.space_id IS NULL",
        )
        .bind(tenant_id)
        .bind(source_node_id)
        .bind(actor_id)
        .fetch_all(&mut *conn)
        .await?;
        for tag_id in personal {
            sqlx::query(
                "INSERT INTO node_tag (tenant_id, node_id, tag_id, assigned_by) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT (node_id, tag_id) DO NOTHING",
            )
            .bind(tenant_id)
            .bind(target_node_id)
            .bind(tag_id)
            .bind(actor_id)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}
