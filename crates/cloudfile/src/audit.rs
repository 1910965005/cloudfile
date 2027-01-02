//! Append-only audit trail shared by identity, space and metadata services.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgConnection;
use tokio::sync::OnceCell;
use uuid::Uuid;

/// Default window for deduplicating repeated read/preview/download audit events.
pub const DEFAULT_ACCESS_AUDIT_DEDUPE_WINDOW: Duration = Duration::from_secs(600);
const MAX_MEMORY_DEDUPE_ENTRIES: usize = 10_000;

type DedupeKey = (Uuid, Uuid, Uuid, String);

#[derive(Clone)]
struct RedisAccessDedupe {
    client: redis::Client,
    prefix: String,
    timeout: Duration,
    connection: Arc<OnceCell<ConnectionManager>>,
}

impl std::fmt::Debug for RedisAccessDedupe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisAccessDedupe")
            .field("prefix", &self.prefix)
            .field("timeout_ms", &self.timeout.as_millis())
            .finish()
    }
}

impl RedisAccessDedupe {
    fn new(client: redis::Client, prefix: String, timeout: Duration) -> Self {
        Self {
            client,
            prefix,
            timeout,
            connection: Arc::new(OnceCell::new()),
        }
    }

    async fn connection(&self) -> Result<ConnectionManager, String> {
        let connection = self
            .connection
            .get_or_try_init(|| async {
                tokio::time::timeout(self.timeout, self.client.get_connection_manager())
                    .await
                    .map_err(|_| "redis connection timed out".to_owned())?
                    .map_err(|_| "redis connection failed".to_owned())
            })
            .await?;
        Ok(connection.clone())
    }

    async fn claim(
        &self,
        tenant_id: Uuid,
        actor_id: Uuid,
        target_id: Uuid,
        action: &str,
        window: Duration,
    ) -> Result<bool, String> {
        let mut connection = self.connection().await?;
        let key = format!(
            "{}:audit_dedupe:{tenant_id}:{actor_id}:{target_id}:{action}",
            self.prefix
        );
        let ttl_secs = window.as_secs().max(1);
        let reply: Option<String> = tokio::time::timeout(
            self.timeout,
            redis::cmd("SET")
                .arg(&key)
                .arg("1")
                .arg("EX")
                .arg(ttl_secs)
                .arg("NX")
                .query_async(&mut connection),
        )
        .await
        .map_err(|_| "redis audit dedupe timed out".to_owned())?
        .map_err(|_| "redis audit dedupe failed".to_owned())?;
        Ok(reply.is_some())
    }
}

/// Suppresses duplicate high-frequency read audit entries (`file.previewed`,
/// `file.downloaded`, `file.version_downloaded`) within a fixed window.
/// Uses Redis `SET ... NX EX` when configured, falling back to a bounded
/// in-memory map on single-instance deployments or Redis errors.
#[derive(Clone, Debug)]
pub struct AccessAuditDeduper {
    window: Duration,
    entries: Arc<Mutex<HashMap<DedupeKey, Instant>>>,
    redis: Option<RedisAccessDedupe>,
}

impl Default for AccessAuditDeduper {
    fn default() -> Self {
        Self::new(DEFAULT_ACCESS_AUDIT_DEDUPE_WINDOW)
    }
}

impl AccessAuditDeduper {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            entries: Arc::new(Mutex::new(HashMap::new())),
            redis: None,
        }
    }

    pub fn from_rate_limit_config(config: &crate::config::RateLimitConfig) -> Self {
        let mut deduper = Self::default();
        if let Some(url) = config
            .redis_url
            .as_ref()
            .map(crate::config::SecretString::as_str)
            .map(str::trim)
            .filter(|url| !url.is_empty())
        {
            match redis::Client::open(url) {
                Ok(client) => {
                    deduper.redis = Some(RedisAccessDedupe::new(
                        client,
                        config.redis_prefix.trim().trim_end_matches(':').to_owned(),
                        Duration::from_millis(config.redis_operation_timeout_ms),
                    ));
                }
                Err(_) => {
                    tracing::warn!("invalid CLOUDFILE_REDIS_URL; access audit dedupe using memory");
                }
            }
        }
        deduper
    }

    pub async fn should_record(
        &self,
        tenant_id: Uuid,
        actor_id: Uuid,
        target_id: Uuid,
        action: &str,
    ) -> bool {
        if self.window.is_zero() {
            return true;
        }
        if let Some(redis) = &self.redis {
            match redis
                .claim(tenant_id, actor_id, target_id, action, self.window)
                .await
            {
                Ok(should_record) => return should_record,
                Err(reason) => {
                    tracing::debug!(reason = %reason, "access audit dedupe falling back to memory");
                }
            }
        }
        let now = Instant::now();
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if entries.len() >= MAX_MEMORY_DEDUPE_ENTRIES {
            let window = self.window;
            entries.retain(|_, seen| now.duration_since(*seen) < window);
            if entries.len() >= MAX_MEMORY_DEDUPE_ENTRIES {
                let drop_count = entries.len() - MAX_MEMORY_DEDUPE_ENTRIES / 2;
                let mut oldest: Vec<(DedupeKey, Instant)> =
                    entries.iter().map(|(k, v)| (k.clone(), *v)).collect();
                oldest.sort_by_key(|(_, seen)| *seen);
                for (key, _) in oldest.into_iter().take(drop_count) {
                    entries.remove(&key);
                }
            }
        }
        let key = (tenant_id, actor_id, target_id, action.to_owned());
        if let Some(seen) = entries.get(&key)
            && now.duration_since(*seen) < self.window
        {
            return false;
        }
        entries.insert(key, now);
        true
    }
}

