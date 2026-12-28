//! TOTP two-factor authentication (v0.5.0 M20).
//!
//! Secrets are encrypted at rest with AES-256-GCM using
//! `CLOUDFILE_TOTP_ENCRYPTION_KEY`; recovery codes and MFA challenge tokens are
//! stored as SHA-256 hashes only.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chrono::{DateTime, Duration, Utc};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    identity,
};

const SECRET_BYTES: usize = 20;
const RECOVERY_CODE_COUNT: usize = 10;
const CHALLENGE_MINUTES: i64 = 5;
const TOTP_PERIOD_SECONDS: i64 = 30;
const MAX_CHALLENGE_FAILURES: i32 = 5;
const AEAD_AAD: &[u8] = b"cloudfile-totp-v1";

#[derive(Debug)]
pub enum TotpError {
    Database(sqlx::Error),
    Validation(String),
    InvalidCode,
    Expired,
    RateLimited(u64),
    SetupExpired,
    Conflict(String),
    NotFound,
    Forbidden,
    Config(String),
}

impl From<sqlx::Error> for TotpError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

fn random_bytes(len: usize) -> Result<Vec<u8>, TotpError> {
    let mut bytes = vec![0_u8; len];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| TotpError::Config("random source unavailable".to_owned()))?;
    Ok(bytes)
}

pub fn feature_enabled() -> bool {
    std::env::var("CLOUDFILE_TOTP_ENABLED")
        .ok()
        .map(|value| {
            !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "off" | "no"
            )
        })
        .unwrap_or(true)
}

fn configured_window() -> i64 {
    std::env::var("CLOUDFILE_TOTP_WINDOW")
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
        .filter(|value| (0..=2).contains(value))
        .unwrap_or(1)
}

pub fn configured() -> bool {
    encryption_key().is_ok()
}

fn encryption_key() -> Result<[u8; 32], TotpError> {
    let raw = std::env::var("CLOUDFILE_TOTP_ENCRYPTION_KEY")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            TotpError::Config(
                "CLOUDFILE_TOTP_ENCRYPTION_KEY is required when TOTP is enabled; set CLOUDFILE_TOTP_ENABLED=false to temporarily disable TOTP, or configure the 32-byte key"
                    .to_owned(),
            )
        })?;
    let bytes = STANDARD
        .decode(raw.as_bytes())
        .or_else(|_| URL_SAFE_NO_PAD.decode(raw.as_bytes()))
        .or_else(|_| {
            if raw.len() == 64 && raw.chars().all(|ch| ch.is_ascii_hexdigit()) {
                (0..32)
                    .map(|index| u8::from_str_radix(&raw[index * 2..index * 2 + 2], 16))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| base64::DecodeError::InvalidByte(0, 0))
            } else {
                Err(base64::DecodeError::InvalidLength(raw.len()))
            }
        })
        .map_err(|_| {
            TotpError::Config(
                "CLOUDFILE_TOTP_ENCRYPTION_KEY must be a 32-byte key (base64 or 64-char hex); set CLOUDFILE_TOTP_ENABLED=false to temporarily disable TOTP"
                    .to_owned(),
            )
        })?;
    bytes.try_into().map_err(|_| {
        TotpError::Config(
            "CLOUDFILE_TOTP_ENCRYPTION_KEY must decode to exactly 32 bytes".to_owned(),
        )
    })
}

fn encrypt_secret(secret: &str) -> Result<String, TotpError> {
    let key = encryption_key()?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key)
        .map_err(|_| TotpError::Config("failed to initialize TOTP encryption".to_owned()))?;
    let less_safe = LessSafeKey::new(unbound);
    let nonce_bytes = random_bytes(12)?;
    let nonce = Nonce::assume_unique_for_key(
        nonce_bytes
            .as_slice()
            .try_into()
            .map_err(|_| TotpError::Config("invalid nonce".to_owned()))?,
    );
    let mut in_out = secret.as_bytes().to_vec();
    less_safe
        .seal_in_place_append_tag(nonce, Aad::from(AEAD_AAD), &mut in_out)
        .map_err(|_| TotpError::Config("failed to encrypt TOTP secret".to_owned()))?;
    Ok(format!(
        "v1:{}:{}",
        URL_SAFE_NO_PAD.encode(nonce_bytes),
        URL_SAFE_NO_PAD.encode(in_out)
    ))
}

