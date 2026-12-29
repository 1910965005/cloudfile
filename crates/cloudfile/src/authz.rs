//! Unified node authorization: space roles, inherited node grants, explicit
//! deny and grant expiration are evaluated in one place for every feature.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    metadata::MetadataError,
    spaces::{self, SpaceRole},
};

#[derive(Debug)]
pub enum AuthzError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
}

impl From<sqlx::Error> for AuthzError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<spaces::SpaceError> for AuthzError {
    fn from(error: spaces::SpaceError) -> Self {
        match error {
            spaces::SpaceError::Database(error) => Self::Database(error),
            spaces::SpaceError::Validation(message) => Self::Validation(message),
            spaces::SpaceError::NotFound => Self::NotFound,
            spaces::SpaceError::Forbidden => Self::Forbidden,
            spaces::SpaceError::Conflict(_) => Self::Validation("space conflict".to_owned()),
        }
    }
}

impl From<AuthzError> for MetadataError {
    fn from(error: AuthzError) -> Self {
        match error {
            AuthzError::Database(error) => Self::Database(error),
            AuthzError::Validation(message) => Self::Validation(message),
            AuthzError::NotFound => Self::NotFound,
            AuthzError::Forbidden => Self::Forbidden,
        }
    }
}

impl std::fmt::Display for AuthzError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
        }
    }
}

impl std::error::Error for AuthzError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GrantEffect {
    Allow,
    Deny,
}

impl GrantEffect {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    View,
    Favorite,
    Comment,
    Edit,
    Delete,
    Share,
    AssignSpaceTag,
    CreateSpaceTag,
    ManageGrants,
    ManageSpaceTags,
}

