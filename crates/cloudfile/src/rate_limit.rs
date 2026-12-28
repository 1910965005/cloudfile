//! In-process token-bucket rate limiting and request concurrency protection.
//!
//! Limits are intentionally per API process and keyed by client address /
//! forwarded client hint. Deployments running multiple API instances should
//! apply shared limits at the edge proxy; these defaults still protect a
//! single instance from accidental request floods and upload bursts.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use redis::aio::ConnectionManager;
use tokio::sync::{OnceCell, OwnedSemaphorePermit, Semaphore};

use crate::metrics::Metrics;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitSettings {
    pub enabled: bool,
    pub api_per_minute: u32,
    pub auth_per_minute: u32,
    pub upload_per_minute: u32,
    pub download_per_minute: u32,
    pub preview_per_minute: u32,
    pub max_concurrent_requests: usize,
}

impl Default for RateLimitSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            api_per_minute: 1200,
            auth_per_minute: 60,
            upload_per_minute: 600,
            download_per_minute: 600,
            preview_per_minute: 1200,
            max_concurrent_requests: 256,
        }
    }
}

impl RateLimitSettings {
    pub fn from_env() -> Self {
        let defaults = Self::default();
        let enabled = std::env::var("CLOUDFILE_RATE_LIMIT_ENABLED")
            .ok()
            .map(|value| {
                let normalized = value.trim().to_ascii_lowercase();
                !matches!(normalized.as_str(), "0" | "false" | "off" | "no")
            })
            .unwrap_or(defaults.enabled);
        Self {
            enabled,
            api_per_minute: parse_env_u32(
                "CLOUDFILE_RATE_LIMIT_PER_MINUTE",
                defaults.api_per_minute,
            ),
            auth_per_minute: parse_env_u32(
                "CLOUDFILE_RATE_LIMIT_AUTH_PER_MINUTE",
                defaults.auth_per_minute,
            ),
            upload_per_minute: parse_env_u32(
                "CLOUDFILE_RATE_LIMIT_UPLOAD_PER_MINUTE",
                defaults.upload_per_minute,
            ),
            download_per_minute: parse_env_u32(
                "CLOUDFILE_RATE_LIMIT_DOWNLOAD_PER_MINUTE",
                defaults.download_per_minute,
            ),
            preview_per_minute: parse_env_u32(
                "CLOUDFILE_RATE_LIMIT_PREVIEW_PER_MINUTE",
                defaults.preview_per_minute,
            ),
            max_concurrent_requests: parse_env_usize(
                "CLOUDFILE_MAX_CONCURRENT_REQUESTS",
                defaults.max_concurrent_requests,
            ),
        }
    }

    pub fn limit_for(&self, category: &str) -> u32 {
        match category {
            "auth" => self.auth_per_minute,
            "upload" => self.upload_per_minute,
            "download" => self.download_per_minute,
            "preview" => self.preview_per_minute,
            "system" => 0,
            _ => self.api_per_minute,
        }
    }
}

fn parse_env_u32(name: &str, fallback: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(fallback)
}

fn parse_env_usize(name: &str, fallback: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(fallback)
}

pub fn classify_path(path: &str) -> &'static str {
    if matches!(path, "/healthz" | "/readyz" | "/metrics") {
        return "system";
    }
    if path.starts_with("/api/v1/auth/") {
        return "auth";
    }
    if path.starts_with("/api/v1/uploads/")
        || (path.starts_with("/api/v1/spaces/") && path.ends_with("/uploads"))
    {
        return "upload";
    }
    if path.starts_with("/api/v1/public/shares/") {
        return "download";
    }
    if path.starts_with("/api/v1/files/")
        && (path.ends_with("/download") || path.ends_with("/content"))
    {
        return "download";
    }
    if path.starts_with("/api/v1/files/") && path.contains("/preview/") {
        return "preview";
    }
    "api"
}

