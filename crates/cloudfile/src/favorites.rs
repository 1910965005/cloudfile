//! Personal favorites over active file and folder nodes.

use chrono::{DateTime, Utc};
use sqlx::{AssertSqlSafe, FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    authz::{self, Permission},
};

#[derive(Debug)]
pub enum FavoriteError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
}

impl From<sqlx::Error> for FavoriteError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<authz::AuthzError> for FavoriteError {
    fn from(error: authz::AuthzError) -> Self {
        match error {
            authz::AuthzError::Database(error) => Self::Database(error),
            authz::AuthzError::Validation(message) => Self::Validation(message),
            authz::AuthzError::NotFound => Self::NotFound,
            authz::AuthzError::Forbidden => Self::Forbidden,
        }
    }
}

impl std::fmt::Display for FavoriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
        }
    }
}

impl std::error::Error for FavoriteError {}

#[derive(Debug, Clone, FromRow)]
pub struct FavoriteItem {
    pub kind: String,
    pub node_id: Uuid,
    pub name: String,
    pub space_id: Uuid,
    pub space_name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub favorited_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct FavoriteRow {
    kind: String,
    node_id: Uuid,
    name: String,
    space_id: Uuid,
    space_name: String,
    parent_id: Option<Uuid>,
    size_bytes: Option<i64>,
    content_type: Option<String>,
    favorited_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    total_count: i64,
}

#[derive(Debug, Clone)]
pub struct FavoritePage {
    pub total: i64,
    pub items: Vec<FavoriteItem>,
}

async fn active_actor_tenant(
    conn: &mut PgConnection,
    actor_id: Uuid,
) -> Result<Uuid, FavoriteError> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active'",
    )
    .bind(actor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(FavoriteError::Forbidden)
}

async fn ensure_favorite_eligible(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    node_id: Uuid,
) -> Result<(), FavoriteError> {
    let eligible: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE id = $1 AND tenant_id = $2 AND kind IN ('file', 'folder') \
           AND deleted_at IS NULL AND staging_job_id IS NULL)",
    )
    .bind(node_id)
    .bind(tenant_id)
    .fetch_one(&mut *conn)
    .await?;
    if !eligible {
        return Err(FavoriteError::NotFound);
    }
    Ok(())
}

/// Add a favorite for the actor. Idempotent when already favorited.
pub async fn set_favorite(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<(), FavoriteError> {
    let mut tx = pool.begin().await?;
    let access =
        authz::require_permission_conn(&mut tx, actor_id, node_id, Permission::Favorite).await?;
    ensure_favorite_eligible(&mut tx, access.tenant_id, node_id).await?;
    let inserted = sqlx::query(
        "INSERT INTO favorite (tenant_id, user_id, node_id) \
         VALUES ($1, $2, $3) ON CONFLICT (user_id, node_id) DO NOTHING",
    )
    .bind(access.tenant_id)
    .bind(actor_id)
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() > 0 {
        audit::record(
            &mut tx,
            &AuditEntry::new("favorite.added")
                .tenant(access.tenant_id)
                .actor(actor_id)
                .target(&access.kind, node_id),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Remove a favorite for the actor. Returns NotFound when it did not exist.
pub async fn remove_favorite(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<(), FavoriteError> {
    let mut tx = pool.begin().await?;
    let access =
        authz::require_permission_conn(&mut tx, actor_id, node_id, Permission::View).await?;
    ensure_favorite_eligible(&mut tx, access.tenant_id, node_id).await?;
    let deleted =
        sqlx::query("DELETE FROM favorite WHERE tenant_id = $1 AND user_id = $2 AND node_id = $3")
            .bind(access.tenant_id)
            .bind(actor_id)
            .bind(node_id)
            .execute(&mut *tx)
            .await?;
    if deleted.rows_affected() == 0 {
        return Err(FavoriteError::NotFound);
    }
    audit::record(
        &mut tx,
        &AuditEntry::new("favorite.removed")
            .tenant(access.tenant_id)
            .actor(actor_id)
            .target(&access.kind, node_id),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// List the actor's favorites among nodes they can currently view. Trashed or
/// inaccessible nodes stay hidden (rows survive restore) and are ordered by
/// most recently favorited.
pub async fn list_favorites(
    pool: &PgPool,
    actor_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<FavoritePage, FavoriteError> {
    let mut conn = pool.acquire().await?;
    let tenant_id = active_actor_tenant(&mut conn, actor_id).await?;
    let sql = format!(
        "{}, fav AS ( \
             SELECT f.node_id, f.created_at AS favorited_at \
             FROM favorite f \
             JOIN accessible n ON n.id = f.node_id AND n.tenant_id = f.tenant_id \
             WHERE f.tenant_id = $2 AND f.user_id = $1 \
               AND n.kind IN ('file', 'folder') AND n.staging_job_id IS NULL \
         ) \
         SELECT n.kind, n.id AS node_id, n.name, n.space_id, \
                s.name AS space_name, n.parent_id, n.size_bytes, n.content_type, \
                f.favorited_at, n.updated_at, count(*) OVER() AS total_count \
         FROM fav f \
         JOIN accessible n ON n.id = f.node_id \
         JOIN space s ON s.id = n.space_id AND s.tenant_id = n.tenant_id \
         ORDER BY f.favorited_at DESC, n.id DESC \
         LIMIT $3 OFFSET $4",
        authz::ACCESSIBLE_NODES_CTE
    );
    let rows = sqlx::query_as::<_, FavoriteRow>(AssertSqlSafe(sql))
        .bind(actor_id)
        .bind(tenant_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&mut *conn)
        .await?;
    let total = rows.first().map(|row| row.total_count).unwrap_or(0);
    let items = rows
        .into_iter()
        .map(|row| FavoriteItem {
            kind: row.kind,
            node_id: row.node_id,
            name: row.name,
            space_id: row.space_id,
            space_name: row.space_name,
            parent_id: row.parent_id,
            size_bytes: row.size_bytes,
            content_type: row.content_type,
            favorited_at: row.favorited_at,
            updated_at: row.updated_at,
        })
        .collect();
    Ok(FavoritePage { total, items })
}

/// Batch lookup used by list/detail/search aggregations to avoid N+1 queries.
pub async fn favorite_node_ids_conn(
    conn: &mut PgConnection,
    actor_id: Uuid,
    tenant_id: Uuid,
    node_ids: &[Uuid],
) -> Result<std::collections::HashSet<Uuid>, sqlx::Error> {
    if node_ids.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT node_id FROM favorite \
         WHERE tenant_id = $1 AND user_id = $2 AND node_id = ANY($3::uuid[])",
    )
    .bind(tenant_id)
    .bind(actor_id)
    .bind(node_ids)
    .fetch_all(&mut *conn)
    .await?;
    Ok(ids.into_iter().collect())
}
