//! Folder and file metadata with space and node-level authorization.
//!
//! Space roles provide a baseline permission. Explicit `grant` rows on a node
//! or its folder ancestors can add access for a user or a team. A resource is
//! only returned when the actor has at least `viewer` permission; mutations
//! require `editor` and share/member management requires `admin`.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    authz::{self, GrantEffect, Permission},
    preview::{self, PreviewError},
    quota,
    spaces::{self, SpaceRole},
    sync::{self, SyncError},
    task::{self, NewTask},
};

#[derive(Debug)]
pub enum MetadataError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
}

impl From<sqlx::Error> for MetadataError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<spaces::SpaceError> for MetadataError {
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

impl From<PreviewError> for MetadataError {
    fn from(error: PreviewError) -> Self {
        match error {
            PreviewError::Database(error) => Self::Database(error),
            PreviewError::Storage(_) => Self::Database(sqlx::Error::Protocol(
                "storage is not available in metadata transactions".to_owned(),
            )),
            PreviewError::Metadata(error) => error,
            PreviewError::Validation(message) => Self::Validation(message),
            PreviewError::NotFound => Self::NotFound,
            PreviewError::Unsupported => {
                Self::Validation("preview is not supported for this file".to_owned())
            }
            PreviewError::NotReady => Self::Conflict("preview is not ready".to_owned()),
        }
    }
}

impl From<SyncError> for MetadataError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Database(error) => Self::Database(error),
            SyncError::Metadata(error) => error,
            SyncError::Space(error) => match error {
                spaces::SpaceError::Database(error) => Self::Database(error),
                spaces::SpaceError::Validation(message) => Self::Validation(message),
                spaces::SpaceError::NotFound => Self::NotFound,
                spaces::SpaceError::Forbidden => Self::Forbidden,
                spaces::SpaceError::Conflict(message) => Self::Conflict(message),
            },
            SyncError::Validation(message) => Self::Validation(message),
            SyncError::InvalidCursor | SyncError::InvalidPageToken | SyncError::ResetRequired => {
                Self::Validation("sync protocol error inside metadata transaction".to_owned())
            }
        }
    }
}

impl std::fmt::Display for MetadataError {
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

impl std::error::Error for MetadataError {}

fn map_write_error(error: sqlx::Error) -> MetadataError {
    if let sqlx::Error::Database(database) = &error
        && database.code().as_deref() == Some("23505")
    {
        return MetadataError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        );
    }
    MetadataError::Database(error)
}