impl Permission {
    pub fn required_role(self) -> SpaceRole {
        match self {
            Self::View | Self::Favorite | Self::Comment => SpaceRole::Viewer,
            Self::Edit
            | Self::Delete
            | Self::Share
            | Self::AssignSpaceTag
            | Self::CreateSpaceTag => SpaceRole::Editor,
            Self::ManageGrants | Self::ManageSpaceTags => SpaceRole::Admin,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Favorite => "favorite",
            Self::Comment => "comment",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Share => "share",
            Self::AssignSpaceTag => "assign_space_tag",
            Self::CreateSpaceTag => "create_space_tag",
            Self::ManageGrants => "manage_grants",
            Self::ManageSpaceTags => "manage_space_tags",
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct GrantContribution {
    pub id: Uuid,
    pub node_id: Uuid,
    pub grantee_type: String,
    pub grantee_id: Uuid,
    pub permission: String,
    pub effect: String,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct EffectiveAccess {
    pub node_id: Uuid,
    pub tenant_id: Uuid,
    pub space_id: Uuid,
    pub kind: String,
    pub base_role: Option<SpaceRole>,
    pub effective_role: Option<SpaceRole>,
    pub denied: bool,
    pub source: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub grants: Vec<GrantContribution>,
}

impl EffectiveAccess {
    pub fn has(&self, permission: Permission) -> bool {
        self.effective_role
            .is_some_and(|role| role >= permission.required_role())
    }
}

#[derive(FromRow)]
struct NodeScopeRow {
    tenant_id: Uuid,
    space_id: Uuid,
    kind: String,
}

async fn active_actor_tenant(
    conn: &mut PgConnection,
    actor_id: Uuid,
) -> Result<Uuid, AuthzError> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT tenant_id FROM app_user WHERE id = $1 AND status = 'active'",
    )
    .bind(actor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AuthzError::Forbidden)
}

/// Evaluate the actor's effective access to one active node.
pub async fn effective_access_conn(
    conn: &mut PgConnection,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<EffectiveAccess, AuthzError> {
    let actor_tenant = active_actor_tenant(&mut *conn, actor_id).await?;
    let scope: NodeScopeRow = sqlx::query_as(
        "SELECT tenant_id, space_id, kind FROM node \
         WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(node_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(AuthzError::NotFound)?;
    if scope.tenant_id != actor_tenant {
        return Err(AuthzError::NotFound);
    }

    let base_role = spaces::space_role_for_user(&mut *conn, scope.space_id, actor_id)
        .await
        .map_err(AuthzError::from)?;
    let grants = sqlx::query_as::<_, GrantContribution>(
        "WITH RECURSIVE ancestors AS ( \
             SELECT id, parent_id FROM node \
             WHERE id = $1 AND tenant_id = $2 AND space_id = $3 AND deleted_at IS NULL \
             UNION ALL \
             SELECT p.id, p.parent_id FROM node p \
             JOIN ancestors a ON p.id = a.parent_id \
             WHERE p.kind = 'folder' AND p.deleted_at IS NULL \
         ) \
         SELECT g.id, g.node_id, g.grantee_type, g.grantee_id, g.permission, \
                g.effect, g.expires_at \
         FROM node_grant g \
         JOIN ancestors a ON a.id = g.node_id \
         WHERE g.tenant_id = $2 \
           AND (g.expires_at IS NULL OR g.expires_at > now()) \
           AND ( \
             (g.grantee_type = 'user' AND g.grantee_id = $4) \
             OR (g.grantee_type = 'team' AND g.grantee_id IN ( \
                 SELECT tm.team_id FROM team_member tm \
                 JOIN team t ON t.id = tm.team_id AND t.tenant_id = tm.tenant_id \
                 WHERE tm.user_id = $4 AND tm.tenant_id = $2 \
             )) \
           ) \
         ORDER BY g.created_at, g.id",
    )
    .bind(node_id)
    .bind(scope.tenant_id)
    .bind(scope.space_id)
    .bind(actor_id)
    .fetch_all(&mut *conn)
    .await?;

    // A space owner cannot be locked out by node-level deny grants.
    if base_role == Some(SpaceRole::Owner) {
        let expires_at = grants
            .iter()
            .filter(|grant| grant.effect == "allow")
            .filter_map(|grant| grant.expires_at)
            .min();
        return Ok(EffectiveAccess {
            node_id,
            tenant_id: scope.tenant_id,
            space_id: scope.space_id,
            kind: scope.kind,
            base_role,
            effective_role: Some(SpaceRole::Owner),
            denied: false,
            source: "space_owner".to_owned(),
            expires_at,
            grants,
        });
    }

    let mut denied = false;
    let mut deny_expiry: Option<DateTime<Utc>> = None;
    let mut effective = base_role;
    let mut source = match base_role {
        Some(_) => "space_member".to_owned(),
        None => "none".to_owned(),
    };
    let mut expires_at: Option<DateTime<Utc>> = None;

    for grant in &grants {
        match GrantEffect::parse(&grant.effect) {
            Some(GrantEffect::Deny) => {
                denied = true;
                deny_expiry = match (deny_expiry, grant.expires_at) {
                    (Some(current), Some(next)) => Some(current.max(next)),
                    (current, next) => current.or(next),
                };
            }
            Some(GrantEffect::Allow) => {
                if let Some(role) = SpaceRole::parse(&grant.permission)
                    && role != SpaceRole::Owner
                    && effective.is_none_or(|current| role > current)
                {
                    effective = Some(role);
                    source = "grant".to_owned();
                    expires_at = grant.expires_at;
                }
            }
            None => {}
        }
    }

    if denied {
        Ok(EffectiveAccess {
            node_id,
            tenant_id: scope.tenant_id,
            space_id: scope.space_id,
            kind: scope.kind,
            base_role,
            effective_role: None,
            denied: true,
            source: "denied".to_owned(),
            expires_at: deny_expiry.or(expires_at),
            grants,
        })
    } else {
        Ok(EffectiveAccess {
            node_id,
            tenant_id: scope.tenant_id,
            space_id: scope.space_id,
            kind: scope.kind,
            base_role,
            effective_role: effective,
            denied: false,
            source,
            expires_at,
            grants,
        })
    }
}

pub async fn effective_access(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
) -> Result<EffectiveAccess, AuthzError> {
    let mut conn = pool.acquire().await?;
    effective_access_conn(&mut conn, actor_id, node_id).await
}

pub async fn require_permission_conn(
    conn: &mut PgConnection,
    actor_id: Uuid,
    node_id: Uuid,
    permission: Permission,
) -> Result<EffectiveAccess, AuthzError> {
    let access = effective_access_conn(&mut *conn, actor_id, node_id).await?;
    if access.has(permission) {
        Ok(access)
    } else {
        Err(AuthzError::Forbidden)
    }
}

pub async fn require_permission(
    pool: &PgPool,
    actor_id: Uuid,
    node_id: Uuid,
    permission: Permission,
) -> Result<EffectiveAccess, AuthzError> {
    let mut conn = pool.acquire().await?;
    require_permission_conn(&mut conn, actor_id, node_id, permission).await
}

/// Shared CTE used by search/list queries. `$1` is actor user ID and `$2` is
/// tenant ID; the resulting `accessible` relation contains active visible
/// nodes. Space owners are never excluded by deny grants; explicit deny grants
/// otherwise override allow grants and base space membership (including admin).
pub const ACCESSIBLE_NODES_CTE: &str = "WITH RECURSIVE \
     actor_member_spaces AS ( \
         SELECT sm.space_id, sm.role \
         FROM space_member sm \
         JOIN app_user u ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
         WHERE sm.user_id = $1 AND sm.tenant_id = $2 AND u.status = 'active' \
     ), \
     actor_grants AS ( \
         SELECT g.node_id, g.permission, g.effect, g.expires_at \
         FROM node_grant g \
         WHERE g.tenant_id = $2 \
           AND (g.expires_at IS NULL OR g.expires_at > now()) \
           AND ( \
             (g.grantee_type = 'user' AND g.grantee_id = $1) \
             OR (g.grantee_type = 'team' AND g.grantee_id IN ( \
                 SELECT tm.team_id FROM team_member tm \
                 JOIN team t ON t.id = tm.team_id AND t.tenant_id = tm.tenant_id \
                 WHERE tm.user_id = $1 AND tm.tenant_id = $2 \
             )) \
           ) \
     ), \
     deny_roots AS (SELECT node_id AS id FROM actor_grants WHERE effect = 'deny'), \
     deny_nodes AS ( \
         SELECT id FROM deny_roots \
         UNION ALL \
         SELECT c.id FROM node c JOIN deny_nodes d ON c.parent_id = d.id \
         WHERE c.tenant_id = $2 AND c.deleted_at IS NULL \
     ), \
     allow_roots AS ( \
         SELECT node_id AS id FROM actor_grants \
         WHERE effect = 'allow' AND permission IN ('viewer', 'editor', 'admin') \
     ), \
     allow_nodes AS ( \
         SELECT id FROM allow_roots \
         UNION ALL \
         SELECT c.id FROM node c JOIN allow_nodes a ON c.parent_id = a.id \
         WHERE c.tenant_id = $2 AND c.deleted_at IS NULL \
     ), \
     accessible AS ( \
         SELECT n.* FROM node n \
         JOIN actor_member_spaces ms ON ms.space_id = n.space_id \
         WHERE n.tenant_id = $2 AND n.deleted_at IS NULL \
           AND (ms.role = 'owner' OR n.id NOT IN (SELECT id FROM deny_nodes)) \
         UNION \
         SELECT n.* FROM node n \
         WHERE n.tenant_id = $2 AND n.deleted_at IS NULL \
           AND n.id IN (SELECT id FROM allow_nodes) \
           AND n.id NOT IN (SELECT id FROM deny_nodes) \
     ) ";
