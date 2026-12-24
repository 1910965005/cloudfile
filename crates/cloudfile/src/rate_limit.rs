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

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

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

#[derive(Debug, Clone)]
pub struct RateLimiter {
    settings: RateLimitSettings,
    buckets: Arc<Mutex<BucketMap>>,
    permits: Arc<Semaphore>,
    metrics: Metrics,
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
        }
    }

    pub fn from_env(metrics: Metrics) -> Self {
        Self::with_metrics(RateLimitSettings::from_env(), metrics)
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