#[derive(Debug, Clone, FromRow)]
pub struct Folder {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct File {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl File {
    pub fn from_node(node: Node) -> Result<Self, MetadataError> {
        if node.kind != "file" {
            return Err(MetadataError::NotFound);
        }
        Ok(Self {
            id: node.id,
            tenant_id: node.tenant_id,
            space_id: node.space_id,
            parent_id: node.parent_id,
            name: node.name,
            size_bytes: node.size_bytes.unwrap_or(0),
            content_type: node.content_type,
            blob_id: node.blob_id,
            created_by: node.created_by,
            created_at: node.created_at,
            updated_at: node.updated_at,
        })
    }
}

impl Folder {
    pub fn from_node(node: Node) -> Result<Self, MetadataError> {
        if node.kind != "folder" {
            return Err(MetadataError::NotFound);
        }
        Ok(Self {
            id: node.id,
            tenant_id: node.tenant_id,
            space_id: node.space_id,
            parent_id: node.parent_id,
            name: node.name,
            created_by: node.created_by,
            created_at: node.created_at,
            updated_at: node.updated_at,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    File,
    Folder,
}

impl NodeKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "file" => Some(Self::File),
            "folder" => Some(Self::Folder),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
        }
    }
}

/// Unified canonical node row. `file` and `folder` are typed projections of
/// this single storage model used by legacy semantic endpoints.
#[derive(Debug, Clone, FromRow)]
pub struct Node {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub kind: String,
    pub name: String,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub current_version_id: Option<Uuid>,
    pub current_version_no: Option<i32>,
    pub staging_job_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
    pub deleted_by: Option<Uuid>,
    pub trash_batch: Option<Uuid>,
}

impl Node {
    pub fn kind(&self) -> Option<NodeKind> {
        NodeKind::parse(&self.kind)
    }
}

#[derive(Debug, Clone)]
pub enum DirectoryEntry {
    Folder(Folder),
    File(File),
}

impl DirectoryEntry {
    pub fn id(&self) -> Uuid {
        match self {
            Self::Folder(folder) => folder.id,
            Self::File(file) => file.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Folder(folder) => &folder.name,
            Self::File(file) => &file.name,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Folder(_) => "folder",
            Self::File(_) => "file",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRef {
    Folder(Uuid),
    File(Uuid),
}

impl NodeRef {
    pub fn id(self) -> Uuid {
        match self {
            Self::Folder(id) | Self::File(id) => id,
        }
    }

    pub fn kind(self) -> NodeKind {
        match self {
            Self::Folder(_) => NodeKind::Folder,
            Self::File(_) => NodeKind::File,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GranteeType {
    User,
    Team,
}

impl GranteeType {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Self::User),
            "team" => Some(Self::Team),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Team => "team",
        }
    }
}

pub(crate) fn validate_name(value: &str) -> Result<String, MetadataError> {
    if value.is_empty() {
        return Err(MetadataError::Validation(
            "name must not be empty".to_owned(),
        ));
    }
    if value.trim() != value {
        return Err(MetadataError::Validation(
            "name must not start or end with whitespace".to_owned(),
        ));
    }
    if value.chars().count() > 255 {
        return Err(MetadataError::Validation(
            "name must be at most 255 characters".to_owned(),
        ));
    }
    if value == "." || value == ".." {
        return Err(MetadataError::Validation(
            "'.' and '..' are not valid names".to_owned(),
        ));
    }
    if value
        .chars()
        .any(|ch| ch == '/' || ch == '\\' || ch == '\0' || ch.is_control())
    {
        return Err(MetadataError::Validation(
            "name must not contain '/', '\\\\', NUL or control characters".to_owned(),
        ));
    }
    Ok(value.to_owned())
}

fn validate_description(value: &str) -> Result<(), MetadataError> {
    if value.chars().count() > 500 {
        return Err(MetadataError::Validation(
            "description must be at most 500 characters".to_owned(),
        ));
    }
    Ok(())
}

async fn active_actor_tenant(
    conn: &mut PgConnection,
    actor_id: Uuid,
) -> Result<Uuid, MetadataError> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active'",
    )
    .bind(actor_id)
    .fetch_optional(conn)
    .await?
    .ok_or(MetadataError::Forbidden)
}

/// Lock the space row and authorize creating under the root (space
/// membership) or inside a folder (membership or an inherited node grant).
pub(crate) async fn lock_space_for_create(
    conn: &mut PgConnection,
    actor_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
) -> Result<Uuid, MetadataError> {
    let actor_tenant = active_actor_tenant(&mut *conn, actor_id).await?;
    let space_tenant =
        sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM space WHERE id = $1 FOR UPDATE")
            .bind(space_id)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or(MetadataError::NotFound)?;
    if space_tenant != actor_tenant {
        return Err(MetadataError::NotFound);
    }
    if let Some(parent_id) = parent_id {
        if !parent_exists(&mut *conn, actor_tenant, space_id, parent_id).await? {
            return Err(MetadataError::NotFound);
        }
        let role = effective_role_conn(&mut *conn, actor_id, NodeRef::Folder(parent_id)).await?;
        if role < SpaceRole::Editor {
            return Err(MetadataError::Forbidden);
        }
    } else {
        let role = spaces::space_role_for_user(&mut *conn, space_id, actor_id)
            .await?
            .ok_or(MetadataError::NotFound)?;
        if role < SpaceRole::Editor {
            return Err(MetadataError::Forbidden);
        }
    }
    Ok(actor_tenant)
}

async fn require_space_role(
    conn: &mut PgConnection,
    actor_id: Uuid,
    space_id: Uuid,
    required: SpaceRole,
) -> Result<(Uuid, SpaceRole), MetadataError> {
    let actor_tenant = active_actor_tenant(&mut *conn, actor_id).await?;
    let space_tenant = sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM space WHERE id = $1")
        .bind(space_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(MetadataError::NotFound)?;
    if space_tenant != actor_tenant {
        return Err(MetadataError::NotFound);
    }
    let role = spaces::space_role_for_user(&mut *conn, space_id, actor_id)
        .await?
        .ok_or(MetadataError::NotFound)?;
    if role < required {
        return Err(MetadataError::Forbidden);
    }
    Ok((space_tenant, role))
}

async fn parent_exists(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    parent_id: Uuid,
) -> Result<bool, MetadataError> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM node \
         WHERE id = $1 AND tenant_id = $2 AND space_id = $3 AND kind = 'folder' \
           AND deleted_at IS NULL AND staging_job_id IS NULL)",
    )
    .bind(parent_id)
    .bind(tenant_id)
    .bind(space_id)
    .fetch_one(conn)
    .await?)
}

/// Check unified node name collisions within the same parent.
pub(crate) async fn name_taken(
    conn: &mut PgConnection,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    exclude_id: Option<Uuid>,
) -> Result<bool, MetadataError> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS( \
             SELECT 1 FROM node \
             WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2::uuid \
               AND lower(name) = lower($3) AND deleted_at IS NULL \
               AND ($4::uuid IS NULL OR id <> $4) \
         )",
    )
    .bind(space_id)
    .bind(parent_id)
    .bind(name)
    .bind(exclude_id)
    .fetch_one(conn)
    .await?)
}

async fn folder_ancestor_ids(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    space_id: Uuid,
    start_id: Option<Uuid>,
) -> Result<Vec<Uuid>, MetadataError> {
    let Some(start_id) = start_id else {
        return Ok(Vec::new());
    };
    let ids = sqlx::query_scalar::<_, Uuid>(
        "WITH RECURSIVE ancestors AS ( \
             SELECT id, parent_id FROM node \
             WHERE id = $3 AND tenant_id = $1 AND space_id = $2 AND kind = 'folder' \
               AND deleted_at IS NULL AND staging_job_id IS NULL \
             UNION ALL \
             SELECT f.id, f.parent_id FROM node f \
             JOIN ancestors a ON f.id = a.parent_id \
             WHERE f.kind = 'folder' AND f.deleted_at IS NULL AND f.staging_job_id IS NULL \
         ) \
         SELECT id FROM ancestors",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(start_id)
    .fetch_all(conn)
    .await?;
    Ok(ids)
}

async fn node_scope(conn: &mut PgConnection, node: NodeRef) -> Result<(Uuid, Uuid), MetadataError> {
    let row = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT tenant_id, space_id FROM node \
         WHERE id = $1 AND kind = $2 AND deleted_at IS NULL",
    )
    .bind(node.id())
    .bind(node.kind().as_str())
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(MetadataError::NotFound)?;
    Ok(row)
}

async fn effective_role_conn(
    conn: &mut PgConnection,
    actor_id: Uuid,
    node: NodeRef,
) -> Result<SpaceRole, MetadataError> {
    let access = authz::effective_access_conn(&mut *conn, actor_id, node.id()).await?;
    if access.kind != node.kind().as_str() {
        return Err(MetadataError::NotFound);
    }
    access.effective_role.ok_or(MetadataError::Forbidden)
}

