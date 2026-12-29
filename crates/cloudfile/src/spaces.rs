//! Tenants, teams, spaces and role-based space permissions.
//!
//! Personal spaces are created automatically for every user and have a single
//! owner. Team spaces belong to a team and grant access through explicit
//! `space_member` rows. All lookups include the tenant boundary so an ID from
//! another tenant can never be used.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    sync::{self, SyncError},
};

#[derive(Debug)]
pub enum SpaceError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
}

impl From<sqlx::Error> for SpaceError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<SyncError> for SpaceError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Database(error) => Self::Database(error),
            SyncError::Metadata(error) => match error {
                crate::metadata::MetadataError::Database(error) => Self::Database(error),
                crate::metadata::MetadataError::Validation(message) => Self::Validation(message),
                crate::metadata::MetadataError::NotFound => Self::NotFound,
                crate::metadata::MetadataError::Forbidden => Self::Forbidden,
                crate::metadata::MetadataError::Conflict(message) => Self::Conflict(message),
            },
            SyncError::Space(error) => error,
            SyncError::Validation(message) => Self::Validation(message),
            SyncError::InvalidCursor | SyncError::InvalidPageToken | SyncError::ResetRequired => {
                Self::Validation("sync protocol error inside space transaction".to_owned())
            }
        }
    }
}

impl std::fmt::Display for SpaceError {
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

impl std::error::Error for SpaceError {}

/// Role hierarchy for a team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TeamRole {
    Member,
    Admin,
    Owner,
}

impl TeamRole {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "member" => Some(Self::Member),
            "admin" => Some(Self::Admin),
            "owner" => Some(Self::Owner),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Admin => "admin",
            Self::Owner => "owner",
        }
    }

    pub fn can_manage_team(self) -> bool {
        self >= Self::Admin
    }

    pub fn can_manage_owners(self) -> bool {
        self == Self::Owner
    }
}

/// Role hierarchy for a space. Ordering is permission strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpaceRole {
    Viewer,
    Editor,
    Admin,
    Owner,
}