/// Entry to append to `audit_log`.
#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub tenant_id: Option<Uuid>,
    pub actor_user_id: Option<Uuid>,
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<Uuid>,
    pub metadata: Value,
    pub created_at: DateTime<Utc>,
}

impl AuditEntry {
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            tenant_id: None,
            actor_user_id: None,
            action: action.into(),
            target_type: None,
            target_id: None,
            metadata: Value::Object(Default::default()),
            created_at: Utc::now(),
        }
    }

    pub fn tenant(mut self, tenant_id: Uuid) -> Self {
        self.tenant_id = Some(tenant_id);
        self
    }

    pub fn actor(mut self, user_id: Uuid) -> Self {
        self.actor_user_id = Some(user_id);
        self
    }

    pub fn target(mut self, target_type: &str, target_id: Uuid) -> Self {
        self.target_type = Some(target_type.to_owned());
        self.target_id = Some(target_id);
        self
    }

    pub fn metadata(mut self, metadata: Value) -> Self {
        self.metadata = metadata;
        self
    }
}

/// Append an audit record using an existing connection or transaction and
/// enqueue matching tenant webhook deliveries in the same transaction.
pub async fn record(conn: &mut PgConnection, entry: &AuditEntry) -> Result<(), sqlx::Error> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO audit_log \
         (id, tenant_id, actor_user_id, action, target_type, target_id, metadata, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(entry.tenant_id)
    .bind(entry.actor_user_id)
    .bind(&entry.action)
    .bind(&entry.target_type)
    .bind(entry.target_id)
    .bind(&entry.metadata)
    .bind(entry.created_at)
    .execute(&mut *conn)
    .await?;
    if let Some(tenant_id) = entry.tenant_id {
        crate::webhook::dispatch_audit_event(
            conn,
            tenant_id,
            id,
            entry.actor_user_id,
            &entry.action,
            entry.target_type.as_deref(),
            entry.target_id,
            &entry.metadata,
            entry.created_at,
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn access_audit_deduper_suppresses_within_window_and_separates_keys() {
        let tenant = Uuid::now_v7();
        let alice = Uuid::now_v7();
        let bob = Uuid::now_v7();
        let file_a = Uuid::now_v7();
        let file_b = Uuid::now_v7();

        let deduper = AccessAuditDeduper::new(Duration::from_millis(40));
        assert!(
            deduper
                .should_record(tenant, alice, file_a, "file.previewed")
                .await
        );
        assert!(
            !deduper
                .should_record(tenant, alice, file_a, "file.previewed")
                .await
        );
        assert!(
            deduper
                .should_record(tenant, alice, file_a, "file.downloaded")
                .await
        );
        assert!(
            deduper
                .should_record(tenant, bob, file_a, "file.previewed")
                .await
        );
        assert!(
            deduper
                .should_record(tenant, alice, file_b, "file.previewed")
                .await
        );

        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(
            deduper
                .should_record(tenant, alice, file_a, "file.previewed")
                .await
        );
    }

    #[tokio::test]
    async fn access_audit_deduper_zero_window_always_records() {
        let tenant = Uuid::now_v7();
        let alice = Uuid::now_v7();
        let file = Uuid::now_v7();
        let deduper = AccessAuditDeduper::new(Duration::ZERO);
        assert!(
            deduper
                .should_record(tenant, alice, file, "file.downloaded")
                .await
        );
        assert!(
            deduper
                .should_record(tenant, alice, file, "file.downloaded")
                .await
        );
    }
}