/// Evaluate the actor's unified effective access, including allow/deny grants,
/// expiration and the source of the effective permission.
pub async fn effective_access(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<authz::EffectiveAccess, MetadataError> {
    Ok(authz::effective_access(pool, actor_id, node_id).await?)
}

/// Resolve a canonical node ID to its typed reference for domain APIs that
/// still use semantic file/folder helpers.
pub async fn resolve_node_ref(pool: &PgPool, node_id: Uuid) -> Result<NodeRef, MetadataError> {
    let kind: Option<String> =
        sqlx::query_scalar("SELECT kind FROM node WHERE id = $1 AND deleted_at IS NULL")
            .bind(node_id)
            .fetch_optional(pool)
            .await?;
    match kind.as_deref().and_then(NodeKind::parse) {
        Some(NodeKind::File) => Ok(NodeRef::File(node_id)),
        Some(NodeKind::Folder) => Ok(NodeRef::Folder(node_id)),
        None => Err(MetadataError::NotFound),
    }
}

/// Return the effective permission on a folder or file, using space
/// membership and inherited user/team grants.
pub async fn effective_role(
    pool: &PgPool,
    actor_id: Uuid,
    node: NodeRef,
) -> Result<SpaceRole, MetadataError> {
    let mut conn = pool.acquire().await?;
    effective_role_conn(&mut conn, actor_id, node).await
}

async fn lock_node_space(
    conn: &mut PgConnection,
    actor_id: Uuid,
    node: NodeRef,
) -> Result<(Uuid, Uuid, SpaceRole), MetadataError> {
    let (tenant_id, space_id) = node_scope(&mut *conn, node).await?;
    let actor_tenant = active_actor_tenant(&mut *conn, actor_id).await?;
    if tenant_id != actor_tenant {
        return Err(MetadataError::NotFound);
    }
    let locked_tenant =
        sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM space WHERE id = $1 FOR UPDATE")
            .bind(space_id)
            .fetch_one(&mut *conn)
            .await?;
    if locked_tenant != actor_tenant {
        return Err(MetadataError::NotFound);
    }
    let role = effective_role_conn(&mut *conn, actor_id, node).await?;
    Ok((tenant_id, space_id, role))
}

async fn list_children_conn(
    conn: &mut PgConnection,
    space_id: Uuid,
    parent_id: Option<Uuid>,
) -> Result<Vec<DirectoryEntry>, MetadataError> {
    let folders = sqlx::query_as::<_, Folder>(
        "SELECT id, tenant_id, space_id, parent_id, name, created_by, created_at, updated_at \
         FROM node \
         WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2::uuid AND kind = 'folder' \
           AND deleted_at IS NULL AND staging_job_id IS NULL \
         ORDER BY lower(name), id",
    )
    .bind(space_id)
    .bind(parent_id)
    .fetch_all(&mut *conn)
    .await?;
    let files = sqlx::query_as::<_, File>(
        "SELECT id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                content_type, blob_id, created_by, created_at, updated_at \
         FROM node \
         WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2::uuid AND kind = 'file' \
           AND deleted_at IS NULL \
         ORDER BY lower(name), id",
    )
    .bind(space_id)
    .bind(parent_id)
    .fetch_all(&mut *conn)
    .await?;

    let mut entries: Vec<DirectoryEntry> = folders
        .into_iter()
        .map(DirectoryEntry::Folder)
        .chain(files.into_iter().map(DirectoryEntry::File))
        .collect();
    entries.sort_by(|left, right| {
        left.name()
            .to_lowercase()
            .cmp(&right.name().to_lowercase())
            .then_with(|| left.kind().cmp(right.kind()))
            .then_with(|| left.id().cmp(&right.id()))
    });
    Ok(entries)
}

/// Create a folder in a space root or under an existing folder.
pub async fn create_folder(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> Result<Folder, MetadataError> {
    let name = validate_name(name)?;
    let mut tx = pool.begin().await?;
    let tenant_id = lock_space_for_create(&mut tx, actor_id, space_id, parent_id).await?;
    if name_taken(&mut tx, space_id, parent_id, &name, None).await? {
        return Err(MetadataError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }

    let folder_id = Uuid::now_v7();
    let folder = sqlx::query_as::<_, Folder>(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, created_by) \
         VALUES ($1, $2, $3, $4, 'folder', $5, $6) \
         RETURNING id, tenant_id, space_id, parent_id, name, created_by, \
                   created_at, updated_at",
    )
    .bind(folder_id)
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(&name)
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;

    sync::append_folder_upsert(&mut tx, tenant_id, &folder).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("folder.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("folder", folder_id)
            .metadata(json!({ "spaceId": space_id, "parentId": parent_id, "name": name })),
    )
    .await?;
    tx.commit().await?;
    Ok(folder)
}

/// List the root or a folder's entries using space membership only.
pub async fn list_space_entries(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
) -> Result<Vec<DirectoryEntry>, MetadataError> {
    let mut conn = pool.acquire().await?;
    let (tenant_id, _) =
        require_space_role(&mut conn, actor_id, space_id, SpaceRole::Viewer).await?;
    if let Some(parent_id) = parent_id
        && !parent_exists(&mut conn, tenant_id, space_id, parent_id).await?
    {
        return Err(MetadataError::NotFound);
    }
    list_children_conn(&mut conn, space_id, parent_id).await
}

/// List a folder's entries, including when access comes from an inherited or
/// explicit node grant rather than space membership.
pub async fn list_folder_entries(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<Vec<DirectoryEntry>, MetadataError> {
    let mut conn = pool.acquire().await?;
    let role = effective_role_conn(&mut conn, actor_id, NodeRef::Folder(folder_id)).await?;
    if role < SpaceRole::Viewer {
        return Err(MetadataError::Forbidden);
    }
    let (_, space_id) = node_scope(&mut conn, NodeRef::Folder(folder_id)).await?;
    list_children_conn(&mut conn, space_id, Some(folder_id)).await
}

pub async fn get_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<Folder, MetadataError> {
    let mut conn = pool.acquire().await?;
    let role = effective_role_conn(&mut conn, actor_id, NodeRef::Folder(folder_id)).await?;
    if role < SpaceRole::Viewer {
        return Err(MetadataError::Forbidden);
    }
    fetch_folder_conn(&mut conn, folder_id).await
}

async fn fetch_folder_conn(
    conn: &mut PgConnection,
    folder_id: Uuid,
) -> Result<Folder, MetadataError> {
    sqlx::query_as::<_, Folder>(
        "SELECT id, tenant_id, space_id, parent_id, name, created_by, created_at, updated_at \
         FROM node WHERE id = $1 AND kind = 'folder' AND deleted_at IS NULL \
           AND staging_job_id IS NULL",
    )
    .bind(folder_id)
    .fetch_optional(conn)
    .await?
    .ok_or(MetadataError::NotFound)
}

pub async fn rename_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
    new_name: &str,
) -> Result<Folder, MetadataError> {
    let new_name = validate_name(new_name)?;
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id, role) =
        lock_node_space(&mut tx, actor_id, NodeRef::Folder(folder_id)).await?;
    if role < SpaceRole::Editor {
        return Err(MetadataError::Forbidden);
    }
    let current = fetch_folder_conn(&mut tx, folder_id).await?;
    if name_taken(
        &mut tx,
        space_id,
        current.parent_id,
        &new_name,
        Some(folder_id),
    )
    .await?
    {
        return Err(MetadataError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }

    let folder = sqlx::query_as::<_, Folder>(
        "UPDATE node SET name = $2, updated_at = now() \
         WHERE id = $1 AND kind = 'folder' \
         RETURNING id, tenant_id, space_id, parent_id, name, created_by, \
                   created_at, updated_at",
    )
    .bind(folder_id)
    .bind(&new_name)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;
    sync::append_folder_upsert(&mut tx, tenant_id, &folder).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("folder.renamed")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("folder", folder_id)
            .metadata(json!({ "from": current.name, "to": new_name })),
    )
    .await?;
    tx.commit().await?;
    Ok(folder)
}

/// Move a folder within its current space, rejecting cycles and collisions.
pub async fn move_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
    new_parent_id: Option<Uuid>,
) -> Result<Folder, MetadataError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id, role) =
        lock_node_space(&mut tx, actor_id, NodeRef::Folder(folder_id)).await?;
    if role < SpaceRole::Editor {
        return Err(MetadataError::Forbidden);
    }
    let current = fetch_folder_conn(&mut tx, folder_id).await?;
    if new_parent_id == Some(folder_id) {
        return Err(MetadataError::Validation(
            "a folder cannot be moved into itself".to_owned(),
        ));
    }
    if let Some(parent_id) = new_parent_id {
        if !parent_exists(&mut tx, tenant_id, space_id, parent_id).await? {
            return Err(MetadataError::NotFound);
        }
        let ancestors = folder_ancestor_ids(&mut tx, tenant_id, space_id, Some(parent_id)).await?;
        if ancestors.contains(&folder_id) {
            return Err(MetadataError::Validation(
                "a folder cannot be moved into its descendant".to_owned(),
            ));
        }
    }
    if new_parent_id == current.parent_id {
        return Ok(current);
    }
    if name_taken(
        &mut tx,
        space_id,
        new_parent_id,
        &current.name,
        Some(folder_id),
    )
    .await?
    {
        return Err(MetadataError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }

    let folder = sqlx::query_as::<_, Folder>(
        "UPDATE node SET parent_id = $2, updated_at = now() \
         WHERE id = $1 AND kind = 'folder' \
         RETURNING id, tenant_id, space_id, parent_id, name, created_by, \
                   created_at, updated_at",
    )
    .bind(folder_id)
    .bind(new_parent_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;
    sync::append_folder_upsert(&mut tx, tenant_id, &folder).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("folder.moved")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("folder", folder_id)
            .metadata(json!({
                "fromParentId": current.parent_id,
                "toParentId": new_parent_id,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(folder)
}

/// Soft-delete an empty folder.
pub async fn delete_folder(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<(), MetadataError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id, role) =
        lock_node_space(&mut tx, actor_id, NodeRef::Folder(folder_id)).await?;
    if role < SpaceRole::Editor {
        return Err(MetadataError::Forbidden);
    }
    let _ = fetch_folder_conn(&mut tx, folder_id).await?;
    let has_children = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM node \
                       WHERE space_id = $1 AND parent_id = $2 AND deleted_at IS NULL)",
    )
    .bind(space_id)
    .bind(folder_id)
    .fetch_one(&mut *tx)
    .await?;
    if has_children {
        return Err(MetadataError::Conflict(
            "folder is not empty; move or delete its contents first".to_owned(),
        ));
    }

    sqlx::query(
        "UPDATE node SET deleted_at = now(), updated_at = now() WHERE id = $1 AND kind = 'folder'",
    )
    .bind(folder_id)
    .execute(&mut *tx)
    .await?;
    sync::append_folder_delete(&mut tx, tenant_id, space_id, folder_id).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("folder.deleted")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("folder", folder_id),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Register a logical file. A non-zero file must reference a committed blob
/// from the same tenant with a matching size; the upload pipeline uses the
/// transaction-friendly helper below at commit time.
#[allow(clippy::too_many_arguments)]
pub async fn create_file(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    content_type: Option<&str>,
    size_bytes: i64,
    blob_id: Option<Uuid>,
) -> Result<File, MetadataError> {
    let mut tx = pool.begin().await?;
    let file = create_file_in_transaction(
        &mut tx,
        actor_id,
        space_id,
        parent_id,
        name,
        content_type,
        size_bytes,
        blob_id,
    )
    .await?;
    tx.commit().await?;
    Ok(file)
}

/// Create logical file metadata using an existing connection/transaction.
/// Authorization, blob ownership, name collisions and audit are all checked
/// against the caller's transaction.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn create_file_in_transaction(
    conn: &mut PgConnection,
    actor_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    content_type: Option<&str>,
    size_bytes: i64,
    blob_id: Option<Uuid>,
) -> Result<File, MetadataError> {
    let name = validate_name(name)?;
    if size_bytes < 0 {
        return Err(MetadataError::Validation(
            "file size must not be negative".to_owned(),
        ));
    }
    if let Some(content_type) = content_type
        && (content_type.trim().is_empty() || content_type.chars().count() > 255)
    {
        return Err(MetadataError::Validation(
            "content type must be 1-255 characters".to_owned(),
        ));
    }
    if blob_id.is_none() && size_bytes > 0 {
        return Err(MetadataError::Validation(
            "a non-empty file must reference a committed blob".to_owned(),
        ));
    }

    let tenant_id = lock_space_for_create(conn, actor_id, space_id, parent_id).await?;
    if let Some(blob_id) = blob_id {
        let blob = sqlx::query_as::<_, (Uuid, i64, String, Option<Uuid>)>(
            "SELECT tenant_id, size_bytes, status, created_by FROM blob WHERE id = $1",
        )
        .bind(blob_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(MetadataError::NotFound)?;
        // A blob can only be attached by its uploading actor in the same
        // tenant; hidden as not-found so foreign IDs are not disclosed.
        if blob.0 != tenant_id || blob.3 != Some(actor_id) {
            return Err(MetadataError::NotFound);
        }
        if blob.2 != "committed" || blob.1 != size_bytes {
            return Err(MetadataError::Validation(
                "blob must be committed and match the declared size".to_owned(),
            ));
        }
    }
    if name_taken(conn, space_id, parent_id, &name, None).await? {
        return Err(MetadataError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }

    let file_id = Uuid::now_v7();
    let file = sqlx::query_as::<_, File>(
        "INSERT INTO node \
         (id, tenant_id, space_id, parent_id, kind, name, size_bytes, content_type, blob_id, created_by) \
         VALUES ($1, $2, $3, $4, 'file', $5, $6, $7, $8, $9) \
         RETURNING id, tenant_id, space_id, parent_id, name, size_bytes, content_type, \
                   blob_id, created_by, created_at, updated_at",
    )
    .bind(file_id)
    .bind(tenant_id)
    .bind(space_id)
    .bind(parent_id)
    .bind(&name)
    .bind(size_bytes)
    .bind(content_type)
    .bind(blob_id)
    .bind(actor_id)
    .fetch_one(&mut *conn)
    .await
    .map_err(map_write_error)?;

    let checksum: Option<(Option<String>, Option<String>)> = match file.blob_id {
        Some(blob_id) => {
            sqlx::query_as(
                "SELECT checksum_algorithm, checksum_value FROM blob \
                 WHERE id = $1 AND tenant_id = $2",
            )
            .bind(blob_id)
            .bind(tenant_id)
            .fetch_optional(&mut *conn)
            .await?
        }
        None => None,
    };
    let (checksum_algorithm, checksum_value) = checksum.unwrap_or((None, None));
    let version_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO file_version \
         (id, tenant_id, node_id, version_no, blob_id, size_bytes, content_type, \
          checksum_algorithm, checksum_value, created_by, created_at, source) \
         VALUES ($1, $2, $3, 1, $4, $5, $6, $7, $8, $9, $10, 'upload')",
    )
    .bind(version_id)
    .bind(tenant_id)
    .bind(file_id)
    .bind(file.blob_id)
    .bind(file.size_bytes)
    .bind(file.content_type.as_deref())
    .bind(checksum_algorithm.as_deref())
    .bind(checksum_value.as_deref())
    .bind(actor_id)
    .bind(file.created_at)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE node SET current_version_id = $2, current_version_no = 1 \
         WHERE id = $1 AND kind = 'file'",
    )
    .bind(file_id)
    .bind(version_id)
    .execute(&mut *conn)
    .await?;

    sync::append_file_upsert(conn, tenant_id, &file).await?;
    audit::record(
        &mut *conn,
        &AuditEntry::new("file.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file", file_id)
            .metadata(json!({
                "spaceId": space_id,
                "parentId": parent_id,
                "name": name,
                "sizeBytes": size_bytes,
            })),
    )
    .await?;
    Ok(file)
}

async fn fetch_file_conn(conn: &mut PgConnection, file_id: Uuid) -> Result<File, MetadataError> {
    sqlx::query_as::<_, File>(
        "SELECT id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                content_type, blob_id, created_by, created_at, updated_at \
         FROM node WHERE id = $1 AND kind = 'file' AND deleted_at IS NULL",
    )
    .bind(file_id)
    .fetch_optional(conn)
    .await?
    .ok_or(MetadataError::NotFound)
}

pub async fn get_file(pool: &PgPool, actor_id: Uuid, file_id: Uuid) -> Result<File, MetadataError> {
    let mut conn = pool.acquire().await?;
    let role = effective_role_conn(&mut conn, actor_id, NodeRef::File(file_id)).await?;
    if role < SpaceRole::Viewer {
        return Err(MetadataError::Forbidden);
    }
    fetch_file_conn(&mut conn, file_id).await
}

pub async fn rename_file(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    new_name: &str,
) -> Result<File, MetadataError> {
    let new_name = validate_name(new_name)?;
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id, role) =
        lock_node_space(&mut tx, actor_id, NodeRef::File(file_id)).await?;
    if role < SpaceRole::Editor {
        return Err(MetadataError::Forbidden);
    }
    let current = fetch_file_conn(&mut tx, file_id).await?;
    if name_taken(
        &mut tx,
        space_id,
        current.parent_id,
        &new_name,
        Some(file_id),
    )
    .await?
    {
        return Err(MetadataError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }
    let file = sqlx::query_as::<_, File>(
        "UPDATE node SET name = $2, updated_at = now() WHERE id = $1 AND kind = 'file' \
         RETURNING id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                   content_type, blob_id, created_by, created_at, updated_at",
    )
    .bind(file_id)
    .bind(&new_name)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;
    sync::append_file_upsert(&mut tx, tenant_id, &file).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("file.renamed")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file", file_id)
            .metadata(json!({ "from": current.name, "to": new_name })),
    )
    .await?;
    tx.commit().await?;
    Ok(file)
}

