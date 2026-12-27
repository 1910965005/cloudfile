//! Webhook endpoints, signing and delivery (v0.8 7.6).
//!
//! Audit events with a tenant enqueue durable `webhook.deliver` tasks for
//! matching enabled endpoints (exact action, category wildcard `file.*`, or
//! `*`). Deliveries are signed with HMAC-SHA256 and retried with task backoff.

use std::{net::IpAddr, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use http::{Method, Request, StatusCode, header};
use http_body_util::Full;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use ring::hmac;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEntry},
    task::{self, NewTask},
};

const MAX_DELIVERY_ATTEMPTS: i32 = 5;

#[derive(Debug)]
pub enum WebhookError {
    Database(sqlx::Error),
    Validation(String),
    NotFound,
    Conflict(String),
}

impl From<sqlx::Error> for WebhookError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl std::fmt::Display for WebhookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Validation(message) => f.write_str(message),
            Self::NotFound => f.write_str("webhook not found"),
            Self::Conflict(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for WebhookError {}

#[derive(Debug, Clone, FromRow)]
pub struct Webhook {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub url: String,
    pub secret: String,
    pub events: Vec<String>,
    pub enabled: bool,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const WEBHOOK_COLUMNS: &str = "id, tenant_id, name, url, secret, events, enabled, created_by, \
    created_at, updated_at";

#[derive(Debug, Clone, FromRow)]
pub struct WebhookDelivery {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub webhook_id: Uuid,
    pub event_id: Uuid,
    pub event_action: String,
    pub payload: Value,
    pub status: String,
    pub attempts: i32,
    pub last_status_code: Option<i32>,
    pub last_error: Option<String>,
    pub next_attempt_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub delivered_at: Option<DateTime<Utc>>,
}

const DELIVERY_COLUMNS: &str = "id, tenant_id, webhook_id, event_id, event_action, payload, \
    status, attempts, last_status_code, last_error, next_attempt_at, created_at, updated_at, \
    delivered_at";

#[derive(Debug, Clone)]
pub struct CreateWebhookInput {
    pub name: String,
    pub url: String,
    pub events: Option<Vec<String>>,
    pub secret: Option<String>,
}

fn random_secret() -> Result<String, WebhookError> {
    let mut bytes = [0_u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| WebhookError::Validation(format!("random failed: {error}")))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Whether webhook delivery to loopback/private networks is explicitly allowed
/// (for local development or trusted internal receivers only).
pub fn allow_private_networks_from_env() -> bool {
    std::env::var("CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS")
        .ok()
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_multicast()
                || octets[0] == 0
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
                || octets[0] >= 240
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_forbidden_ip(IpAddr::V4(mapped));
            }
            let segments = ip.segments();
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (segments[0] & 0xfe00) == 0xfc00
                || (segments[0] & 0xffc0) == 0xfe80
        }
    }
}

