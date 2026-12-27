//! Identity, local administrator credentials, sessions, API tokens and
//! emergency mode (architecture D7 / O6).
//!
//! Passwords and opaque tokens are never stored in plaintext. Local
//! administrators use Argon2id; browser session tokens and API tokens are
//! returned once and stored only as SHA-256 hashes.

use std::collections::BTreeSet;

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    spaces,
};

#[derive(Debug)]
pub enum IdentityError {
    Database(sqlx::Error),
    Validation(String),
    InvalidCredentials,
    NotFound,
    Forbidden,
    Conflict(String),
    Crypto(String),
}

impl From<sqlx::Error> for IdentityError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl std::fmt::Display for IdentityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::InvalidCredentials => f.write_str("invalid credentials"),
            Self::NotFound => f.write_str("resource not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::Conflict(message) => f.write_str(message),
            Self::Crypto(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for IdentityError {}

impl From<crate::spaces::SpaceError> for IdentityError {
    fn from(error: crate::spaces::SpaceError) -> Self {
        match error {
            crate::spaces::SpaceError::Database(error) => Self::Database(error),
            crate::spaces::SpaceError::Validation(message) => Self::Validation(message),
            crate::spaces::SpaceError::NotFound => Self::NotFound,
            crate::spaces::SpaceError::Forbidden => Self::Forbidden,
            crate::spaces::SpaceError::Conflict(message) => Self::Conflict(message),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    LocalAdmin,
    Oidc,
    Emergency,
    ApiToken,
}

impl AuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalAdmin => "local_admin",
            Self::Oidc => "oidc",
            Self::Emergency => "emergency",
            Self::ApiToken => "api_token",
        }
    }

    fn parse_session_method(value: &str) -> Result<Self, IdentityError> {
        match value {
            "local_admin" => Ok(Self::LocalAdmin),
            "oidc" => Ok(Self::Oidc),
            "emergency" => Ok(Self::Emergency),
            other => Err(IdentityError::Validation(format!(
                "unknown session auth method: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub display_name: String,
    pub email: Option<String>,
    pub status: String,
    pub is_platform_admin: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
struct TenantRow {
    id: Uuid,
    slug: String,
}

#[derive(Debug, Clone)]
pub struct AuthContext {
    pub user: User,
    pub method: AuthMethod,
    pub session_id: Option<Uuid>,
    pub api_token_id: Option<Uuid>,
    pub emergency_mode_id: Option<Uuid>,
    /// Present for API token authentication; browser sessions are not scope
    /// restricted beyond the user's normal permissions.
    pub api_scopes: Option<Vec<String>>,
    /// Optional API token expiry for CLI doctor/expiry reminders.
    pub api_token_expires_at: Option<DateTime<Utc>>,
}

impl AuthContext {
    pub fn is_platform_admin(&self) -> bool {
        self.user.is_platform_admin
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct UserSession {
    pub id: Uuid,
    pub user_id: Uuid,
    pub emergency_mode_id: Option<Uuid>,
    pub auth_method: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct IssuedSession {
    /// Opaque session token. Only the hash is persisted; return once in an
    /// HttpOnly cookie.
    pub token: String,
    pub session: UserSession,
}

#[derive(Debug, Clone, FromRow)]
pub struct ApiToken {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct IssuedApiToken {
    /// Plaintext token returned exactly once at creation time.
    pub token: String,
    pub record: ApiToken,
}

#[derive(Debug, Clone, FromRow)]
struct ApiTokenRecord {
    id: Uuid,
    user_id: Uuid,
    name: String,
    token_prefix: String,
    scopes: Vec<String>,
    expires_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl ApiTokenRecord {
    fn metadata(&self) -> ApiToken {
        ApiToken {
            id: self.id,
            user_id: self.user_id,
            name: self.name.clone(),
            token_prefix: self.token_prefix.clone(),
            scopes: self.scopes.clone(),
            expires_at: self.expires_at,
            revoked_at: self.revoked_at,
            last_used_at: self.last_used_at,
            created_at: self.created_at,
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct EmergencyMode {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub activated_by: Uuid,
    pub reason: String,
    pub activated_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub deactivated_at: Option<DateTime<Utc>>,
    pub deactivated_by: Option<Uuid>,
}

fn random_bytes(len: usize) -> Result<Vec<u8>, IdentityError> {
    let mut bytes = vec![0_u8; len];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| IdentityError::Crypto(format!("random generation failed: {error}")))?;
    Ok(bytes)
}

fn random_token(prefix: &str) -> Result<String, IdentityError> {
    let bytes = random_bytes(32)?;
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

pub fn hash_token(token: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()))
}

/// Hash a password with Argon2id using the crate's secure defaults.
pub fn hash_password(password: &str) -> Result<String, IdentityError> {
    let salt_bytes = random_bytes(16)?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|error| IdentityError::Crypto(format!("salt encoding failed: {error}")))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| IdentityError::Crypto(format!("password hashing failed: {error}")))
}

pub fn verify_password_hash(password: &str, password_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(password_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

fn verify_password(password: &str, password_hash: &str) -> bool {
    verify_password_hash(password, password_hash)
}

fn validate_tenant_slug(slug: &str) -> Result<(), IdentityError> {
    let valid_chars = slug.len() >= 2
        && slug.len() <= 63
        && slug
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-');
    let first_ok = slug
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
    if valid_chars && first_ok {
        Ok(())
    } else {
        Err(IdentityError::Validation(
            "tenant slug must be 2-63 lowercase letters, digits or hyphens and start alphanumeric"
                .to_owned(),
        ))
    }
}

fn validate_username(username: &str) -> Result<(), IdentityError> {
    let valid = (3..=64).contains(&username.len())
        && username
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-');
    if valid {
        Ok(())
    } else {
        Err(IdentityError::Validation(
            "username must be 3-64 characters of letters, digits, '.', '_' or '-'".to_owned(),
        ))
    }
}

fn validate_password(password: &str) -> Result<(), IdentityError> {
    if password.chars().count() < 12 {
        return Err(IdentityError::Validation(
            "administrator password must be at least 12 characters".to_owned(),
        ));
    }
    if password.len() > 1024 {
        return Err(IdentityError::Validation(
            "administrator password must be at most 1024 bytes".to_owned(),
        ));
    }
    Ok(())
}

fn validate_session_ttl(ttl: Duration) -> Result<DateTime<Utc>, IdentityError> {
    if ttl <= Duration::zero() || ttl > Duration::days(30) {
        return Err(IdentityError::Validation(
            "session lifetime must be positive and at most 30 days".to_owned(),
        ));
    }
    Utc::now()
        .checked_add_signed(ttl)
        .ok_or_else(|| IdentityError::Validation("session lifetime is too large".to_owned()))
}

async fn fetch_user(conn: &mut PgConnection, user_id: Uuid) -> Result<User, IdentityError> {
    sqlx::query_as::<_, User>(
        "SELECT id, tenant_id, display_name, email, status, is_platform_admin, \
                created_at, updated_at \
         FROM app_user WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(conn)
    .await?
    .ok_or(IdentityError::NotFound)
}

/// Ensure a tenant slug exists and return its ID.
pub async fn ensure_tenant(pool: &PgPool, slug: &str, name: &str) -> Result<Uuid, IdentityError> {
    validate_tenant_slug(slug)?;
    if name.trim().is_empty() {
        return Err(IdentityError::Validation(
            "tenant name must not be empty".to_owned(),
        ));
    }
    let mut conn = pool.acquire().await?;
    let tenant = ensure_tenant_tx(&mut conn, slug, name.trim()).await?;
    Ok(tenant.id)
}

async fn ensure_tenant_tx(
    conn: &mut PgConnection,
    slug: &str,
    name: &str,
) -> Result<TenantRow, IdentityError> {
    Ok(sqlx::query_as::<_, TenantRow>(
        "INSERT INTO tenant (id, slug, name) VALUES ($1, $2, $3) \
         ON CONFLICT (slug) DO UPDATE SET slug = EXCLUDED.slug \
         RETURNING id, slug",
    )
    .bind(Uuid::now_v7())
    .bind(slug)
    .bind(name)
    .fetch_one(conn)
    .await?)
}

/// Create (idempotently) the default tenant and a local administrator with
/// Argon2id credentials and a personal space. An existing credential is never
/// overwritten, including its password.
pub async fn bootstrap_local_admin(
    pool: &PgPool,
    tenant_slug: &str,
    tenant_name: &str,
    username: &str,
    password: &str,
) -> Result<User, IdentityError> {
    validate_tenant_slug(tenant_slug)?;
    if tenant_name.trim().is_empty() {
        return Err(IdentityError::Validation(
            "tenant name must not be empty".to_owned(),
        ));
    }
    validate_username(username)?;
    validate_password(password)?;

    if let Some(existing) = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            String,
            Option<String>,
            String,
            bool,
            DateTime<Utc>,
            DateTime<Utc>,
            String,
        ),
    >(
        "SELECT u.id, u.tenant_id, u.display_name, u.email, u.status, \
                u.is_platform_admin, u.created_at, u.updated_at, t.slug \
         FROM local_credential lc \
         JOIN app_user u ON u.id = lc.user_id \
         JOIN tenant t ON t.id = u.tenant_id \
         WHERE lower(lc.username) = lower($1)",
    )
    .bind(username)
    .fetch_optional(pool)
    .await?
    {
        if existing.8 != tenant_slug || !existing.5 {
            return Err(IdentityError::Conflict(
                "local administrator username is already in use".to_owned(),
            ));
        }
        return Ok(User {
            id: existing.0,
            tenant_id: existing.1,
            display_name: existing.2,
            email: existing.3,
            status: existing.4,
            is_platform_admin: existing.5,
            created_at: existing.6,
            updated_at: existing.7,
        });
    }

    let password_hash = hash_password(password)?;
    let mut tx = pool.begin().await?;
    let tenant = ensure_tenant_tx(&mut tx, tenant_slug, tenant_name.trim()).await?;
    let user_id = Uuid::now_v7();
    let user = sqlx::query_as::<_, User>(
        "INSERT INTO app_user \
         (id, tenant_id, display_name, email, status, is_platform_admin) \
         VALUES ($1, $2, $3, NULL, 'active', TRUE) \
         RETURNING id, tenant_id, display_name, email, status, is_platform_admin, \
                   created_at, updated_at",
    )
    .bind(user_id)
    .bind(tenant.id)
    .bind(username)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO local_credential (id, user_id, username, password_hash) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(username)
    .bind(password_hash)
    .execute(&mut *tx)
    .await?;

    spaces::ensure_personal_space_tx(&mut tx, tenant.id, user_id, username).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("admin.bootstrap")
            .tenant(tenant.id)
            .actor(user_id)
            .target("user", user_id)
            .metadata(json!({ "username": username, "tenant": tenant.slug })),
    )
    .await?;
    tx.commit().await?;
    Ok(user)
}

fn select_display_name(
    display_name: Option<&str>,
    preferred_username: Option<&str>,
    email: Option<&str>,
    subject: &str,
) -> String {
    let candidate = [display_name, preferred_username, email]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .unwrap_or(subject);
    candidate.chars().take(200).collect()
}

/// Bind an external OIDC identity to a local user projection.
///
/// Existing identities are looked up strictly by `(issuer, subject)`; email
/// is never used to merge accounts. A first-time identity is auto-provisioned
/// only when `auto_provision` is enabled. A per-identity transaction lock
/// prevents duplicate projections under concurrent callbacks.
#[allow(clippy::too_many_arguments)]
pub async fn provision_oidc_user(
    pool: &PgPool,
    provider_id: Uuid,
    tenant_id: Uuid,
    issuer: &str,
    subject: &str,
    email: Option<&str>,
    display_name: Option<&str>,
    preferred_username: Option<&str>,
    auto_provision: bool,
) -> Result<User, IdentityError> {
    let subject = subject.trim();
    if subject.is_empty() {
        return Err(IdentityError::Validation(
            "OIDC subject must not be empty".to_owned(),
        ));
    }
    let email = email
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.chars().count() <= 320);

    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("oidc:{issuer}:{subject}"))
        .execute(&mut *tx)
        .await?;

    if let Some(existing) = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            String,
            Option<String>,
            String,
            bool,
            DateTime<Utc>,
            DateTime<Utc>,
            Uuid,
        ),
    >(
        "SELECT u.id, u.tenant_id, u.display_name, u.email, u.status, \
                u.is_platform_admin, u.created_at, u.updated_at, ei.id \
         FROM external_identity ei \
         JOIN app_user u ON u.id = ei.user_id \
         WHERE ei.issuer = $1 AND ei.subject = $2",
    )
    .bind(issuer)
    .bind(subject)
    .fetch_optional(&mut *tx)
    .await?
    {
        if existing.4 != "active" {
            return Err(IdentityError::Forbidden);
        }
        sqlx::query(
            "UPDATE external_identity \
             SET last_login_at = now(), email = COALESCE($2, email) \
             WHERE id = $1",
        )
        .bind(existing.8)
        .bind(email)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(User {
            id: existing.0,
            tenant_id: existing.1,
            display_name: existing.2,
            email: existing.3,
            status: existing.4,
            is_platform_admin: existing.5,
            created_at: existing.6,
            updated_at: existing.7,
        });
    }

    if !auto_provision {
        return Err(IdentityError::Forbidden);
    }

    let resolved_name = select_display_name(display_name, preferred_username, email, subject);
    let user_id = Uuid::now_v7();
    let user = sqlx::query_as::<_, User>(
        "INSERT INTO app_user \
         (id, tenant_id, display_name, email, status, is_platform_admin) \
         VALUES ($1, $2, $3, $4, 'active', FALSE) \
         RETURNING id, tenant_id, display_name, email, status, is_platform_admin, \
                   created_at, updated_at",
    )
    .bind(user_id)
    .bind(tenant_id)
    .bind(&resolved_name)
    .bind(email)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO external_identity \
         (id, user_id, provider_id, issuer, subject, email, last_login_at) \
         VALUES ($1, $2, $3, $4, $5, $6, now())",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(provider_id)
    .bind(issuer)
    .bind(subject)
    .bind(email)
    .execute(&mut *tx)
    .await?;

    spaces::ensure_personal_space_tx(&mut tx, tenant_id, user_id, &resolved_name).await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("user.oidc_provisioned")
            .tenant(tenant_id)
            .actor(user_id)
            .target("user", user_id)
            .metadata(json!({ "providerId": provider_id, "issuer": issuer })),
    )
    .await?;
    tx.commit().await?;
    Ok(user)
}

async fn create_session_internal(
    pool: &PgPool,
    user_id: Uuid,
    method: AuthMethod,
    emergency_mode_id: Option<Uuid>,
    ttl: Duration,
) -> Result<IssuedSession, IdentityError> {
    let expires_at = validate_session_ttl(ttl)?;
    if method == AuthMethod::Emergency {
        let mode_id = emergency_mode_id.ok_or_else(|| {
            IdentityError::Validation("emergency sessions require an emergency mode".to_owned())
        })?;
        let active = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM emergency_mode \
             WHERE id = $1 AND deactivated_at IS NULL AND expires_at > now())",
        )
        .bind(mode_id)
        .fetch_one(pool)
        .await?;
        if !active {
            return Err(IdentityError::Forbidden);
        }
    } else if emergency_mode_id.is_some() {
        return Err(IdentityError::Validation(
            "only emergency sessions may reference an emergency mode".to_owned(),
        ));
    }

    let mut tx = pool.begin().await?;
    let user = fetch_user(&mut tx, user_id).await?;
    if user.status != "active" {
        return Err(IdentityError::InvalidCredentials);
    }

    let token = random_token("")?;
    let token_hash = hash_token(&token);
    let session = sqlx::query_as::<_, UserSession>(
        "INSERT INTO user_session \
         (id, user_id, emergency_mode_id, token_hash, auth_method, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         RETURNING id, user_id, emergency_mode_id, auth_method, expires_at, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(emergency_mode_id)
    .bind(token_hash)
    .bind(method.as_str())
    .bind(expires_at)
    .fetch_one(&mut *tx)
    .await?;

    audit::record(
        &mut tx,
        &AuditEntry::new("auth.session_created")
            .tenant(user.tenant_id)
            .actor(user_id)
            .target("session", session.id)
            .metadata(json!({ "method": method.as_str() })),
    )
    .await?;
    tx.commit().await?;
    Ok(IssuedSession { token, session })
}

/// Authenticate a local administrator and create a browser session.
pub async fn verify_local_admin_credentials(
    pool: &PgPool,
    username: &str,
    password: &str,
) -> Result<User, IdentityError> {
    if username.len() > 128 || password.len() > 1024 {
        tracing::warn!(%username, "local administrator login rejected: credential length limit");
        return Err(IdentityError::InvalidCredentials);
    }
    let row = sqlx::query_as::<_, (Uuid, String, bool, String)>(
        "SELECT u.id, lc.password_hash, u.is_platform_admin, u.status \
         FROM local_credential lc \
         JOIN app_user u ON u.id = lc.user_id \
         WHERE lower(lc.username) = lower($1) AND lc.disabled_at IS NULL",
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;

    let Some((user_id, password_hash, is_platform_admin, status)) = row else {
        // Keep the Argon2 cost for unknown usernames so response timing does
        // not become a username enumeration oracle.
        drop(hash_password(password));
        tracing::warn!(%username, "local administrator login failed");
        return Err(IdentityError::InvalidCredentials);
    };
    let password_ok = verify_password(password, &password_hash);
    if status != "active" || !is_platform_admin || !password_ok {
        tracing::warn!(%username, "local administrator login failed");
        return Err(IdentityError::InvalidCredentials);
    }
    let mut conn = pool.acquire().await?;
    fetch_user(&mut conn, user_id).await
}

pub async fn login_local_admin(
    pool: &PgPool,
    username: &str,
    password: &str,
    ttl: Duration,
) -> Result<IssuedSession, IdentityError> {
    validate_session_ttl(ttl)?;
    let user = verify_local_admin_credentials(pool, username, password).await?;
    create_session_internal(pool, user.id, AuthMethod::LocalAdmin, None, ttl).await
}

/// Create a browser session for a locally authenticated user (after MFA).
pub async fn create_local_admin_session(
    pool: &PgPool,
    user_id: Uuid,
    ttl: Duration,
) -> Result<IssuedSession, IdentityError> {
    create_session_internal(pool, user_id, AuthMethod::LocalAdmin, None, ttl).await
}

/// Create a browser session for a user authenticated by OIDC.
pub async fn create_oidc_session(
    pool: &PgPool,
    user_id: Uuid,
    ttl: Duration,
) -> Result<IssuedSession, IdentityError> {
    create_session_internal(pool, user_id, AuthMethod::Oidc, None, ttl).await
}

/// Create a session while an emergency mode window is active.
pub async fn create_emergency_session(
    pool: &PgPool,
    user_id: Uuid,
    emergency_mode_id: Uuid,
    ttl: Duration,
) -> Result<IssuedSession, IdentityError> {
    create_session_internal(
        pool,
        user_id,
        AuthMethod::Emergency,
        Some(emergency_mode_id),
        ttl,
    )
    .await
}

#[derive(Debug, FromRow)]
struct SessionAuthRow {
    session_id: Uuid,
    session_method: String,
    emergency_mode_id: Option<Uuid>,
    id: Uuid,
    tenant_id: Uuid,
    display_name: String,
    email: Option<String>,
    status: String,
    is_platform_admin: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Validate a browser session token and return its authenticated user.
pub async fn authenticate_session(
    pool: &PgPool,
    token: &str,
) -> Result<Option<AuthContext>, IdentityError> {
    if token.is_empty() {
        return Ok(None);
    }
    let token_hash = hash_token(token);
    let row = sqlx::query_as::<_, SessionAuthRow>(
        "SELECT s.id AS session_id, s.auth_method AS session_method, \
                s.emergency_mode_id, u.id, u.tenant_id, u.display_name, u.email, \
                u.status, u.is_platform_admin, u.created_at, u.updated_at \
         FROM user_session s \
         JOIN app_user u ON u.id = s.user_id \
         LEFT JOIN emergency_mode em ON em.id = s.emergency_mode_id \
         WHERE s.token_hash = $1 \
           AND s.revoked_at IS NULL \
           AND s.expires_at > now() \
           AND u.status = 'active' \
           AND (s.auth_method <> 'emergency' \
                OR (em.id IS NOT NULL AND em.deactivated_at IS NULL AND em.expires_at > now()))",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let method = AuthMethod::parse_session_method(&row.session_method)?;
    sqlx::query("UPDATE user_session SET last_seen_at = now() WHERE id = $1")
        .bind(row.session_id)
        .execute(pool)
        .await?;
    Ok(Some(AuthContext {
        user: User {
            id: row.id,
            tenant_id: row.tenant_id,
            display_name: row.display_name,
            email: row.email,
            status: row.status,
            is_platform_admin: row.is_platform_admin,
            created_at: row.created_at,
            updated_at: row.updated_at,
        },
        method,
        session_id: Some(row.session_id),
        api_token_id: None,
        emergency_mode_id: row.emergency_mode_id,
        api_scopes: None,
        api_token_expires_at: None,
    }))
}

#[derive(Debug, Clone, FromRow)]
pub struct ActiveSession {
    pub id: Uuid,
    pub auth_method: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// List active (non-revoked, non-expired) browser sessions for a user.
pub async fn list_active_sessions(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<ActiveSession>, IdentityError> {
    let sessions = sqlx::query_as::<_, ActiveSession>(
        "SELECT id, auth_method, created_at, last_seen_at, expires_at \
         FROM user_session \
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now() \
         ORDER BY last_seen_at DESC, created_at DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(sessions)
}

/// Revoke one session owned by the user. Returns false when not found/owned.
pub async fn revoke_session_by_id(
    pool: &PgPool,
    user_id: Uuid,
    session_id: Uuid,
    actor_id: Uuid,
    tenant_id: Uuid,
) -> Result<bool, IdentityError> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE user_session SET revoked_at = now() \
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(session_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() > 0 {
        audit::record(
            &mut tx,
            &AuditEntry::new("auth.session_revoked")
                .tenant(tenant_id)
                .actor(actor_id)
                .target("session", session_id),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(result.rows_affected() > 0)
}

/// Revoke all active sessions for the user except the current one.
pub async fn revoke_other_sessions(
    pool: &PgPool,
    user_id: Uuid,
    keep_session_id: Uuid,
    actor_id: Uuid,
    tenant_id: Uuid,
) -> Result<u64, IdentityError> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE user_session SET revoked_at = now() \
         WHERE user_id = $1 AND id <> $2 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(user_id)
    .bind(keep_session_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() > 0 {
        audit::record(
            &mut tx,
            &AuditEntry::new("auth.sessions_revoked")
                .tenant(tenant_id)
                .actor(actor_id)
                .metadata(json!({ "revokedCount": result.rows_affected() })),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(result.rows_affected())
}

/// Revoke one session by its opaque token.
pub async fn revoke_session(pool: &PgPool, token: &str) -> Result<bool, IdentityError> {
    let result = sqlx::query(
        "UPDATE user_session SET revoked_at = now() \
         WHERE token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(hash_token(token))
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

fn validate_api_scopes(scopes: &[String]) -> Result<Vec<String>, IdentityError> {
    if scopes.is_empty() || scopes.len() > 32 {
        return Err(IdentityError::Validation(
            "an API token must have between 1 and 32 scopes".to_owned(),
        ));
    }
    let mut unique = BTreeSet::new();
    for scope in scopes {
        let valid = (1..=64).contains(&scope.len())
            && scope.chars().all(|ch| {
                ch.is_ascii_lowercase()
                    || ch.is_ascii_digit()
                    || matches!(ch, ':' | '_' | '-' | '.' | '*')
            });
        if !valid {
            return Err(IdentityError::Validation(format!(
                "invalid API token scope: {scope}"
            )));
        }
        if !unique.insert(scope.clone()) {
            return Err(IdentityError::Validation(format!(
                "duplicate API token scope: {scope}"
            )));
        }
    }
    Ok(unique.into_iter().collect())
}

/// Issue an API token. The plaintext token is returned exactly once.
pub async fn create_api_token(
    pool: &PgPool,
    user_id: Uuid,
    name: &str,
    scopes: &[String],
    expires_at: Option<DateTime<Utc>>,
) -> Result<IssuedApiToken, IdentityError> {
    let mut tx = pool.begin().await?;
    let issued = create_api_token_in_tx(&mut tx, user_id, name, scopes, expires_at).await?;
    tx.commit().await?;
    Ok(issued)
}

/// Issue an API token inside an existing transaction (used by the CLI device
/// authorization exchange so approval consumption and token creation are
/// atomic and one-time).
pub(crate) async fn create_api_token_in_tx(
    conn: &mut PgConnection,
    user_id: Uuid,
    name: &str,
    scopes: &[String],
    expires_at: Option<DateTime<Utc>>,
) -> Result<IssuedApiToken, IdentityError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 128 {
        return Err(IdentityError::Validation(
            "API token name must be 1-128 characters".to_owned(),
        ));
    }
    let scopes = validate_api_scopes(scopes)?;
    if expires_at.is_some_and(|expiry| expiry <= Utc::now()) {
        return Err(IdentityError::Validation(
            "API token expiry must be in the future".to_owned(),
        ));
    }

    let user = fetch_user(conn, user_id).await?;
    if user.status != "active" {
        return Err(IdentityError::Forbidden);
    }

    let token = random_token("cf_")?;
    let token_prefix: String = token.chars().take(10).collect();
    let token_hash = hash_token(&token);
    let record = sqlx::query_as::<_, ApiTokenRecord>(
        "INSERT INTO api_token \
         (id, user_id, name, token_prefix, token_hash, scopes, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         RETURNING id, user_id, name, token_prefix, scopes, \
                   expires_at, revoked_at, last_used_at, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(name)
    .bind(&token_prefix)
    .bind(&token_hash)
    .bind(&scopes)
    .bind(expires_at)
    .fetch_one(&mut *conn)
    .await?;

    audit::record(
        conn,
        &AuditEntry::new("api_token.created")
            .tenant(user.tenant_id)
            .actor(user_id)
            .target("api_token", record.id)
            .metadata(json!({ "name": name, "scopes": scopes, "prefix": token_prefix })),
    )
    .await?;
    Ok(IssuedApiToken {
        token,
        record: record.metadata(),
    })
}

/// Authenticate an API token, optionally requiring a scope.
pub async fn authenticate_api_token(
    pool: &PgPool,
    token: &str,
    required_scope: Option<&str>,
) -> Result<Option<AuthContext>, IdentityError> {
    if token.is_empty() {
        return Ok(None);
    }
    let token_hash = hash_token(token);
    let record = sqlx::query_as::<_, ApiTokenRecord>(
        "SELECT id, user_id, name, token_prefix, scopes, \
                expires_at, revoked_at, last_used_at, created_at \
         FROM api_token \
         WHERE token_hash = $1 \
           AND revoked_at IS NULL \
           AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    let Some(record) = record else {
        return Ok(None);
    };
    if let Some(required) = required_scope
        && !record
            .scopes
            .iter()
            .any(|scope| scope == required || scope == "*")
    {
        return Ok(None);
    }

    let mut tx = pool.begin().await?;
    let user = fetch_user(&mut tx, record.user_id).await?;
    if user.status != "active" {
        return Ok(None);
    }
    sqlx::query("UPDATE api_token SET last_used_at = now() WHERE id = $1")
        .bind(record.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Some(AuthContext {
        user,
        method: AuthMethod::ApiToken,
        session_id: None,
        api_token_id: Some(record.id),
        emergency_mode_id: None,
        api_scopes: Some(record.scopes),
        api_token_expires_at: record.expires_at,
    }))
}

/// List API token metadata without ever exposing hashes or plaintext.
pub async fn list_api_tokens(pool: &PgPool, user_id: Uuid) -> Result<Vec<ApiToken>, IdentityError> {
    let tokens = sqlx::query_as::<_, ApiToken>(
        "SELECT id, user_id, name, token_prefix, scopes, expires_at, \
                revoked_at, last_used_at, created_at \
         FROM api_token WHERE user_id = $1 ORDER BY created_at DESC, id DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(tokens)
}

/// Revoke one API token owned by the user.
pub async fn revoke_api_token(
    pool: &PgPool,
    user_id: Uuid,
    token_id: Uuid,
) -> Result<bool, IdentityError> {
    let mut tx = pool.begin().await?;
    let user = fetch_user(&mut tx, user_id).await?;
    let result = sqlx::query(
        "UPDATE api_token SET revoked_at = now() \
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(token_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    let revoked = result.rows_affected() > 0;
    if revoked {
        audit::record(
            &mut tx,
            &AuditEntry::new("api_token.revoked")
                .tenant(user.tenant_id)
                .actor(user_id)
                .target("api_token", token_id),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(revoked)
}

/// Activate a bounded emergency window. Only an active local administrator
/// can activate it; activation is audited with critical severity metadata.
pub async fn activate_emergency_mode(
    pool: &PgPool,
    actor_id: Uuid,
    reason: &str,
    ttl: Duration,
) -> Result<EmergencyMode, IdentityError> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(IdentityError::Validation(
            "emergency reason must be 1-500 characters".to_owned(),
        ));
    }
    if ttl < Duration::minutes(5) || ttl > Duration::hours(24) {
        return Err(IdentityError::Validation(
            "emergency mode duration must be between 5 minutes and 24 hours".to_owned(),
        ));
    }
    let expires_at = Utc::now()
        .checked_add_signed(ttl)
        .ok_or_else(|| IdentityError::Validation("emergency duration is too large".to_owned()))?;

    let mut tx = pool.begin().await?;
    let actor = fetch_user(&mut tx, actor_id).await?;
    if actor.status != "active" || !actor.is_platform_admin {
        return Err(IdentityError::Forbidden);
    }
    let has_local_admin = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM local_credential \
         WHERE user_id = $1 AND disabled_at IS NULL)",
    )
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await?;
    if !has_local_admin {
        return Err(IdentityError::Forbidden);
    }

    // Close expired windows first so a new bounded window can start.
    sqlx::query(
        "UPDATE emergency_mode SET deactivated_at = expires_at \
         WHERE deactivated_at IS NULL AND expires_at <= now()",
    )
    .execute(&mut *tx)
    .await?;

    let open = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM emergency_mode WHERE deactivated_at IS NULL)",
    )
    .fetch_one(&mut *tx)
    .await?;
    if open {
        return Err(IdentityError::Conflict(
            "emergency mode is already active".to_owned(),
        ));
    }

    let mode = sqlx::query_as::<_, EmergencyMode>(
        "INSERT INTO emergency_mode \
         (id, tenant_id, activated_by, reason, activated_at, expires_at) \
         VALUES ($1, $2, $3, $4, now(), $5) \
         RETURNING id, tenant_id, activated_by, reason, activated_at, \
                   expires_at, deactivated_at, deactivated_by",
    )
    .bind(Uuid::now_v7())
    .bind(actor.tenant_id)
    .bind(actor_id)
    .bind(reason)
    .bind(expires_at)
    .fetch_one(&mut *tx)
    .await?;

    audit::record(
        &mut tx,
        &AuditEntry::new("emergency.activated")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("emergency_mode", mode.id)
            .metadata(json!({
                "severity": "critical",
                "reason": mode.reason,
                "expiresAt": mode.expires_at,
            })),
    )
    .await?;
    tx.commit().await?;
    Ok(mode)
}

/// Deactivate the active emergency window and revoke its sessions.
pub async fn deactivate_emergency_mode(
    pool: &PgPool,
    actor_id: Uuid,
) -> Result<EmergencyMode, IdentityError> {
    let mut tx = pool.begin().await?;
    let actor = fetch_user(&mut tx, actor_id).await?;
    if actor.status != "active" || !actor.is_platform_admin {
        return Err(IdentityError::Forbidden);
    }
    let has_local_admin = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM local_credential \
         WHERE user_id = $1 AND disabled_at IS NULL)",
    )
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await?;
    if !has_local_admin {
        return Err(IdentityError::Forbidden);
    }

    let mode = sqlx::query_as::<_, EmergencyMode>(
        "UPDATE emergency_mode \
         SET deactivated_at = now(), deactivated_by = $1 \
         WHERE deactivated_at IS NULL \
         RETURNING id, tenant_id, activated_by, reason, activated_at, \
                   expires_at, deactivated_at, deactivated_by",
    )
    .bind(actor_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(IdentityError::NotFound)?;

    sqlx::query(
        "UPDATE user_session SET revoked_at = now() \
         WHERE emergency_mode_id = $1 AND revoked_at IS NULL",
    )
    .bind(mode.id)
    .execute(&mut *tx)
    .await?;

    audit::record(
        &mut tx,
        &AuditEntry::new("emergency.deactivated")
            .tenant(actor.tenant_id)
            .actor(actor_id)
            .target("emergency_mode", mode.id)
            .metadata(json!({ "severity": "critical" })),
    )
    .await?;
    tx.commit().await?;
    Ok(mode)
}

/// Return the currently active non-expired emergency window, if any.
pub async fn active_emergency_mode(pool: &PgPool) -> Result<Option<EmergencyMode>, IdentityError> {
    Ok(sqlx::query_as::<_, EmergencyMode>(
        "SELECT id, tenant_id, activated_by, reason, activated_at, \
                expires_at, deactivated_at, deactivated_by \
         FROM emergency_mode \
         WHERE deactivated_at IS NULL AND expires_at > now() \
         ORDER BY activated_at DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?)
}