pub async fn move_file(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
    new_parent_id: Option<Uuid>,
) -> Result<File, MetadataError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, space_id, role) =
        lock_node_space(&mut tx, actor_id, NodeRef::File(file_id)).await?;
    if role < SpaceRole::Editor {
        return Err(MetadataError::Forbidden);
    }
    let current = fetch_file_conn(&mut tx, file_id).await?;
    if let Some(parent_id) = new_parent_id
        && !parent_exists(&mut tx, tenant_id, space_id, parent_id).await?
    {
        return Err(MetadataError::NotFound);
    }
    if new_parent_id == current.parent_id {
        return Ok(current);
    }
    if name_taken(
        &mut tx,
        space_id,
        new_parent_id,
        &current.name,
        Some(file_id),
    )
    .await?
    {
        return Err(MetadataError::Conflict(
            "a folder or file with that name already exists here".to_owned(),
        ));
    }
    let file = sqlx::query_as::<_, File>(
        "UPDATE node SET parent_id = $2, updated_at = now() WHERE id = $1 AND kind = 'file' \
         RETURNING id, tenant_id, space_id, parent_id, name, COALESCE(size_bytes, 0) AS size_bytes, \
                   content_type, blob_id, created_by, created_at, updated_at",
    )
    .bind(file_id)
    .bind(new_parent_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_write_error)?;
    sync::append_file_upsert(&mut tx, tenant_id, &file).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("file.moved")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file", file_id)
            .metadata(json!({
                "fromParentId": current.parent_id,
                "toParentId": new_parent_id,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(file)
}

pub async fn delete_file(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
) -> Result<(), MetadataError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, _, role) = lock_node_space(&mut tx, actor_id, NodeRef::File(file_id)).await?;
    if role < SpaceRole::Editor {
        return Err(MetadataError::Forbidden);
    }
    let file = fetch_file_conn(&mut tx, file_id).await?;
    sqlx::query(
        "UPDATE node SET deleted_at = now(), updated_at = now() WHERE id = $1 AND kind = 'file'",
    )
    .bind(file_id)
    .execute(&mut *tx)
    .await?;
    sync::append_file_delete(&mut tx, tenant_id, file.space_id, file_id).await?;
    quota::release_file_quota(&mut tx, tenant_id, file.space_id, file.size_bytes).await?;
    if let Some(blob_id) = file.blob_id {
        let still_referenced = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS( \
                 SELECT 1 FROM node \
                 WHERE tenant_id = $1 AND kind = 'file' AND blob_id = $2 AND deleted_at IS NULL \
             )",
        )
        .bind(tenant_id)
        .bind(blob_id)
        .fetch_one(&mut *tx)
        .await?;
        if !still_referenced {
            let blob = sqlx::query_as::<_, (String, String, String)>(
                "SELECT bucket, object_key, status FROM blob \
                 WHERE id = $1 AND tenant_id = $2 FOR UPDATE",
            )
            .bind(blob_id)
            .bind(tenant_id)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((bucket, object_key, status)) = blob
                && status == "committed"
            {
                sqlx::query("UPDATE blob SET status = 'deleted', updated_at = now() WHERE id = $1")
                    .bind(blob_id)
                    .execute(&mut *tx)
                    .await?;
                task::enqueue(
                    &mut *tx,
                    NewTask::new(
                        "file.cleanup",
                        json!({
                            "bucket": bucket,
                            "objectKey": object_key,
                            "blobId": blob_id,
                            "fileId": file_id,
                        }),
                    )
                    .queue("cleanup")
                    .reference("blob", blob_id)
                    .idempotency_key(format!("file.cleanup.{blob_id}")),
                )
                .await?;
                preview::mark_blob_previews_stale(&mut tx, tenant_id, blob_id).await?;
            }
        }
    }
    audit::record(
        &mut tx,
        &AuditEntry::new("file.deleted")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("file", file_id),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Grant (or replace) viewer/editor/admin access to a node using default
/// allow semantics without expiry.
pub async fn set_grant(
    pool: &PgPool,
    actor_id: Uuid,
    node: NodeRef,
    grantee_type: GranteeType,
    grantee_id: Uuid,
    permission: SpaceRole,
) -> Result<(), MetadataError> {
    set_grant_with_options(
        pool,
        actor_id,
        node,
        grantee_type,
        grantee_id,
        permission,
        GrantEffect::Allow,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn set_grant_with_options(
    pool: &PgPool,
    actor_id: Uuid,
    node: NodeRef,
    grantee_type: GranteeType,
    grantee_id: Uuid,
    permission: SpaceRole,
    effect: GrantEffect,
    expires_at: Option<DateTime<Utc>>,
) -> Result<(), MetadataError> {
    validate_grant_options(permission, expires_at)?;
    let mut tx = pool.begin().await?;
    let access =
        authz::require_permission_conn(&mut tx, actor_id, node.id(), Permission::ManageGrants)
            .await?;
    if access.kind != node.kind().as_str() {
        return Err(MetadataError::NotFound);
    }
    ensure_grantee_conn(&mut tx, access.tenant_id, grantee_type, grantee_id).await?;
    upsert_grant_conn(
        &mut tx,
        actor_id,
        access.tenant_id,
        node.id(),
        grantee_type,
        grantee_id,
        permission,
        effect,
        expires_at,
    )
    .await?;
    sync::notify_access_changed(&mut tx).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("grant.set")
            .tenant(access.tenant_id)
            .actor(actor_id)
            .target(&access.kind, node.id())
            .metadata(json!({
                "granteeType": grantee_type.as_str(),
                "granteeId": grantee_id,
                "permission": permission.as_str(),
                "effect": effect.as_str(),
                "expiresAt": expires_at,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

fn validate_grant_options(
    permission: SpaceRole,
    expires_at: Option<DateTime<Utc>>,
) -> Result<(), MetadataError> {
    if permission == SpaceRole::Owner {
        return Err(MetadataError::Validation(
            "node grants support viewer, editor or admin, not owner".to_owned(),
        ));
    }
    if permission < SpaceRole::Viewer {
        return Err(MetadataError::Validation(
            "invalid grant permission".to_owned(),
        ));
    }
    if let Some(expires_at) = expires_at
        && expires_at <= Utc::now()
    {
        return Err(MetadataError::Validation(
            "expiresAt must be in the future".to_owned(),
        ));
    }
    Ok(())
}

async fn ensure_grantee_conn(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    grantee_type: GranteeType,
    grantee_id: Uuid,
) -> Result<(), MetadataError> {
    let grantee_exists = match grantee_type {
        GranteeType::User => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM app_user \
             WHERE id = $1 AND tenant_id = $2 AND status = 'active')",
            )
            .bind(grantee_id)
            .bind(tenant_id)
            .fetch_one(&mut *conn)
            .await?
        }
        GranteeType::Team => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM team WHERE id = $1 AND tenant_id = $2)",
            )
            .bind(grantee_id)
            .bind(tenant_id)
            .fetch_one(&mut *conn)
            .await?
        }
    };
    if !grantee_exists {
        return Err(MetadataError::NotFound);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn upsert_grant_conn(
    conn: &mut PgConnection,
    actor_id: Uuid,
    tenant_id: Uuid,
    node_id: Uuid,
    grantee_type: GranteeType,
    grantee_id: Uuid,
    permission: SpaceRole,
    effect: GrantEffect,
    expires_at: Option<DateTime<Utc>>,
) -> Result<(), MetadataError> {
    sqlx::query(
        "INSERT INTO node_grant \
         (id, tenant_id, node_id, grantee_type, grantee_id, permission, effect, \
          expires_at, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (node_id, grantee_type, grantee_id) \
         DO UPDATE SET permission = EXCLUDED.permission, effect = EXCLUDED.effect, \
                       expires_at = EXCLUDED.expires_at, updated_at = now()",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(node_id)
    .bind(grantee_type.as_str())
    .bind(grantee_id)
    .bind(permission.as_str())
    .bind(effect.as_str())
    .bind(expires_at)
    .bind(actor_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BulkGrantEntry {
    pub node_id: Uuid,
    pub grantee_type: GranteeType,
    pub grantee_id: Uuid,
    pub permission: SpaceRole,
    pub effect: GrantEffect,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct BulkGrantRemoval {
    pub node_id: Uuid,
    pub grantee_type: GranteeType,
    pub grantee_id: Uuid,
}

/// Atomically apply up to 200 grants; any failure rolls back the whole batch.
pub async fn bulk_set_grants(
    pool: &PgPool,
    actor_id: Uuid,
    entries: &[BulkGrantEntry],
) -> Result<(), MetadataError> {
    if entries.is_empty() || entries.len() > 200 {
        return Err(MetadataError::Validation(
            "bulk grants require between 1 and 200 entries".to_owned(),
        ));
    }
    for entry in entries {
        validate_grant_options(entry.permission, entry.expires_at)?;
    }
    let mut tx = pool.begin().await?;
    for entry in entries {
        let access = authz::require_permission_conn(
            &mut tx,
            actor_id,
            entry.node_id,
            Permission::ManageGrants,
        )
        .await?;
        ensure_grantee_conn(
            &mut tx,
            access.tenant_id,
            entry.grantee_type,
            entry.grantee_id,
        )
        .await?;
        upsert_grant_conn(
            &mut tx,
            actor_id,
            access.tenant_id,
            entry.node_id,
            entry.grantee_type,
            entry.grantee_id,
            entry.permission,
            entry.effect,
            entry.expires_at,
        )
        .await?;
        audit::record(
            &mut tx,
            &AuditEntry::new("grant.set")
                .tenant(access.tenant_id)
                .actor(actor_id)
                .target(&access.kind, entry.node_id)
                .metadata(json!({
                    "granteeType": entry.grantee_type.as_str(),
                    "granteeId": entry.grantee_id,
                    "permission": entry.permission.as_str(),
                    "effect": entry.effect.as_str(),
                    "expiresAt": entry.expires_at,
                    "bulk": true,
                })),
        )
        .await?;
    }
    sync::notify_access_changed(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Atomically remove up to 200 grants; a missing grant fails the whole batch.
pub async fn bulk_remove_grants(
    pool: &PgPool,
    actor_id: Uuid,
    entries: &[BulkGrantRemoval],
) -> Result<(), MetadataError> {
    if entries.is_empty() || entries.len() > 200 {
        return Err(MetadataError::Validation(
            "bulk grant removals require between 1 and 200 entries".to_owned(),
        ));
    }
    let mut tx = pool.begin().await?;
    for entry in entries {
        let access = authz::require_permission_conn(
            &mut tx,
            actor_id,
            entry.node_id,
            Permission::ManageGrants,
        )
        .await?;
        let result = sqlx::query(
            "DELETE FROM node_grant \
             WHERE tenant_id = $1 AND node_id = $2 AND grantee_type = $3 AND grantee_id = $4",
        )
        .bind(access.tenant_id)
        .bind(entry.node_id)
        .bind(entry.grantee_type.as_str())
        .bind(entry.grantee_id)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(MetadataError::NotFound);
        }
        audit::record(
            &mut tx,
            &AuditEntry::new("grant.removed")
                .tenant(access.tenant_id)
                .actor(actor_id)
                .target(&access.kind, entry.node_id)
                .metadata(json!({
                    "granteeType": entry.grantee_type.as_str(),
                    "granteeId": entry.grantee_id,
                    "bulk": true,
                })),
        )
        .await?;
    }
    sync::notify_access_changed(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Remove an explicit grant.
pub async fn remove_grant(
    pool: &PgPool,
    actor_id: Uuid,
    node: NodeRef,
    grantee_type: GranteeType,
    grantee_id: Uuid,
) -> Result<(), MetadataError> {
    let mut tx = pool.begin().await?;
    let (tenant_id, _, role) = lock_node_space(&mut tx, actor_id, node).await?;
    if role < SpaceRole::Admin {
        return Err(MetadataError::Forbidden);
    }
    let node_type = node.kind().as_str();
    let node_id = node.id();
    let result = sqlx::query(
        "DELETE FROM node_grant \
         WHERE node_id = $1 \
           AND grantee_type = $2 AND grantee_id = $3 AND tenant_id = $4",
    )
    .bind(node_id)
    .bind(grantee_type.as_str())
    .bind(grantee_id)
    .bind(tenant_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        return Err(MetadataError::NotFound);
    }
    sync::notify_access_changed(&mut tx).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("grant.removed")
            .tenant(tenant_id)
            .actor(actor_id)
            .target(node_type, node_id)
            .metadata(json!({
                "granteeType": grantee_type.as_str(),
                "granteeId": grantee_id,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Validate a folder description before exposing it to callers that will
/// later add folder descriptions; kept here so validation stays consistent.
pub fn validate_folder_description(description: &str) -> Result<(), MetadataError> {
    validate_description(description)
}

/// Return the accessible folder path from the highest visible/shared root to
/// the requested folder. For space members this reaches the space root; for a
/// node grant it stops at the granted folder (the shared boundary) without
/// disclosing inaccessible ancestors.
pub async fn folder_path(
    pool: &PgPool,
    actor_id: Uuid,
    folder_id: Uuid,
) -> Result<Vec<Folder>, MetadataError> {
    let mut conn = pool.acquire().await?;
    let mut chain = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut current = Some(folder_id);
    let mut first = true;
    while let Some(id) = current {
        if !seen.insert(id) || chain.len() >= 128 {
            break;
        }
        match effective_role_conn(&mut conn, actor_id, NodeRef::Folder(id)).await {
            Ok(role) if role >= SpaceRole::Viewer => {
                let folder = fetch_folder_conn(&mut conn, id).await?;
                current = folder.parent_id;
                chain.push(folder);
            }
            Ok(_) | Err(MetadataError::NotFound) | Err(MetadataError::Forbidden) if !first => {
                break;
            }
            Ok(_) => return Err(MetadataError::Forbidden),
            Err(error) => return Err(error),
        }
        first = false;
    }
    if chain.is_empty() {
        return Err(MetadataError::NotFound);
    }
    chain.reverse();
    Ok(chain)
}

/// Resolve a slash-separated folder path under a space root for quick
/// directory navigation. Empty segments and `.`/`..` are rejected; names are
/// matched exactly against active, non-staging folders.
pub async fn resolve_folder_path(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    raw_path: &str,
) -> Result<Folder, MetadataError> {
    let mut conn = pool.acquire().await?;
    let (tenant_id, _) =
        require_space_role(&mut conn, actor_id, space_id, SpaceRole::Viewer).await?;
    let segments: Vec<&str> = raw_path
        .trim()
        .trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.is_empty() {
        return Err(MetadataError::Validation(
            "path must reference a folder".to_owned(),
        ));
    }
    if segments.len() > 128 {
        return Err(MetadataError::Validation("path is too deep".to_owned()));
    }
    for segment in &segments {
        if *segment == "." || *segment == ".." || segment.contains('\0') {
            return Err(MetadataError::Validation("invalid path segment".to_owned()));
        }
    }
    let mut parent_id: Option<Uuid> = None;
    let mut current: Option<Folder> = None;
    for segment in segments {
        let folder = sqlx::query_as::<_, Folder>(
            "SELECT id, tenant_id, space_id, parent_id, name, created_by, created_at, updated_at \
             FROM node \
             WHERE tenant_id = $1 AND space_id = $2 AND kind = 'folder' \
               AND parent_id IS NOT DISTINCT FROM $3::uuid AND name = $4 \
               AND deleted_at IS NULL AND staging_job_id IS NULL",
        )
        .bind(tenant_id)
        .bind(space_id)
        .bind(parent_id)
        .bind(segment)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(MetadataError::NotFound)?;
        let role = effective_role_conn(&mut conn, actor_id, NodeRef::Folder(folder.id)).await?;
        if role < SpaceRole::Viewer {
            return Err(MetadataError::NotFound);
        }
        parent_id = Some(folder.id);
        current = Some(folder);
    }
    current.ok_or(MetadataError::NotFound)
}
