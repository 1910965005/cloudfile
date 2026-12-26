//! RFC 8628 device authorization flow for `cloudfile-cli login`.
//!
//! Only SHA-256 hashes of the device code and user code are persisted. The
//! plaintext API token is created atomically when the CLI exchanges an
//! approved device code and is returned exactly once.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    identity::{self, IdentityError},
};

pub const DEVICE_CODE_TTL_SECONDS: i64 = 600;
pub const DEVICE_POLL_INTERVAL_SECONDS: i64 = 5;
pub const CLI_TOKEN_TTL_DAYS: i64 = 30;
pub const CLI_SCOPE_READ: &str = "spaces:read";
pub const CLI_SCOPE_WRITE: &str = "spaces:write";

const USER_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug)]
pub enum DeviceAuthError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
    Crypto(String),
    Expired,
    Pending,
    SlowDown,
    AccessDenied,
    InvalidGrant,
}

impl From<sqlx::Error> for DeviceAuthError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<IdentityError> for DeviceAuthError {
    fn from(error: IdentityError) -> Self {
        match error {
            IdentityError::Database(error) => Self::Database(error),
            IdentityError::Validation(message) => Self::Validation(message),
            IdentityError::NotFound => Self::InvalidGrant,
            IdentityError::Forbidden => Self::Forbidden,
            IdentityError::Conflict(message) => Self::Conflict(message),
            IdentityError::Crypto(message) => Self::Crypto(message),
            IdentityError::InvalidCredentials => Self::InvalidGrant,
        }
    }
}

impl std::fmt::Display for DeviceAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("device authorization request not found"),
            Self::Forbidden => f.write_str("user is not allowed to authorize a device"),
            Self::Conflict(message) => f.write_str(message),
            Self::Crypto(message) => f.write_str(message),
            Self::Expired => f.write_str("device authorization expired"),
            Self::Pending => f.write_str("authorization is still pending"),
            Self::SlowDown => f.write_str("polling too quickly"),
            Self::AccessDenied => f.write_str("device authorization was denied"),
            Self::InvalidGrant => f.write_str("invalid or already used device code"),
        }
    }
}

impl std::error::Error for DeviceAuthError {}

#[derive(Debug, Clone)]
pub struct DeviceAuthorization {
    pub device_code: String,
    pub user_code: String,
    pub expires_in: i64,
    pub interval: i64,
}