pub fn multi_instance_from_env() -> bool {
    std::env::var("CLOUDFILE_MULTI_INSTANCE")
        .ok()
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

/// Validate multi-instance startup requirements. A multi-instance deployment
/// must have a reachable Redis URL; single-instance deployments may run without.
pub async fn validate_startup_config() -> Result<(), String> {
    let redis_url = std::env::var("CLOUDFILE_REDIS_URL")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let timeout_ms = std::env::var("CLOUDFILE_REDIS_OPERATION_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| (100..=30_000).contains(value))
        .unwrap_or(1000);
    validate_startup_config_values(multi_instance_from_env(), redis_url.as_deref(), timeout_ms)
        .await
}

async fn validate_startup_config_values(
    multi_instance: bool,
    redis_url: Option<&str>,
    timeout_ms: u64,
) -> Result<(), String> {
    if !multi_instance {
        return Ok(());
    }
    let Some(url) = redis_url.map(str::trim).filter(|value| !value.is_empty()) else {
        return Err(
            "CLOUDFILE_MULTI_INSTANCE=true requires CLOUDFILE_REDIS_URL (shared rate limiting)"
                .to_owned(),
        );
    };
    let client = redis::Client::open(url).map_err(|_| "invalid CLOUDFILE_REDIS_URL".to_owned())?;
    let timeout = Duration::from_millis(timeout_ms);
    let mut connection = tokio::time::timeout(timeout, client.get_connection_manager())
        .await
        .map_err(|_| "redis connection timed out during startup".to_owned())?
        .map_err(|_| "redis connection failed during startup".to_owned())?;
    let _: String = tokio::time::timeout(timeout, redis::cmd("PING").query_async(&mut connection))
        .await
        .map_err(|_| "redis PING timed out during startup".to_owned())?
        .map_err(|_| "redis PING failed during startup".to_owned())?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConcurrencyLimitExceeded;

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    last_refill: Instant,
    last_seen: Instant,
}

#[derive(Debug)]
struct BucketMap {
    buckets: HashMap<(String, String), Bucket>,
    last_cleanup: Instant,
}

#[derive(Clone)]
struct RedisRateLimiter {
    client: redis::Client,
    prefix: String,
    timeout: Duration,
    connection: Arc<OnceCell<ConnectionManager>>,
}

impl std::fmt::Debug for RedisRateLimiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisRateLimiter")
            .field("prefix", &self.prefix)
            .field("timeout_ms", &self.timeout.as_millis())
            .finish()
    }
}

const REDIS_BUCKET_LUA: &str = r#"
local key = KEYS[1]
local limit = tonumber(ARGV[1])
local ttl = tonumber(ARGV[2])
local now_parts = redis.call('TIME')
local now = tonumber(now_parts[1]) * 1000 + math.floor(tonumber(now_parts[2]) / 1000)
local data = redis.call('HMGET', key, 'tokens', 'ts')
local tokens = tonumber(data[1])
local ts = tonumber(data[2])
if not tokens or not ts then
  tokens = limit
  ts = now
end
local elapsed = math.max(0, now - ts)
tokens = math.min(limit, tokens + elapsed * (limit / 60000.0))
local allowed = 0
local retry = 0
if tokens >= 1.0 then
  tokens = tokens - 1.0
  allowed = 1
else
  local deficit = 1.0 - tokens
  retry = math.ceil(deficit * 60000.0 / limit)
  if retry < 1 then retry = 1 end
end
redis.call('HSET', key, 'tokens', tostring(tokens), 'ts', tostring(now))
redis.call('EXPIRE', key, ttl)
return {allowed, retry}
"#;

impl RedisRateLimiter {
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

    async fn check(
        &self,
        client: &str,
        category: &str,
        limit: u32,
    ) -> Result<Result<(), u64>, String> {
        let mut connection = self.connection().await?;
        let key = format!("{}:rl:{}:{}", self.prefix, category, client);
        let result: (i64, i64) = tokio::time::timeout(
            self.timeout,
            redis::cmd("EVAL")
                .arg(REDIS_BUCKET_LUA)
                .arg(1)
                .arg(key)
                .arg(limit)
                .arg(120)
                .query_async(&mut connection),
        )
        .await
        .map_err(|_| "redis rate limit timed out".to_owned())?
        .map_err(|_| "redis rate limit failed".to_owned())?;
        if result.0 == 1 {
            Ok(Ok(()))
        } else {
            Ok(Err(result.1.max(1) as u64))
        }
    }
}

#[derive(Debug, Clone)]
pub struct RateLimiter {
    settings: RateLimitSettings,
    buckets: Arc<Mutex<BucketMap>>,
    permits: Arc<Semaphore>,
    metrics: Metrics,
    redis: Option<RedisRateLimiter>,
    multi_instance: bool,
}

impl RateLimiter {
    pub fn new(settings: RateLimitSettings) -> Self {
        Self::with_metrics(settings, Metrics::new())
    }

    pub fn with_metrics(settings: RateLimitSettings, metrics: Metrics) -> Self {
        let capacity = settings.max_concurrent_requests.max(1);
        Self {
            settings,
            buckets: Arc::new(Mutex::new(BucketMap {
                buckets: HashMap::new(),
                last_cleanup: Instant::now(),
            })),
            permits: Arc::new(Semaphore::new(capacity)),
            metrics,
            redis: None,
            multi_instance: false,
        }
    }