fn decrypt_secret(ciphertext: &str) -> Result<String, TotpError> {
    let key = encryption_key()?;
    let mut parts = ciphertext.split(':');
    if parts.next() != Some("v1") {
        return Err(TotpError::Config(
            "unsupported TOTP secret format".to_owned(),
        ));
    }
    let nonce_raw = parts
        .next()
        .ok_or_else(|| TotpError::Config("invalid TOTP secret".to_owned()))?;
    let data_raw = parts
        .next()
        .ok_or_else(|| TotpError::Config("invalid TOTP secret".to_owned()))?;
    let nonce_bytes = URL_SAFE_NO_PAD
        .decode(nonce_raw)
        .map_err(|_| TotpError::Config("invalid TOTP nonce".to_owned()))?;
    let mut data = URL_SAFE_NO_PAD
        .decode(data_raw)
        .map_err(|_| TotpError::Config("invalid TOTP ciphertext".to_owned()))?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key)
        .map_err(|_| TotpError::Config("failed to initialize TOTP decryption".to_owned()))?;
    let less_safe = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(
        nonce_bytes
            .as_slice()
            .try_into()
            .map_err(|_| TotpError::Config("invalid TOTP nonce length".to_owned()))?,
    );
    let plain = less_safe
        .open_in_place(nonce, Aad::from(AEAD_AAD), &mut data)
        .map_err(|_| {
            TotpError::Config(
                "CLOUDFILE_TOTP_ENCRYPTION_KEY cannot decrypt existing TOTP secrets; restore the previous key or set CLOUDFILE_TOTP_ENABLED=false to temporarily disable TOTP and re-enroll users"
                    .to_owned(),
            )
        })?;
    String::from_utf8(plain.to_vec())
        .map_err(|_| TotpError::Config("invalid TOTP secret encoding".to_owned()))
}

/// Fail fast on missing/invalid/changed TOTP key when any TOTP secret exists.
pub async fn validate_startup(pool: &PgPool) -> Result<(), String> {
    if !feature_enabled() {
        tracing::warn!("TOTP is disabled by CLOUDFILE_TOTP_ENABLED=false");
        return Ok(());
    }
    let _key = encryption_key().map_err(|error| match error {
        TotpError::Config(message) => message,
        _ => "TOTP configuration error".to_owned(),
    })?;
    let ciphertexts: Vec<String> =
        sqlx::query_scalar("SELECT secret_ciphertext FROM user_totp")
            .fetch_all(pool)
            .await
            .map_err(|error| format!("failed to verify TOTP storage: {error}"))?;
    for ciphertext in ciphertexts {
        decrypt_secret(&ciphertext).map_err(|error| match error {
            TotpError::Config(message) => message,
            _ => "TOTP key verification failed".to_owned(),
        })?;
    }
    Ok(())
}

fn base32_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut output = String::new();
    let mut buffer: u32 = 0;
    let mut bits = 0_u32;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            output.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        output.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    output
}