async fn validate_url(raw: &str, allow_private: bool) -> Result<String, WebhookError> {
    let trimmed = raw.trim();
    if trimmed.len() < 8 || trimmed.len() > 2048 {
        return Err(WebhookError::Validation(
            "url must be 8-2048 characters".to_owned(),
        ));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|error| WebhookError::Validation(format!("invalid webhook url: {error}")))?;
    let Some(host) = parsed.host_str() else {
        return Err(WebhookError::Validation(
            "webhook url must use http or https with a host".to_owned(),
        ));
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(WebhookError::Validation(
            "webhook url must use http or https with a host".to_owned(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(WebhookError::Validation(
            "webhook url must not contain credentials".to_owned(),
        ));
    }
    if !allow_private {
        let normalized_host = host.trim_end_matches('.').to_ascii_lowercase();
        if normalized_host == "localhost"
            || normalized_host.ends_with(".localhost")
            || normalized_host.ends_with(".local")
            || normalized_host.ends_with(".internal")
            || normalized_host.ends_with(".home.arpa")
        {
            return Err(WebhookError::Validation(
                "webhook url host is a private or internal address".to_owned(),
            ));
        }
        match parsed.host() {
            Some(url::Host::Ipv4(ip)) => {
                if is_forbidden_ip(IpAddr::V4(ip)) {
                    return Err(WebhookError::Validation(
                        "webhook url host is a private or internal address".to_owned(),
                    ));
                }
            }
            Some(url::Host::Ipv6(ip)) => {
                if is_forbidden_ip(IpAddr::V6(ip)) {
                    return Err(WebhookError::Validation(
                        "webhook url host is a private or internal address".to_owned(),
                    ));
                }
            }
            Some(url::Host::Domain(domain)) => {
                let port = parsed.port_or_known_default().unwrap_or(80);
                let resolved = tokio::net::lookup_host((domain, port))
                    .await
                    .map_err(|error| {
                        WebhookError::Validation(format!(
                            "webhook host could not be resolved: {error}"
                        ))
                    })?;
                if resolved
                    .into_iter()
                    .any(|address| is_forbidden_ip(address.ip()))
                {
                    return Err(WebhookError::Validation(
                        "webhook url resolves to a private or internal address".to_owned(),
                    ));
                }
            }
            None => {
                return Err(WebhookError::Validation(
                    "webhook url must use http or https with a host".to_owned(),
                ));
            }
        }
    }
    Ok(parsed.to_string())
}

fn validate_events(input: Option<Vec<String>>) -> Result<Vec<String>, WebhookError> {
    let mut events = Vec::new();
    for event in input.unwrap_or_default() {
        let event = event.trim();
        if event.is_empty() || event.chars().count() > 100 {
            return Err(WebhookError::Validation(
                "events must be non-empty strings of at most 100 characters".to_owned(),
            ));
        }
        if !event
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '*' | '-'))
        {
            return Err(WebhookError::Validation(format!(
                "invalid event pattern: {event}"
            )));
        }
        if !events.iter().any(|existing| existing == event) {
            events.push(event.to_owned());
        }
    }
    if events.is_empty() {
        events.push("*".to_owned());
    }
    Ok(events)
}

pub async fn create_webhook(
    pool: &PgPool,
    actor_id: Uuid,
    tenant_id: Uuid,
    input: CreateWebhookInput,
    allow_private: bool,
) -> Result<(Webhook, String), WebhookError> {
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(WebhookError::Validation(
            "name must be 1-120 characters".to_owned(),
        ));
    }
    let url = validate_url(&input.url, allow_private).await?;
    let events = validate_events(input.events)?;
    let secret = match input.secret {
        Some(secret) if !secret.trim().is_empty() => {
            let secret = secret.trim().to_owned();
            if secret.len() < 8 || secret.len() > 256 {
                return Err(WebhookError::Validation(
                    "secret must be 8-256 characters".to_owned(),
                ));
            }
            secret
        }
        _ => random_secret()?,
    };
    let id = Uuid::now_v7();
    let webhook = sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO webhook (id, tenant_id, name, url, secret, events, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {WEBHOOK_COLUMNS}"
    )))
    .bind(id)
    .bind(tenant_id)
    .bind(&name)
    .bind(&url)
    .bind(&secret)
    .bind(&events)
    .bind(actor_id)
    .fetch_one(pool)
    .await?;
    let mut audit_conn = pool.acquire().await?;
    audit::record(
        &mut audit_conn,
        &AuditEntry::new("webhook.created")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("webhook", id)
            .metadata(json!({ "name": name, "url": url, "events": events })),
    )
    .await?;
    Ok((webhook, secret))
}

pub async fn list_webhooks(pool: &PgPool, tenant_id: Uuid) -> Result<Vec<Webhook>, WebhookError> {
    Ok(sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
        "SELECT {WEBHOOK_COLUMNS} FROM webhook WHERE tenant_id = $1 \
         ORDER BY created_at DESC, id DESC"
    )))
    .bind(tenant_id)
    .fetch_all(pool)
    .await?)
}

pub async fn delete_webhook(
    pool: &PgPool,
    actor_id: Uuid,
    tenant_id: Uuid,
    webhook_id: Uuid,
) -> Result<(), WebhookError> {
    let deleted = sqlx::query_as::<_, Webhook>(sqlx::AssertSqlSafe(format!(
        "DELETE FROM webhook WHERE id = $1 AND tenant_id = $2 RETURNING {WEBHOOK_COLUMNS}"
    )))
    .bind(webhook_id)
    .bind(tenant_id)
    .fetch_optional(pool)
    .await?
    .ok_or(WebhookError::NotFound)?;
    let mut audit_conn = pool.acquire().await?;
    audit::record(
        &mut audit_conn,
        &AuditEntry::new("webhook.deleted")
            .tenant(tenant_id)
            .actor(actor_id)
            .target("webhook", webhook_id)
            .metadata(json!({ "name": deleted.name, "url": deleted.url })),
    )
    .await?;
    Ok(())
}