impl SpaceRole {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "viewer" => Some(Self::Viewer),
            "editor" => Some(Self::Editor),
            "admin" => Some(Self::Admin),
            "owner" => Some(Self::Owner),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
            Self::Admin => "admin",
            Self::Owner => "owner",
        }
    }

    pub fn can_view(self) -> bool {
        self >= Self::Viewer
    }

    pub fn can_edit(self) -> bool {
        self >= Self::Editor
    }

    pub fn can_manage(self) -> bool {
        self >= Self::Admin
    }

    pub fn can_manage_owners(self) -> bool {
        self == Self::Owner
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct Space {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub description: String,
    pub kind: String,
    pub owner_user_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Space {
    pub fn is_personal(&self) -> bool {
        self.kind == "personal"
    }
}

#[derive(Debug, Clone, FromRow)]
struct SpaceWithRole {
    id: Uuid,
    tenant_id: Uuid,
    name: String,
    description: String,
    kind: String,
    owner_user_id: Option<Uuid>,
    team_id: Option<Uuid>,
    created_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    role: String,
}

impl SpaceWithRole {
    fn into_parts(self) -> Result<(Space, SpaceRole), SpaceError> {
        let role = SpaceRole::parse(&self.role)
            .ok_or_else(|| SpaceError::Validation(format!("unknown space role: {}", self.role)))?;
        Ok((
            Space {
                id: self.id,
                tenant_id: self.tenant_id,
                name: self.name,
                description: self.description,
                kind: self.kind,
                owner_user_id: self.owner_user_id,
                team_id: self.team_id,
                created_by: self.created_by,
                created_at: self.created_at,
                updated_at: self.updated_at,
            },
            role,
        ))
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct Team {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub description: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct SpaceMember {
    pub space_id: Uuid,
    pub user_id: Uuid,
    pub role: SpaceRole,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
struct ActorRow {
    tenant_id: Uuid,
    display_name: String,
}

fn validate_label(value: &str, field: &str, max_chars: usize) -> Result<String, SpaceError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(SpaceError::Validation(format!("{field} must not be empty")));
    }
    if trimmed.chars().count() > max_chars {
        return Err(SpaceError::Validation(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    Ok(trimmed.to_owned())
}

async fn active_actor(conn: &mut PgConnection, user_id: Uuid) -> Result<ActorRow, SpaceError> {
    sqlx::query_as::<_, ActorRow>(
        "SELECT tenant_id, display_name FROM app_user WHERE id = $1 AND status = 'active'",
    )
    .bind(user_id)
    .fetch_optional(conn)
    .await?
    .ok_or(SpaceError::Forbidden)
}

pub async fn space_role_for_user(
    conn: &mut PgConnection,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<Option<SpaceRole>, SpaceError> {
    let role = sqlx::query_scalar::<_, String>(
        "SELECT sm.role \
         FROM space_member sm \
         JOIN space s ON s.id = sm.space_id AND s.tenant_id = sm.tenant_id \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.space_id = $1 AND sm.user_id = $2 AND u.status = 'active'",
    )
    .bind(space_id)
    .bind(user_id)
    .fetch_optional(conn)
    .await?;
    Ok(role.and_then(|value| SpaceRole::parse(&value)))
}

pub async fn team_role_for_user(
    conn: &mut PgConnection,
    team_id: Uuid,
    user_id: Uuid,
) -> Result<Option<TeamRole>, SpaceError> {
    let role = sqlx::query_scalar::<_, String>(
        "SELECT tm.role \
         FROM team_member tm \
         JOIN team t ON t.id = tm.team_id AND t.tenant_id = tm.tenant_id \
         JOIN app_user u ON u.id = tm.user_id AND u.tenant_id = tm.tenant_id \
         WHERE tm.team_id = $1 AND tm.user_id = $2 AND u.status = 'active'",
    )
    .bind(team_id)
    .bind(user_id)
    .fetch_optional(conn)
    .await?;
    Ok(role.and_then(|value| TeamRole::parse(&value)))
}

async fn ensure_personal_space_membership(
    conn: &mut PgConnection,
    space_id: Uuid,
    tenant_id: Uuid,
    user_id: Uuid,
) -> Result<(), SpaceError> {
    sqlx::query(
        "INSERT INTO space_member (tenant_id, space_id, user_id, role) \
         VALUES ($1, $2, $3, 'owner') \
         ON CONFLICT (space_id, user_id) DO NOTHING",
    )
    .bind(tenant_id)
    .bind(space_id)
    .bind(user_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Ensure the user's personal space exists, using an existing transaction.
/// This is called while provisioning a local administrator or OIDC user.
pub async fn ensure_personal_space_tx(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    user_id: Uuid,
    display_name: &str,
) -> Result<Space, SpaceError> {
    if let Some(space) = sqlx::query_as::<_, Space>(
        "SELECT id, tenant_id, name, description, kind, owner_user_id, team_id, \
                created_by, created_at, updated_at \
         FROM space WHERE owner_user_id = $1 AND kind = 'personal'",
    )
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?
    {
        ensure_personal_space_membership(conn, space.id, tenant_id, user_id).await?;
        return Ok(space);
    }

    let id = Uuid::now_v7();
    let name = format!("{display_name} 的个人空间");
    let space = sqlx::query_as::<_, Space>(
        "INSERT INTO space \
         (id, tenant_id, name, description, kind, owner_user_id, team_id, created_by) \
         VALUES ($1, $2, $3, '', 'personal', $4, NULL, $4) \
         RETURNING id, tenant_id, name, description, kind, owner_user_id, team_id, \
                   created_by, created_at, updated_at",
    )
    .bind(id)
    .bind(tenant_id)
    .bind(name)
    .bind(user_id)
    .fetch_one(&mut *conn)
    .await?;
    ensure_personal_space_membership(conn, space.id, tenant_id, user_id).await?;
    Ok(space)
}

/// Ensure the user's personal space exists and return it.
pub async fn ensure_personal_space(pool: &PgPool, user_id: Uuid) -> Result<Space, SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, user_id).await?;
    let space =
        ensure_personal_space_tx(&mut tx, actor.tenant_id, user_id, &actor.display_name).await?;
    tx.commit().await?;
    Ok(space)
}

/// List spaces the user is a member of, including their role.
pub async fn list_spaces(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<(Space, SpaceRole)>, SpaceError> {
    let mut conn = pool.acquire().await?;
    let rows = sqlx::query_as::<_, SpaceWithRole>(
        "SELECT s.id, s.tenant_id, s.name, s.description, s.kind, s.owner_user_id, \
                s.team_id, s.created_by, s.created_at, s.updated_at, sm.role \
         FROM space s \
         JOIN space_member sm \
           ON sm.space_id = s.id AND sm.tenant_id = s.tenant_id AND sm.user_id = $1 \
         JOIN app_user u \
           ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE u.status = 'active' \
         ORDER BY CASE s.kind WHEN 'personal' THEN 0 ELSE 1 END, lower(s.name), s.id",
    )
    .bind(user_id)
    .fetch_all(&mut *conn)
    .await?;

    rows.into_iter().map(SpaceWithRole::into_parts).collect()
}

/// Fetch one space only if the user is a member; otherwise return not found.
pub async fn get_space(
    pool: &PgPool,
    user_id: Uuid,
    space_id: Uuid,
) -> Result<(Space, SpaceRole), SpaceError> {
    let mut conn = pool.acquire().await?;
    fetch_space_for_user(&mut conn, user_id, space_id).await
}

async fn fetch_space_for_user(
    conn: &mut PgConnection,
    user_id: Uuid,
    space_id: Uuid,
) -> Result<(Space, SpaceRole), SpaceError> {
    let row = sqlx::query_as::<_, SpaceWithRole>(
        "SELECT s.id, s.tenant_id, s.name, s.description, s.kind, s.owner_user_id, \
                s.team_id, s.created_by, s.created_at, s.updated_at, sm.role \
         FROM space s \
         JOIN space_member sm \
           ON sm.space_id = s.id AND sm.tenant_id = s.tenant_id AND sm.user_id = $1 \
         JOIN app_user u \
           ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE s.id = $2 AND u.status = 'active'",
    )
    .bind(user_id)
    .bind(space_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(SpaceError::NotFound)?;
    row.into_parts()
}

/// Create a team and make the actor its owner.
pub async fn create_team(
    pool: &PgPool,
    actor_id: Uuid,
    name: &str,
    description: &str,
) -> Result<Team, SpaceError> {
    let name = validate_label(name, "team name", 100)?;
    if description.chars().count() > 500 {
        return Err(SpaceError::Validation(
            "description must be at most 500 characters".to_owned(),
        ));
    }

    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;
    let team_id = Uuid::now_v7();
    let team = sqlx::query_as::<_, Team>(
        "INSERT INTO team (id, tenant_id, name, description, created_by) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, tenant_id, name, description, created_by, created_at, updated_at",
    )
    .bind(team_id)
    .bind(actor.tenant_id)
    .bind(&name)
    .bind(description)
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO team_member (tenant_id, team_id, user_id, role) \
         VALUES ($1, $2, $3, 'owner')",
    )
    .bind(actor.tenant_id)
    .bind(team_id)
    .bind(actor_id)
    .execute(&mut *tx)
    .await?;

    audit::record(
        &mut tx,
        &AuditEntry::new("team.created")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("team", team_id)
            .metadata(json!({ "name": team.name })),
    )
    .await?;
    tx.commit().await?;
    Ok(team)
}

/// Add or update a team member. Only owners can grant/revoke the owner role.
pub async fn set_team_member_role(
    pool: &PgPool,
    actor_id: Uuid,
    team_id: Uuid,
    target_user_id: Uuid,
    role: TeamRole,
) -> Result<(), SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;

    let team_tenant =
        sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM team WHERE id = $1 FOR UPDATE")
            .bind(team_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(SpaceError::NotFound)?;
    if team_tenant != actor.tenant_id {
        return Err(SpaceError::NotFound);
    }

    let actor_role = team_role_for_user(&mut tx, team_id, actor_id)
        .await?
        .ok_or(SpaceError::Forbidden)?;
    if !actor_role.can_manage_team() {
        return Err(SpaceError::Forbidden);
    }
    if role == TeamRole::Owner && !actor_role.can_manage_owners() {
        return Err(SpaceError::Forbidden);
    }

    let target_active = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM app_user \
         WHERE id = $1 AND tenant_id = $2 AND status = 'active')",
    )
    .bind(target_user_id)
    .bind(actor.tenant_id)
    .fetch_one(&mut *tx)
    .await?;
    if !target_active {
        return Err(SpaceError::NotFound);
    }

    let current = team_role_for_user(&mut tx, team_id, target_user_id).await?;
    if current == Some(TeamRole::Owner) && role != TeamRole::Owner {
        let owner_count = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM team_member WHERE team_id = $1 AND role = 'owner'",
        )
        .bind(team_id)
        .fetch_one(&mut *tx)
        .await?;
        if owner_count <= 1 {
            return Err(SpaceError::Conflict(
                "a team must keep at least one owner".to_owned(),
            ));
        }
        if !actor_role.can_manage_owners() {
            return Err(SpaceError::Forbidden);
        }
    }

    sqlx::query(
        "INSERT INTO team_member (tenant_id, team_id, user_id, role) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (team_id, user_id) DO UPDATE SET role = EXCLUDED.role",
    )
    .bind(actor.tenant_id)
    .bind(team_id)
    .bind(target_user_id)
    .bind(role.as_str())
    .execute(&mut *tx)
    .await?;

    sync::notify_access_changed(&mut tx).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("team.member_set")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("team", team_id)
            .metadata(json!({ "userId": target_user_id, "role": role.as_str() })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Remove a team member, preserving at least one owner.
pub async fn remove_team_member(
    pool: &PgPool,
    actor_id: Uuid,
    team_id: Uuid,
    target_user_id: Uuid,
) -> Result<(), SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;
    let team_tenant =
        sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM team WHERE id = $1 FOR UPDATE")
            .bind(team_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(SpaceError::NotFound)?;
    if team_tenant != actor.tenant_id {
        return Err(SpaceError::NotFound);
    }

    let actor_role = team_role_for_user(&mut tx, team_id, actor_id)
        .await?
        .ok_or(SpaceError::Forbidden)?;
    if !actor_role.can_manage_team() {
        return Err(SpaceError::Forbidden);
    }
    let target_role = team_role_for_user(&mut tx, team_id, target_user_id)
        .await?
        .ok_or(SpaceError::NotFound)?;
    if target_role == TeamRole::Owner {
        let owner_count = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM team_member WHERE team_id = $1 AND role = 'owner'",
        )
        .bind(team_id)
        .fetch_one(&mut *tx)
        .await?;
        if owner_count <= 1 {
            return Err(SpaceError::Conflict(
                "a team must keep at least one owner".to_owned(),
            ));
        }
        if !actor_role.can_manage_owners() {
            return Err(SpaceError::Forbidden);
        }
    }

    sqlx::query("DELETE FROM team_member WHERE team_id = $1 AND user_id = $2")
        .bind(team_id)
        .bind(target_user_id)
        .execute(&mut *tx)
        .await?;
    sync::notify_access_changed(&mut tx).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("team.member_removed")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("team", team_id)
            .metadata(json!({ "userId": target_user_id })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Create a team space. Team owners/admins may create it and become its owner.
pub async fn create_team_space(
    pool: &PgPool,
    actor_id: Uuid,
    team_id: Uuid,
    name: &str,
    description: &str,
) -> Result<Space, SpaceError> {
    let name = validate_label(name, "space name", 100)?;
    if description.chars().count() > 500 {
        return Err(SpaceError::Validation(
            "description must be at most 500 characters".to_owned(),
        ));
    }

    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;
    let team_tenant = sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM team WHERE id = $1")
        .bind(team_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(SpaceError::NotFound)?;
    if team_tenant != actor.tenant_id {
        return Err(SpaceError::NotFound);
    }
    let team_role = team_role_for_user(&mut tx, team_id, actor_id)
        .await?
        .ok_or(SpaceError::Forbidden)?;
    if !team_role.can_manage_team() {
        return Err(SpaceError::Forbidden);
    }

    let space_id = Uuid::now_v7();
    let space = sqlx::query_as::<_, Space>(
        "INSERT INTO space \
         (id, tenant_id, name, description, kind, owner_user_id, team_id, created_by) \
         VALUES ($1, $2, $3, $4, 'team', NULL, $5, $6) \
         RETURNING id, tenant_id, name, description, kind, owner_user_id, team_id, \
                   created_by, created_at, updated_at",
    )
    .bind(space_id)
    .bind(actor.tenant_id)
    .bind(&name)
    .bind(description)
    .bind(team_id)
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO space_member (tenant_id, space_id, user_id, role) \
         VALUES ($1, $2, $3, 'owner')",
    )
    .bind(actor.tenant_id)
    .bind(space_id)
    .bind(actor_id)
    .execute(&mut *tx)
    .await?;

    sync::notify_access_changed(&mut tx).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("space.created")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("space", space_id)
            .metadata(json!({ "kind": "team", "teamId": team_id, "name": space.name })),
    )
    .await?;
    tx.commit().await?;
    Ok(space)
}

/// Grant or change a member role in a team space.
pub async fn set_space_member_role(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    target_user_id: Uuid,
    role: SpaceRole,
) -> Result<SpaceMember, SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;

    let space = sqlx::query_as::<_, Space>(
        "SELECT id, tenant_id, name, description, kind, owner_user_id, team_id, \
                created_by, created_at, updated_at \
         FROM space WHERE id = $1 FOR UPDATE",
    )
    .bind(space_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(SpaceError::NotFound)?;
    if space.tenant_id != actor.tenant_id {
        return Err(SpaceError::NotFound);
    }
    if space.is_personal() {
        return Err(SpaceError::Validation(
            "personal spaces do not support member roles; use node grants".to_owned(),
        ));
    }

    let actor_role = space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(SpaceError::Forbidden)?;
    if !actor_role.can_manage() {
        return Err(SpaceError::Forbidden);
    }
    if role == SpaceRole::Owner && !actor_role.can_manage_owners() {
        return Err(SpaceError::Forbidden);
    }

    let target_active = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM app_user \
         WHERE id = $1 AND tenant_id = $2 AND status = 'active')",
    )
    .bind(target_user_id)
    .bind(actor.tenant_id)
    .fetch_one(&mut *tx)
    .await?;
    if !target_active {
        return Err(SpaceError::NotFound);
    }

    let current = space_role_for_user(&mut tx, space_id, target_user_id).await?;
    if current == Some(SpaceRole::Owner) && role != SpaceRole::Owner {
        let owner_count = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM space_member WHERE space_id = $1 AND role = 'owner'",
        )
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
        if owner_count <= 1 {
            return Err(SpaceError::Conflict(
                "a space must keep at least one owner".to_owned(),
            ));
        }
        if !actor_role.can_manage_owners() {
            return Err(SpaceError::Forbidden);
        }
    }

    let row = sqlx::query_as::<_, (Uuid, String, DateTime<Utc>)>(
        "INSERT INTO space_member (tenant_id, space_id, user_id, role) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (space_id, user_id) DO UPDATE SET role = EXCLUDED.role \
         RETURNING space_id, role, created_at",
    )
    .bind(actor.tenant_id)
    .bind(space_id)
    .bind(target_user_id)
    .bind(role.as_str())
    .fetch_one(&mut *tx)
    .await?;

    sync::notify_access_changed(&mut tx).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("space.member_set")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("space", space_id)
            .metadata(json!({ "userId": target_user_id, "role": role.as_str() })),
    )
    .await?;
    tx.commit().await?;

    Ok(SpaceMember {
        space_id: row.0,
        user_id: target_user_id,
        role,
        created_at: row.2,
    })
}

/// Remove a member from a team space, preserving at least one owner.
pub async fn remove_space_member(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
    target_user_id: Uuid,
) -> Result<(), SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;

    let space = sqlx::query_as::<_, Space>(
        "SELECT id, tenant_id, name, description, kind, owner_user_id, team_id, \
                created_by, created_at, updated_at \
         FROM space WHERE id = $1 FOR UPDATE",
    )
    .bind(space_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(SpaceError::NotFound)?;
    if space.tenant_id != actor.tenant_id {
        return Err(SpaceError::NotFound);
    }
    if space.is_personal() {
        return Err(SpaceError::Validation(
            "personal spaces do not support member removal".to_owned(),
        ));
    }

    let actor_role = space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(SpaceError::Forbidden)?;
    if !actor_role.can_manage() {
        return Err(SpaceError::Forbidden);
    }
    let target_role = space_role_for_user(&mut tx, space_id, target_user_id)
        .await?
        .ok_or(SpaceError::NotFound)?;
    if target_role == SpaceRole::Owner {
        let owner_count = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM space_member WHERE space_id = $1 AND role = 'owner'",
        )
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
        if owner_count <= 1 {
            return Err(SpaceError::Conflict(
                "a space must keep at least one owner".to_owned(),
            ));
        }
        if !actor_role.can_manage_owners() {
            return Err(SpaceError::Forbidden);
        }
    }

    sqlx::query("DELETE FROM space_member WHERE space_id = $1 AND user_id = $2")
        .bind(space_id)
        .bind(target_user_id)
        .execute(&mut *tx)
        .await?;
    sync::notify_access_changed(&mut tx).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("space.member_removed")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("space", space_id)
            .metadata(json!({ "userId": target_user_id })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow)]
pub struct DirectoryUser {
    pub id: Uuid,
    pub display_name: String,
    pub email: Option<String>,
    pub avatar_object_key: Option<String>,
    pub avatar_updated_at: Option<DateTime<Utc>>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct DirectoryTeam {
    pub id: Uuid,
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct SpaceMemberView {
    pub user_id: Uuid,
    pub display_name: String,
    pub email: Option<String>,
    pub avatar_object_key: Option<String>,
    pub avatar_updated_at: Option<DateTime<Utc>>,
    pub status_emoji: Option<String>,
    pub status_text: Option<String>,
    pub role: String,
    pub created_at: DateTime<Utc>,
}

/// Minimal tenant-scoped user directory lookup for sharing/member pickers.
pub async fn search_directory_users(
    pool: &PgPool,
    actor_id: Uuid,
    query: &str,
    limit: i64,
) -> Result<Vec<DirectoryUser>, SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;
    let query = query.trim();
    let rows = sqlx::query_as::<_, DirectoryUser>(
        "SELECT id, display_name, email, avatar_object_key, avatar_updated_at, \
                status_emoji, status_text FROM app_user \
         WHERE tenant_id = $1 AND status = 'active' \
           AND ($2 = '' OR strpos(lower(display_name), lower($2)) > 0 \
                OR strpos(lower(email), lower($2)) > 0) \
         ORDER BY lower(display_name) ASC, id ASC \
         LIMIT $3",
    )
    .bind(actor.tenant_id)
    .bind(query)
    .bind(limit.clamp(1, 50))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(rows)
}

/// Teams the current user belongs to, for team grant pickers.
pub async fn search_directory_teams(
    pool: &PgPool,
    actor_id: Uuid,
    query: &str,
    limit: i64,
) -> Result<Vec<DirectoryTeam>, SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;
    let query = query.trim();
    let rows = sqlx::query_as::<_, DirectoryTeam>(
        "SELECT t.id, t.name, tm.role \
         FROM team_member tm \
         JOIN team t ON t.id = tm.team_id AND t.tenant_id = tm.tenant_id \
         WHERE tm.user_id = $1 AND tm.tenant_id = $2 \
           AND ($3 = '' OR strpos(lower(t.name), lower($3)) > 0) \
         ORDER BY lower(t.name) ASC, t.id ASC \
         LIMIT $4",
    )
    .bind(actor_id)
    .bind(actor.tenant_id)
    .bind(query)
    .bind(limit.clamp(1, 50))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(rows)
}

/// List members of a space visible to any current member.
pub async fn list_space_members(
    pool: &PgPool,
    actor_id: Uuid,
    space_id: Uuid,
) -> Result<Vec<SpaceMemberView>, SpaceError> {
    let mut tx = pool.begin().await?;
    let actor = active_actor(&mut tx, actor_id).await?;
    let space_tenant: Option<Uuid> =
        sqlx::query_scalar("SELECT tenant_id FROM space WHERE id = $1")
            .bind(space_id)
            .fetch_optional(&mut *tx)
            .await?;
    if space_tenant != Some(actor.tenant_id) {
        return Err(SpaceError::NotFound);
    }
    space_role_for_user(&mut tx, space_id, actor_id)
        .await?
        .ok_or(SpaceError::NotFound)?;
    let rows = sqlx::query_as::<_, SpaceMemberView>(
        "SELECT sm.user_id, u.display_name, u.email, u.avatar_object_key, \
                u.avatar_updated_at, u.status_emoji, u.status_text, sm.role, sm.created_at \
         FROM space_member sm \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.space_id = $1 AND sm.tenant_id = $2 AND u.status = 'active' \
         ORDER BY CASE sm.role WHEN 'owner' THEN 0 WHEN 'admin' THEN 1 \
                  WHEN 'editor' THEN 2 ELSE 3 END, lower(u.display_name) ASC, sm.user_id ASC",
    )
    .bind(space_id)
    .bind(actor.tenant_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(rows)
}