fn base32_decode(value: &str) -> Result<Vec<u8>, TotpError> {
    let mut output = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0_u32;
    for ch in value.chars() {
        let ch = ch.to_ascii_uppercase();
        if ch == '=' || ch.is_whitespace() {
            continue;
        }
        let digit = match ch {
            'A'..='Z' => ch as u32 - 'A' as u32,
            '2'..='7' => ch as u32 - '2' as u32 + 26,
            _ => return Err(TotpError::Validation("invalid TOTP secret".to_owned())),
        };
        buffer = (buffer << 5) | digit;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            output.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Ok(output)
}

fn hotp(secret: &str, counter: i64) -> Result<u32, TotpError> {
    let key_bytes = base32_decode(secret)?;
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &key_bytes);
    let tag = hmac::sign(&key, &counter.to_be_bytes());
    let digest = tag.as_ref();
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let binary = (u32::from(digest[offset] & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    Ok(binary % 1_000_000)
}

fn verify_code_at(secret: &str, code: &str, timestamp: i64, window: i64) -> Option<i64> {
    let code = code.trim();
    if code.len() != 6 || !code.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let expected = code.parse::<u32>().ok()?;
    let current_step = timestamp / TOTP_PERIOD_SECONDS;
    for delta in -window..=window {
        let step = current_step + delta;
        if step >= 0 && hotp(secret, step).ok()? == expected {
            return Some(step);
        }
    }
    None
}

pub fn current_code_for_test(secret: &str, timestamp: i64) -> String {
    let step = timestamp / TOTP_PERIOD_SECONDS;
    format!("{:06}", hotp(secret, step).unwrap_or(0))
}

fn now_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn hash_code(code: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(code.trim().as_bytes()))
}

fn normalize_recovery(code: &str) -> String {
    code.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

fn format_recovery_code(raw: &str) -> String {
    raw.as_bytes()
        .chunks(4)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("-")
}

fn generate_recovery_codes() -> Result<Vec<String>, TotpError> {
    let mut codes = Vec::with_capacity(RECOVERY_CODE_COUNT);
    for _ in 0..RECOVERY_CODE_COUNT {
        let raw = base32_encode(&random_bytes(16)?);
        codes.push(format_recovery_code(&raw));
    }
    Ok(codes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TotpStatus {
    pub enabled: bool,
    pub enabled_at: Option<DateTime<Utc>>,
    pub recovery_codes_remaining: i64,
}

#[derive(Debug, FromRow)]
struct TotpRow {
    secret_ciphertext: String,
    enabled: bool,
    last_used_step: Option<i64>,
}

#[derive(Debug, FromRow)]
struct PendingTotpRow {
    secret_ciphertext: String,
    enabled: bool,
    setup_started_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct ChallengeRow {
    id: Uuid,
    tenant_id: Uuid,
    user_id: Uuid,
    auth_method: String,
    expires_at: DateTime<Utc>,
    failed_attempts: i32,
}

pub async fn status(pool: &PgPool, user_id: Uuid) -> Result<TotpStatus, TotpError> {
    let row: Option<(bool, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT enabled, enabled_at FROM user_totp WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_totp_recovery_code WHERE user_id = $1 AND used_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(TotpStatus {
        enabled: row.as_ref().is_some_and(|(enabled, _)| *enabled),
        enabled_at: row.and_then(|(_, at)| at),
        recovery_codes_remaining: if feature_enabled() { remaining } else { 0 },
    })
}

pub async fn is_enabled(pool: &PgPool, user_id: Uuid) -> Result<bool, TotpError> {
    if !feature_enabled() {
        return Ok(false);
    }
    let enabled: Option<bool> =
        sqlx::query_scalar("SELECT enabled FROM user_totp WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(enabled.unwrap_or(false))
}

pub async fn setup(
    pool: &PgPool,
    user_id: Uuid,
    tenant_id: Uuid,
    label: &str,
) -> Result<(String, String, DateTime<Utc>), TotpError> {
    if !feature_enabled() {
        return Err(TotpError::Forbidden);
    }
    let secret = base32_encode(&random_bytes(SECRET_BYTES)?);
    let ciphertext = encrypt_secret(&secret)?;
    let started_at = Utc::now();
    let expires_at = started_at + Duration::minutes(CHALLENGE_MINUTES);
    let mut tx = pool.begin().await?;
    let existing = sqlx::query_as::<_, TotpRow>(
        "SELECT secret_ciphertext, enabled, last_used_step \
         FROM user_totp WHERE user_id = $1 FOR UPDATE",
    )
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    if existing.as_ref().is_some_and(|row| row.enabled) {
        return Err(TotpError::Conflict("TOTP is already enabled".to_owned()));
    }
    sqlx::query(
        "INSERT INTO user_totp (user_id, tenant_id, secret_ciphertext, enabled, setup_started_at, updated_at) \
         VALUES ($1, $2, $3, FALSE, $4, $4) \
         ON CONFLICT (user_id) DO UPDATE SET \
           tenant_id = EXCLUDED.tenant_id, secret_ciphertext = EXCLUDED.secret_ciphertext, \
           enabled = FALSE, enabled_at = NULL, last_used_step = NULL, \
           setup_started_at = EXCLUDED.setup_started_at, updated_at = EXCLUDED.updated_at",
    )
    .bind(user_id)
    .bind(tenant_id)
    .bind(&ciphertext)
    .bind(started_at)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM user_totp_recovery_code WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("totp.setup_started")
            .tenant(tenant_id)
            .actor(user_id)
            .target("user", user_id),
    )
    .await?;
    tx.commit().await?;
    let issuer = std::env::var("CLOUDFILE_TOTP_ISSUER").unwrap_or_else(|_| "cloudfile".to_owned());
    let otpauth_uri = format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30",
        url::form_urlencoded::byte_serialize(issuer.as_bytes()).collect::<String>(),
        url::form_urlencoded::byte_serialize(label.as_bytes()).collect::<String>(),
        secret,
        url::form_urlencoded::byte_serialize(issuer.as_bytes()).collect::<String>(),
    );
    Ok((secret, otpauth_uri, expires_at))
}

pub async fn enable(pool: &PgPool, user_id: Uuid, code: &str) -> Result<Vec<String>, TotpError> {
    if !feature_enabled() {
        return Err(TotpError::Forbidden);
    }
    let codes = generate_recovery_codes()?;
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, PendingTotpRow>(
        "SELECT secret_ciphertext, enabled, setup_started_at \
         FROM user_totp WHERE user_id = $1 FOR UPDATE",
    )
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| TotpError::Validation("start TOTP setup first".to_owned()))?;
    if row.enabled {
        return Err(TotpError::Conflict("TOTP is already enabled".to_owned()));
    }
    let started_at = row.setup_started_at.ok_or(TotpError::SetupExpired)?;
    if started_at + Duration::minutes(CHALLENGE_MINUTES) <= Utc::now() {
        return Err(TotpError::SetupExpired);
    }
    let secret = decrypt_secret(&row.secret_ciphertext)?;
    let step = verify_code_at(&secret, code, now_timestamp(), configured_window())
        .ok_or(TotpError::InvalidCode)?;
    let tenant_id: Uuid = sqlx::query_scalar("SELECT tenant_id FROM app_user WHERE id = $1")
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE user_totp SET enabled = TRUE, enabled_at = now(), last_used_step = $2, updated_at = now() \
         WHERE user_id = $1",
    )
    .bind(user_id)
    .bind(step)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM user_totp_recovery_code WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    for code in &codes {
        sqlx::query(
            "INSERT INTO user_totp_recovery_code (id, user_id, code_hash) VALUES ($1, $2, $3)",
        )
        .bind(Uuid::now_v7())
        .bind(user_id)
        .bind(hash_code(&normalize_recovery(code)))
        .execute(&mut *tx)
        .await?;
    }
    audit::record(
        &mut tx,
        &AuditEntry::new("totp.enabled")
            .tenant(tenant_id)
            .actor(user_id)
            .target("user", user_id),
    )
    .await?;
    tx.commit().await?;
    Ok(codes)
}

/// Verify and consume a TOTP or recovery code inside the caller's transaction.
async fn verify_second_factor_tx(
    conn: &mut PgConnection,
    user_id: Uuid,
    code: &str,
) -> Result<bool, TotpError> {
    let row = sqlx::query_as::<_, TotpRow>(
        "SELECT secret_ciphertext, enabled, last_used_step \
         FROM user_totp WHERE user_id = $1 FOR UPDATE",
    )
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?
    .filter(|row| row.enabled)
    .ok_or(TotpError::InvalidCode)?;
    let secret = decrypt_secret(&row.secret_ciphertext)?;
    if let Some(step) = verify_code_at(&secret, code, now_timestamp(), configured_window()) {
        if row.last_used_step.is_some_and(|last| step <= last) {
            return Err(TotpError::InvalidCode);
        }
        let updated = sqlx::query(
            "UPDATE user_totp SET last_used_step = $2, updated_at = now() \
             WHERE user_id = $1 AND (last_used_step IS NULL OR last_used_step < $2)",
        )
        .bind(user_id)
        .bind(step)
        .execute(&mut *conn)
        .await?;
        if updated.rows_affected() != 1 {
            return Err(TotpError::InvalidCode);
        }
        return Ok(false);
    }
    let normalized = normalize_recovery(code);
    if normalized.is_empty() {
        return Err(TotpError::InvalidCode);
    }
    let hash = hash_code(&normalized);
    let recovery: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM user_totp_recovery_code \
         WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL \
         LIMIT 1 FOR UPDATE",
    )
    .bind(user_id)
    .bind(&hash)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(recovery_id) = recovery else {
        return Err(TotpError::InvalidCode);
    };
    let updated = sqlx::query(
        "UPDATE user_totp_recovery_code SET used_at = now() WHERE id = $1 AND used_at IS NULL",
    )
    .bind(recovery_id)
    .execute(&mut *conn)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(TotpError::InvalidCode);
    }
    Ok(true)
}

pub async fn disable(pool: &PgPool, user_id: Uuid, code: &str) -> Result<(), TotpError> {
    let mut tx = pool.begin().await?;
    let _ = verify_second_factor_tx(&mut *tx, user_id, code).await?;
    let tenant_id: Uuid = sqlx::query_scalar("SELECT tenant_id FROM app_user WHERE id = $1")
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM user_totp WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM user_totp_recovery_code WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM mfa_challenge WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &AuditEntry::new("totp.disabled")
            .tenant(tenant_id)
            .actor(user_id)
            .target("user", user_id),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn create_challenge(
    pool: &PgPool,
    user_id: Uuid,
    tenant_id: Uuid,
    auth_method: &str,
) -> Result<(String, DateTime<Utc>), TotpError> {
    let token = URL_SAFE_NO_PAD.encode(random_bytes(32)?);
    let expires_at = Utc::now() + Duration::minutes(CHALLENGE_MINUTES);
    sqlx::query(
        "INSERT INTO mfa_challenge (id, tenant_id, user_id, auth_method, token_hash, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant_id)
    .bind(user_id)
    .bind(auth_method)
    .bind(identity::hash_token(&token))
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok((token, expires_at))
}

pub fn hash_challenge_token(token: &str) -> String {
    identity::hash_token(token)
}

pub async fn complete_challenge(
    pool: &PgPool,
    token: &str,
    code: &str,
) -> Result<(Uuid, Uuid, String), TotpError> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, ChallengeRow>(
        "SELECT id, tenant_id, user_id, auth_method, expires_at, failed_attempts \
         FROM mfa_challenge WHERE token_hash = $1 FOR UPDATE",
    )
    .bind(hash_challenge_token(token))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(TotpError::Expired)?;
    if row.expires_at <= Utc::now() {
        sqlx::query("DELETE FROM mfa_challenge WHERE id = $1")
            .bind(row.id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Err(TotpError::Expired);
    }
    let retry_after = (row.expires_at - Utc::now()).num_seconds().max(1) as u64;
    if row.failed_attempts >= MAX_CHALLENGE_FAILURES {
        return Err(TotpError::RateLimited(retry_after));
    }
    match verify_second_factor_tx(&mut *tx, row.user_id, code).await {
        Ok(recovery_used) => {
            if recovery_used {
                audit::record(
                    &mut tx,
                    &AuditEntry::new("totp.recovery_used")
                        .tenant(row.tenant_id)
                        .actor(row.user_id)
                        .target("user", row.user_id),
                )
                .await?;
            }
            sqlx::query("DELETE FROM mfa_challenge WHERE id = $1")
                .bind(row.id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok((row.user_id, row.tenant_id, row.auth_method))
        }
        Err(TotpError::InvalidCode) => {
            let failed_attempts: i32 = sqlx::query_scalar(
                "UPDATE mfa_challenge \
                 SET failed_attempts = failed_attempts + 1, last_failed_at = now() \
                 WHERE id = $1 RETURNING failed_attempts",
            )
            .bind(row.id)
            .fetch_one(&mut *tx)
            .await?;
            audit::record(
                &mut tx,
                &AuditEntry::new("totp.challenge_failed")
                    .tenant(row.tenant_id)
                    .actor(row.user_id)
                    .target("user", row.user_id)
                    .metadata(serde_json::json!({ "challengeId": row.id })),
            )
            .await?;
            tx.commit().await?;
            if failed_attempts >= MAX_CHALLENGE_FAILURES {
                Err(TotpError::RateLimited(retry_after))
            } else {
                Err(TotpError::InvalidCode)
            }
        }
        Err(error) => Err(error),
    }
}

pub async fn admin_reset(
    pool: &PgPool,
    actor_id: Uuid,
    tenant_id: Uuid,
    target_user_id: Uuid,
    reason: &str,
) -> Result<(), TotpError> {
    reset_totp(
        pool,
        Some(actor_id),
        tenant_id,
        target_user_id,
        reason,
        "admin",
    )
    .await
}

async fn reset_totp(
    pool: &PgPool,
    actor_id: Option<Uuid>,
    tenant_id: Uuid,
    target_user_id: Uuid,
    reason: &str,
    source: &str,
) -> Result<(), TotpError> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(TotpError::Validation(
            "reason must be 1-500 characters".to_owned(),
        ));
    }
    let target_tenant: Option<Uuid> =
        sqlx::query_scalar("SELECT tenant_id FROM app_user WHERE id = $1")
            .bind(target_user_id)
            .fetch_optional(pool)
            .await?;
    if target_tenant != Some(tenant_id) {
        return Err(TotpError::NotFound);
    }
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM user_totp WHERE user_id = $1")
        .bind(target_user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM user_totp_recovery_code WHERE user_id = $1")
        .bind(target_user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM mfa_challenge WHERE user_id = $1")
        .bind(target_user_id)
        .execute(&mut *tx)
        .await?;
    let mut entry = AuditEntry::new("user.totp_reset")
        .tenant(tenant_id)
        .target("user", target_user_id)
        .metadata(serde_json::json!({ "reason": reason, "source": source }));
    if let Some(actor_id) = actor_id {
        entry = entry.actor(actor_id);
    }
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(())
}

/// Server-side break-glass reset by username + tenant slug (requires shell access).
pub async fn break_glass_reset(
    pool: &PgPool,
    tenant_slug: &str,
    username: &str,
    reason: &str,
) -> Result<Uuid, TotpError> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(TotpError::Validation("reason is required".to_owned()));
    }
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT u.id, u.tenant_id FROM local_credential lc \
         JOIN app_user u ON u.id = lc.user_id \
         JOIN tenant t ON t.id = u.tenant_id \
         WHERE lower(lc.username) = lower($1) AND t.slug = $2",
    )
    .bind(username)
    .bind(tenant_slug)
    .fetch_optional(pool)
    .await?;
    let (user_id, tenant_id) = row.ok_or(TotpError::NotFound)?;
    reset_totp(pool, None, tenant_id, user_id, reason, "break_glass").await?;
    Ok(user_id)
}