#[derive(Debug, Clone)]
pub struct DeviceLookup {
    pub user_code: String,
    pub client_name: String,
    pub scopes: Vec<String>,
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct DeviceDecision {
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct DeviceToken {
    pub token: String,
    pub expires_at: DateTime<Utc>,
    pub scopes: Vec<String>,
    pub token_prefix: String,
    pub name: String,
}

#[derive(Debug, FromRow)]
struct DeviceLookupRow {
    client_name: String,
    scopes: Vec<String>,
    status: String,
    expires_at: DateTime<Utc>,
    decided_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct DeviceDecisionRow {
    id: Uuid,
    client_name: String,
    scopes: Vec<String>,
    status: String,
    expires_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct DeviceExchangeRow {
    id: Uuid,
    client_name: String,
    scopes: Vec<String>,
    status: String,
    user_id: Option<Uuid>,
    interval_seconds: i32,
    last_polled_at: Option<DateTime<Utc>>,
    expires_at: DateTime<Utc>,
}

fn random_bytes(len: usize) -> Result<Vec<u8>, DeviceAuthError> {
    let mut bytes = vec![0_u8; len];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| DeviceAuthError::Crypto(format!("random generation failed: {error}")))?;
    Ok(bytes)
}

fn generate_device_code() -> Result<String, DeviceAuthError> {
    Ok(format!("dc_{}", URL_SAFE_NO_PAD.encode(random_bytes(32)?)))
}

fn generate_user_code() -> Result<String, DeviceAuthError> {
    let bytes = random_bytes(8)?;
    let mut raw = String::with_capacity(8);
    for byte in bytes {
        raw.push(USER_CODE_ALPHABET[(byte as usize) % USER_CODE_ALPHABET.len()] as char);
    }
    Ok(format!("{}-{}", &raw[..4], &raw[4..]))
}

/// Normalize a user code to canonical `ABCD-EFGH` form. Returns `None` for
/// malformed input so callers can answer with a uniform not-found error.
pub fn normalize_user_code(input: &str) -> Option<String> {
    let cleaned: String = input
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '-')
        .map(|ch| ch.to_ascii_uppercase())
        .collect();
    if cleaned.len() != 8
        || !cleaned
            .bytes()
            .all(|byte| USER_CODE_ALPHABET.contains(&byte))
    {
        return None;
    }
    Some(format!("{}-{}", &cleaned[..4], &cleaned[4..]))
}

fn validate_client_name(input: &str) -> Result<String, DeviceAuthError> {
    let trimmed = input.trim();
    let name = if trimmed.is_empty() {
        "cloudfile-cli"
    } else {
        trimmed
    };
    if name.chars().count() > 128 {
        return Err(DeviceAuthError::Validation(
            "clientName must be between 1 and 128 characters".to_owned(),
        ));
    }
    Ok(name.to_owned())
}

fn validate_scopes(scopes: &[String]) -> Result<Vec<String>, DeviceAuthError> {
    if scopes.is_empty() {
        return Ok(vec![CLI_SCOPE_READ.to_owned(), CLI_SCOPE_WRITE.to_owned()]);
    }
    let mut unique = std::collections::BTreeSet::new();
    for scope in scopes {
        if !matches!(scope.as_str(), CLI_SCOPE_READ | CLI_SCOPE_WRITE) {
            return Err(DeviceAuthError::Validation(format!(
                "unsupported device scope: {scope}"
            )));
        }
        unique.insert(scope.clone());
    }
    Ok(unique.into_iter().collect())
}

/// Create a pending device authorization request.
pub async fn authorize(
    pool: &PgPool,
    client_name: &str,
    scopes: &[String],
) -> Result<DeviceAuthorization, DeviceAuthError> {
    let client_name = validate_client_name(client_name)?;
    let scopes = validate_scopes(scopes)?;
    let device_code = generate_device_code()?;
    let user_code = generate_user_code()?;
    let now = Utc::now();
    let expires_at = now + Duration::seconds(DEVICE_CODE_TTL_SECONDS);

    // Opportunistic cleanup; the table stays small and expired rows are never
    // accepted by lookup/exchange even before cleanup.
    sqlx::query("DELETE FROM cli_device_auth WHERE expires_at < now() - interval '1 day'")
        .execute(pool)
        .await?;

    sqlx::query(
        "INSERT INTO cli_device_auth \
         (id, device_code_hash, user_code_hash, client_name, scopes, status, \
          interval_seconds, expires_at, created_at) \
         VALUES ($1, $2, $3, $4, $5, 'pending', $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(identity::hash_token(&device_code))
    .bind(identity::hash_token(&user_code))
    .bind(&client_name)
    .bind(&scopes)
    .bind(DEVICE_POLL_INTERVAL_SECONDS as i32)
    .bind(expires_at)
    .bind(now)
    .execute(pool)
    .await?;

    Ok(DeviceAuthorization {
        device_code,
        user_code,
        expires_in: DEVICE_CODE_TTL_SECONDS,
        interval: DEVICE_POLL_INTERVAL_SECONDS,
    })
}

/// Look up a device request for the browser approval page.
pub async fn lookup(pool: &PgPool, user_code: &str) -> Result<DeviceLookup, DeviceAuthError> {
    let canonical = normalize_user_code(user_code).ok_or(DeviceAuthError::NotFound)?;
    let row = sqlx::query_as::<_, DeviceLookupRow>(
        "SELECT client_name, scopes, status, expires_at, decided_at \
         FROM cli_device_auth WHERE user_code_hash = $1",
    )
    .bind(identity::hash_token(&canonical))
    .fetch_optional(pool)
    .await?
    .ok_or(DeviceAuthError::NotFound)?;
    let status = if row.expires_at <= Utc::now() {
        "expired".to_owned()
    } else {
        row.status
    };
    Ok(DeviceLookup {
        user_code: canonical,
        client_name: row.client_name,
        scopes: row.scopes,
        status,
        expires_at: row.expires_at,
        decided_at: row.decided_at,
    })
}

/// Approve or deny a pending device request as the signed-in user.
pub async fn decide(
    pool: &PgPool,
    user_id: Uuid,
    tenant_id: Uuid,
    user_code: &str,
    approve: bool,
) -> Result<DeviceDecision, DeviceAuthError> {
    let canonical = normalize_user_code(user_code).ok_or(DeviceAuthError::NotFound)?;
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, DeviceDecisionRow>(
        "SELECT id, client_name, scopes, status, expires_at \
         FROM cli_device_auth WHERE user_code_hash = $1 FOR UPDATE",
    )
    .bind(identity::hash_token(&canonical))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DeviceAuthError::NotFound)?;
    if row.expires_at <= Utc::now() {
        return Err(DeviceAuthError::Expired);
    }
    if row.status != "pending" {
        return Err(DeviceAuthError::Conflict(
            "device authorization is no longer pending".to_owned(),
        ));
    }
    let status = if approve { "approved" } else { "denied" };
    sqlx::query(
        "UPDATE cli_device_auth \
         SET status = $2, user_id = $3, decided_at = now() \
         WHERE id = $1",
    )
    .bind(row.id)
    .bind(status)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;

    let action = if approve {
        "device.authorized"
    } else {
        "device.denied"
    };
    audit::record(
        &mut tx,
        &AuditEntry::new(action)
            .tenant(tenant_id)
            .actor(user_id)
            .target("cli_device_auth", row.id)
            .metadata(json!({ "clientName": row.client_name, "scopes": row.scopes })),
    )
    .await?;
    tx.commit().await?;
    Ok(DeviceDecision {
        status: status.to_owned(),
    })
}

/// Exchange a device code. Pending and slow-down responses commit the poll
/// timestamp; approved requests atomically create the API token and consume
/// the code in one transaction.
pub async fn exchange(pool: &PgPool, device_code: &str) -> Result<DeviceToken, DeviceAuthError> {
    let device_code = device_code.trim();
    if device_code.is_empty() || device_code.len() > 512 {
        return Err(DeviceAuthError::InvalidGrant);
    }
    let code_hash = identity::hash_token(device_code);
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, DeviceExchangeRow>(
        "SELECT id, client_name, scopes, status, user_id, interval_seconds, \
                last_polled_at, expires_at \
         FROM cli_device_auth WHERE device_code_hash = $1 FOR UPDATE",
    )
    .bind(code_hash)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DeviceAuthError::InvalidGrant)?;

    if row.expires_at <= Utc::now() {
        return Err(DeviceAuthError::Expired);
    }
    match row.status.as_str() {
        "pending" => {
            if let Some(last_polled) = row.last_polled_at
                && Utc::now().signed_duration_since(last_polled)
                    < Duration::seconds(row.interval_seconds as i64)
            {
                return Err(DeviceAuthError::SlowDown);
            }
            sqlx::query("UPDATE cli_device_auth SET last_polled_at = now() WHERE id = $1")
                .bind(row.id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Err(DeviceAuthError::Pending)
        }
        "denied" => Err(DeviceAuthError::AccessDenied),
        "consumed" => Err(DeviceAuthError::InvalidGrant),
        "approved" => {
            let user_id = row.user_id.ok_or(DeviceAuthError::InvalidGrant)?;
            let expires_at = Utc::now() + Duration::days(CLI_TOKEN_TTL_DAYS);
            let issued = identity::create_api_token_in_tx(
                &mut tx,
                user_id,
                &row.client_name,
                &row.scopes,
                Some(expires_at),
            )
            .await?;
            sqlx::query(
                "UPDATE cli_device_auth \
                 SET status = 'consumed', consumed_at = now() \
                 WHERE id = $1",
            )
            .bind(row.id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(DeviceToken {
                token: issued.token,
                expires_at: issued.record.expires_at.unwrap_or(expires_at),
                scopes: issued.record.scopes,
                token_prefix: issued.record.token_prefix,
                name: issued.record.name,
            })
        }
        _ => Err(DeviceAuthError::InvalidGrant),
    }
}