pub async fn list_deliveries(
    pool: &PgPool,
    tenant_id: Uuid,
    webhook_id: Uuid,
    limit: i64,
) -> Result<Vec<WebhookDelivery>, WebhookError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM webhook WHERE id = $1 AND tenant_id = $2)")
            .bind(webhook_id)
            .bind(tenant_id)
            .fetch_one(pool)
            .await?;
    if !exists {
        return Err(WebhookError::NotFound);
    }
    Ok(
        sqlx::query_as::<_, WebhookDelivery>(sqlx::AssertSqlSafe(format!(
            "SELECT {DELIVERY_COLUMNS} FROM webhook_delivery \
         WHERE tenant_id = $1 AND webhook_id = $2 \
         ORDER BY created_at DESC, id DESC LIMIT $3"
        )))
        .bind(tenant_id)
        .bind(webhook_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(pool)
        .await?,
    )
}

/// Called by `audit::record` inside the same transaction as the business
/// change. Matching endpoints receive durable delivery rows and tasks.
#[allow(clippy::too_many_arguments)]
pub async fn dispatch_audit_event(
    conn: &mut PgConnection,
    tenant_id: Uuid,
    event_id: Uuid,
    actor_user_id: Option<Uuid>,
    action: &str,
    target_type: Option<&str>,
    target_id: Option<Uuid>,
    metadata: &Value,
    created_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if action.starts_with("webhook.") {
        return Ok(());
    }
    let webhook_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM webhook \
         WHERE tenant_id = $1 AND enabled = TRUE \
           AND ( \
               events @> ARRAY['*']::text[] \
               OR events @> ARRAY[$2]::text[] \
               OR EXISTS ( \
                   SELECT 1 FROM unnest(events) AS pattern \
                   WHERE pattern LIKE '%.*' AND $2 LIKE replace(pattern, '*', '%') \
               ) \
           )",
    )
    .bind(tenant_id)
    .bind(action)
    .fetch_all(&mut *conn)
    .await?;
    if webhook_ids.is_empty() {
        return Ok(());
    }
    let payload = json!({
        "eventId": event_id,
        "action": action,
        "actorUserId": actor_user_id,
        "targetType": target_type,
        "targetId": target_id,
        "metadata": metadata,
        "createdAt": created_at,
    });
    for webhook_id in webhook_ids {
        let delivery_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO webhook_delivery \
             (id, tenant_id, webhook_id, event_id, event_action, payload) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(delivery_id)
        .bind(tenant_id)
        .bind(webhook_id)
        .bind(event_id)
        .bind(action)
        .bind(&payload)
        .execute(&mut *conn)
        .await?;
        task::enqueue(
            &mut *conn,
            NewTask::new("webhook.deliver", json!({ "deliveryId": delivery_id }))
                .queue("scan")
                .max_attempts(MAX_DELIVERY_ATTEMPTS)
                .reference("webhook_delivery", delivery_id)
                .idempotency_key(format!("webhook.delivery.{delivery_id}")),
        )
        .await?;
    }
    Ok(())
}

#[derive(FromRow)]
struct DeliveryTarget {
    id: Uuid,
    event_id: Uuid,
    event_action: String,
    payload: Value,
    status: String,
    attempts: i32,
    created_at: DateTime<Utc>,
    url: Option<String>,
    secret: Option<String>,
    enabled: Option<bool>,
}

fn signature_header(secret: &str, body: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, body.as_bytes());
    let hex: String = tag
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256={hex}")
}

async fn post_json(
    url: &str,
    headers: &[(&str, String)],
    body: String,
) -> Result<StatusCode, String> {
    #[allow(deprecated)]
    let connector = HttpsConnectorBuilder::new()
        .with_native_roots()
        .map_err(|error| format!("TLS roots unavailable: {error}"))?
        .https_or_http()
        .enable_http1()
        .build();
    let client = Client::builder(TokioExecutor::new()).build(connector);
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri(url)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::USER_AGENT, "cloudfile-webhook/0.1");
    for (name, value) in headers {
        builder = builder.header(*name, value);
    }
    let request = builder
        .body(Full::new(Bytes::from(body)))
        .map_err(|error| format!("invalid webhook request: {error}"))?;
    let response = tokio::time::timeout(Duration::from_secs(10), client.request(request))
        .await
        .map_err(|_| "webhook request timed out".to_owned())?
        .map_err(|error| format!("webhook request failed: {error}"))?;
    Ok(response.status())
}