    pub fn with_redis_url(
        settings: RateLimitSettings,
        metrics: Metrics,
        redis_url: Option<&str>,
        prefix: &str,
        multi_instance: bool,
    ) -> Self {
        let mut limiter = Self::with_metrics(settings, metrics);
        limiter.multi_instance = multi_instance;
        if let Some(url) = redis_url.map(str::trim).filter(|url| !url.is_empty()) {
            match redis::Client::open(url) {
                Ok(client) => {
                    limiter.redis = Some(RedisRateLimiter::new(
                        client,
                        prefix.trim().trim_end_matches(':').to_owned(),
                        Duration::from_millis(1000),
                    ));
                }
                Err(_) => {
                    tracing::warn!("invalid CLOUDFILE_REDIS_URL; shared rate limiting disabled");
                }
            }
        }
        limiter
    }

    pub fn redis_configured(&self) -> bool {
        self.redis.is_some()
    }

    pub fn multi_instance(&self) -> bool {
        self.multi_instance
    }

    pub fn backend_name(&self) -> &'static str {
        if self.redis.is_some() {
            "redis"
        } else {
            "memory"
        }
    }

    pub fn from_env(metrics: Metrics) -> Self {
        let redis_url = std::env::var("CLOUDFILE_REDIS_URL").ok();
        let prefix = std::env::var("CLOUDFILE_REDIS_PREFIX")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "cloudfile".to_owned());
        let mut limiter = Self::with_redis_url(
            RateLimitSettings::from_env(),
            metrics,
            redis_url.as_deref(),
            &prefix,
            multi_instance_from_env(),
        );
        if let Some(redis) = limiter.redis.take() {
            let timeout_ms = std::env::var("CLOUDFILE_REDIS_OPERATION_TIMEOUT_MS")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|value| (100..=30_000).contains(value))
                .unwrap_or(1000);
            limiter.redis = Some(RedisRateLimiter {
                timeout: Duration::from_millis(timeout_ms),
                ..redis
            });
        }
        limiter
    }

    /// Check a request against the shared Redis bucket when configured, falling
    /// back to the in-process bucket on any Redis error/timeout.
    pub async fn check_async(&self, client: &str, category: &str) -> Result<(), u64> {
        if !self.settings.enabled {
            return Ok(());
        }
        let limit = self.settings.limit_for(category);
        if limit == 0 {
            return Ok(());
        }
        if let Some(redis) = &self.redis {
            match redis.check(client, category, limit).await {
                Ok(result) => return result,
                Err(error) => {
                    self.metrics.record_redis_error();
                    self.metrics.record_rate_limit_fallback();
                    tracing::warn!(error = %error, category, "shared rate limiter unavailable; using in-process fallback");
                }
            }
        }
        self.check(client, category)
    }

    pub fn settings(&self) -> RateLimitSettings {
        self.settings
    }

    /// Check one request against a per-minute token bucket for the category.
    pub fn check(&self, client: &str, category: &str) -> Result<(), u64> {
        if !self.settings.enabled {
            return Ok(());
        }
        let limit = self.settings.limit_for(category);
        if limit == 0 {
            return Ok(());
        }
        let Ok(mut map) = self.buckets.lock() else {
            return Ok(());
        };
        let now = Instant::now();
        if now.duration_since(map.last_cleanup) >= Duration::from_secs(60) {
            map.buckets.retain(|_, bucket| {
                now.duration_since(bucket.last_seen) < Duration::from_secs(600)
            });
            map.last_cleanup = now;
        }
        let capacity = f64::from(limit);
        let refill_per_second = capacity / 60.0;
        let key = (client.to_owned(), category.to_owned());
        let bucket = map.buckets.entry(key).or_insert_with(|| Bucket {
            tokens: capacity,
            last_refill: now,
            last_seen: now,
        });
        let elapsed = now.duration_since(bucket.last_refill).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * refill_per_second).min(capacity);
        bucket.last_refill = now;
        bucket.last_seen = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            let deficit = 1.0 - bucket.tokens;
            let retry_after = (deficit / refill_per_second).ceil().max(1.0) as u64;
            Err(retry_after)
        }
    }

    /// Try to reserve one of the bounded in-flight request slots.
    pub fn try_acquire_slot(
        &self,
    ) -> Result<Option<OwnedSemaphorePermit>, ConcurrencyLimitExceeded> {
        if !self.settings.enabled || self.settings.max_concurrent_requests == 0 {
            return Ok(None);
        }
        self.permits
            .clone()
            .try_acquire_owned()
            .map(Some)
            .map_err(|_| {
                // Expose saturation through the shared rejection counter.
                self.metrics.record_rate_limited();
                ConcurrencyLimitExceeded
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_bucket_rejects_after_capacity_and_refills() {
        let limiter = RateLimiter::new(RateLimitSettings {
            enabled: true,
            api_per_minute: 2,
            auth_per_minute: 2,
            upload_per_minute: 2,
            download_per_minute: 2,
            preview_per_minute: 2,
            max_concurrent_requests: 2,
        });
        assert!(limiter.check("1.2.3.4", "api").is_ok());
        assert!(limiter.check("1.2.3.4", "api").is_ok());
        let retry_after = limiter.check("1.2.3.4", "api").expect_err("limited");
        assert!(retry_after >= 1);
        // Other clients and categories have independent buckets.
        assert!(limiter.check("5.6.7.8", "api").is_ok());
        assert!(limiter.check("1.2.3.4", "preview").is_ok());
    }

    #[test]
    fn concurrency_slots_reject_saturation_and_disable_cleanly() {
        let limiter = RateLimiter::new(RateLimitSettings {
            max_concurrent_requests: 1,
            ..RateLimitSettings::default()
        });
        let first = limiter.try_acquire_slot().expect("first slot");
        assert!(first.is_some());
        assert!(limiter.try_acquire_slot().is_err());
        drop(first);
        assert!(limiter.try_acquire_slot().expect("released slot").is_some());

        let disabled = RateLimiter::new(RateLimitSettings {
            enabled: false,
            ..RateLimitSettings::default()
        });
        assert!(disabled.check("1.2.3.4", "auth").is_ok());
        assert!(disabled.try_acquire_slot().expect("disabled").is_none());
    }

    #[test]
    fn config_exposes_backend_without_leaking_redis_credentials() {
        let redis = RateLimiter::with_redis_url(
            RateLimitSettings::default(),
            Metrics::new(),
            Some("redis://:super-secret@127.0.0.1:6379/0"),
            "cloudfile",
            true,
        );
        assert_eq!(redis.backend_name(), "redis");
        assert!(redis.redis_configured());
        assert!(redis.multi_instance());
        assert!(!format!("{redis:?}").contains("super-secret"));

        let invalid = RateLimiter::with_redis_url(
            RateLimitSettings::default(),
            Metrics::new(),
            Some("not-a-redis-url"),
            "cloudfile",
            true,
        );
        assert_eq!(invalid.backend_name(), "memory");
        assert!(!invalid.redis_configured());
        assert!(invalid.multi_instance());
    }

    #[tokio::test]
    async fn startup_guard_validates_multi_instance_redis_requirements() {
        assert!(
            validate_startup_config_values(false, None, 200)
                .await
                .is_ok()
        );

        let missing = validate_startup_config_values(true, None, 200)
            .await
            .expect_err("missing URL must fail");
        assert!(missing.contains("CLOUDFILE_REDIS_URL"));

        let invalid = validate_startup_config_values(true, Some("not-a-redis-url"), 200)
            .await
            .expect_err("invalid URL must fail");
        assert!(invalid.contains("invalid CLOUDFILE_REDIS_URL"));

        let unavailable =
            validate_startup_config_values(true, Some("redis://:topsecret@127.0.0.1:1/0"), 200)
                .await
                .expect_err("unreachable Redis must fail");
        assert!(!unavailable.contains("topsecret"));
        assert!(
            unavailable.contains("redis connection") || unavailable.contains("redis PING"),
            "unexpected startup error: {unavailable}"
        );

        if let Ok(redis_url) = std::env::var("CLOUDFILE_TEST_REDIS_URL") {
            validate_startup_config_values(true, Some(&redis_url), 1000)
                .await
                .expect("reachable Redis must pass multi-instance startup");
        }
    }

    #[test]
    fn paths_are_classified_for_limits() {
        assert_eq!(classify_path("/healthz"), "system");
        assert_eq!(classify_path("/metrics"), "system");
        assert_eq!(classify_path("/api/v1/auth/local/login"), "auth");
        assert_eq!(classify_path("/api/v1/spaces/abc/uploads"), "upload");
        assert_eq!(classify_path("/api/v1/uploads/abc/parts/1"), "upload");
        assert_eq!(classify_path("/api/v1/files/abc/download"), "download");
        assert_eq!(classify_path("/api/v1/files/abc/content"), "download");
        assert_eq!(classify_path("/api/v1/files/abc/preview/sm"), "preview");
        assert_eq!(classify_path("/api/v1/spaces"), "api");
    }
}