/// Deliver one webhook event. Returns Err on transient failure so the task
/// queue retries with backoff; the delivery row records attempts/status.
pub async fn deliver(
    pool: &PgPool,
    delivery_id: Uuid,
    allow_private: bool,
) -> Result<(), WebhookError> {
    let target = sqlx::query_as::<_, DeliveryTarget>(
        "SELECT d.id, d.event_id, d.event_action, d.payload, \
                d.status, d.attempts, d.created_at, w.url, w.secret, w.enabled \
         FROM webhook_delivery d \
         LEFT JOIN webhook w ON w.id = d.webhook_id \
         WHERE d.id = $1",
    )
    .bind(delivery_id)
    .fetch_optional(pool)
    .await?;
    let Some(target) = target else {
        return Ok(());
    };
    if target.status == "delivered" {
        return Ok(());
    }
    if target.url.is_none() || target.secret.is_none() || target.enabled != Some(true) {
        sqlx::query(
            "UPDATE webhook_delivery \
             SET status = 'dead', last_error = 'webhook endpoint is missing or disabled', \
                 updated_at = now() WHERE id = $1",
        )
        .bind(delivery_id)
        .execute(pool)
        .await?;
        return Ok(());
    }
    let url = target.url.clone().unwrap_or_default();
    let secret = target.secret.clone().unwrap_or_default();
    if let Err(error) = validate_url(&url, allow_private).await {
        sqlx::query(
            "UPDATE webhook_delivery \
             SET status = 'dead', last_error = $2, updated_at = now() WHERE id = $1",
        )
        .bind(delivery_id)
        .bind(format!("webhook endpoint blocked: {error}"))
        .execute(pool)
        .await?;
        return Ok(());
    }
    let body = json!({
        "id": target.id,
        "deliveryId": target.id,
        "eventId": target.event_id,
        "event": target.event_action,
        "createdAt": target.created_at,
        "data": target.payload,
    })
    .to_string();
    let signature = signature_header(&secret, &body);
    let headers = vec![
        ("X-Cloudfile-Event", target.event_action.clone()),
        ("X-Cloudfile-Delivery", target.id.to_string()),
        ("X-Cloudfile-Signature", signature),
    ];
    let result = post_json(&url, &headers, body).await;
    match result {
        Ok(status) if status.is_success() => {
            sqlx::query(
                "UPDATE webhook_delivery \
                 SET status = 'delivered', attempts = attempts + 1, last_status_code = $2, \
                     last_error = NULL, delivered_at = now(), updated_at = now() \
                 WHERE id = $1",
            )
            .bind(delivery_id)
            .bind(i32::from(status.as_u16()))
            .execute(pool)
            .await?;
            Ok(())
        }
        Ok(status) => {
            let attempts = target.attempts + 1;
            let new_status = if attempts >= MAX_DELIVERY_ATTEMPTS {
                "dead"
            } else {
                "failed"
            };
            let message = format!("webhook returned HTTP {}", status.as_u16());
            sqlx::query(
                "UPDATE webhook_delivery \
                 SET status = $2, attempts = $3, last_status_code = $4, last_error = $5, \
                     updated_at = now() WHERE id = $1",
            )
            .bind(delivery_id)
            .bind(new_status)
            .bind(attempts)
            .bind(i32::from(status.as_u16()))
            .bind(&message)
            .execute(pool)
            .await?;
            Err(WebhookError::Conflict(message))
        }
        Err(message) => {
            let attempts = target.attempts + 1;
            let new_status = if attempts >= MAX_DELIVERY_ATTEMPTS {
                "dead"
            } else {
                "failed"
            };
            sqlx::query(
                "UPDATE webhook_delivery \
                 SET status = $2, attempts = $3, last_error = $4, updated_at = now() \
                 WHERE id = $1",
            )
            .bind(delivery_id)
            .bind(new_status)
            .bind(attempts)
            .bind(&message)
            .execute(pool)
            .await?;
            Err(WebhookError::Conflict(message))
        }
    }
}
