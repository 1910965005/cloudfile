use std::{fmt, sync::Arc};

use cloudfile_storage::S3Storage;
use sqlx::PgPool;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

use crate::{
    audit::AccessAuditDeduper,
    config::{Config, ServiceRole},
    download::DownloadSettings,
    metrics::Metrics,
    oidc::SharedOidcService,
    preview::PreviewCache,
    rate_limit::{RateLimitSettings, RateLimiter},
    sync::SyncHub,
    upload::UploadSettings,
};

/// Shared, read-mostly application state.
#[derive(Clone)]
pub struct AppState {
    config: Arc<Config>,
    instance_id: Uuid,
    db: Option<PgPool>,
    storage: Option<S3Storage>,
    oidc: Option<SharedOidcService>,
    upload: UploadSettings,
    upload_streams: Arc<Semaphore>,
    download: DownloadSettings,
    sync_hub: Option<SyncHub>,
    preview_cache: PreviewCache,
    metrics: Metrics,
    rate_limiter: RateLimiter,
    access_audit_deduper: AccessAuditDeduper,
    webhook_allow_private_networks: bool,
}

impl fmt::Debug for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppState")
            .field("config", &self.config)
            .field("instance_id", &self.instance_id)
            .field("db", &self.db.is_some())
            .field("storage", &self.storage.is_some())
            .field("oidc", &self.oidc.is_some())
            .field("upload", &self.upload)
            .field(
                "upload_streams_available",
                &self.upload_streams.available_permits(),
            )
            .field("download", &self.download)
            .field("sync_hub", &self.sync_hub)
            .field("preview_cache_max_bytes", &self.preview_cache.max_bytes())
            .field("metrics", &self.metrics)
            .field("rate_limiter", &self.rate_limiter)
            .field("access_audit_deduper", &self.access_audit_deduper)
            .field(
                "webhook_allow_private_networks",
                &self.webhook_allow_private_networks,
            )
            .finish()
    }
}

impl AppState {
    fn build(config: Config, db: Option<PgPool>, storage: Option<S3Storage>) -> Self {
        let metrics = Metrics::new();
        let rate_limiter = RateLimiter::from_config(&config.rate_limit, metrics.clone());
        let access_audit_deduper = AccessAuditDeduper::from_rate_limit_config(&config.rate_limit);
        let sync_hub = db.as_ref().map(|db| SyncHub::start(db.clone()));
        let upload = config.upload;
        let upload_streams = Arc::new(Semaphore::new(upload.sanitized().max_concurrent_streams));
        let download = config.download;
        let preview_cache = PreviewCache::new(config.preview.cache_max_bytes);
        let webhook_allow_private_networks = config.webhook.allow_private_networks;
        Self {
            config: Arc::new(config),
            instance_id: Uuid::now_v7(),
            db,
            storage,
            oidc: None,
            upload,
            upload_streams,
            download,
            sync_hub,
            preview_cache,
            metrics,
            rate_limiter,
            access_audit_deduper,
            webhook_allow_private_networks,
        }
    }

    /// Create a state without dependencies. Useful for unit tests that only
    /// exercise liveness and contract endpoints.
    pub fn new() -> Self {
        Self::build(Config::test_default(ServiceRole::Api), None, None)
    }

    /// Create application state from validated runtime configuration.
    pub fn from_config(config: Config, db: PgPool, storage: S3Storage) -> Self {
        Self::build(config, Some(db), Some(storage))
    }

    /// Create state from validated configuration with optional dependencies
    /// (used by tests and diagnostic endpoints).
    pub fn from_config_parts(
        config: Config,
        db: Option<PgPool>,
        storage: Option<S3Storage>,
    ) -> Self {
        Self::build(config, db, storage)
    }

    /// Create a state backed by PostgreSQL and object storage. The instance
    /// identifier uses UUIDv7 as required by the architecture.
    pub fn with_dependencies(db: PgPool, storage: S3Storage) -> Self {
        Self::build(
            Config::test_default(ServiceRole::Api),
            Some(db),
            Some(storage),
        )
    }

    /// Create a state backed only by PostgreSQL. Readiness reports object
    /// storage as `not_configured`.
    pub fn with_db(db: PgPool) -> Self {
        Self::build(Config::test_default(ServiceRole::Api), Some(db), None)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Attach an optional OIDC client for browser login flows.
    pub fn with_oidc(mut self, oidc: Option<SharedOidcService>) -> Self {
        self.oidc = oidc;
        self
    }

    /// Override upload policy values (used by integration tests).
    pub fn with_upload_settings(mut self, upload: UploadSettings) -> Self {
        self.upload = upload;
        self.upload_streams = Arc::new(Semaphore::new(upload.sanitized().max_concurrent_streams));
        self
    }

    pub fn upload_settings(&self) -> UploadSettings {
        self.upload
    }

    /// Acquire one process-local long-lived upload stream slot. The database
    /// state machine remains the source of truth for per-session concurrency.
    pub fn try_acquire_upload_stream(&self) -> Option<OwnedSemaphorePermit> {
        self.upload_streams.clone().try_acquire_owned().ok()
    }

    /// Override download policy values (used by integration tests).
    pub fn with_download_settings(mut self, download: DownloadSettings) -> Self {
        self.download = download;
        self
    }

    pub fn download_settings(&self) -> DownloadSettings {
        self.download
    }

    pub fn oidc(&self) -> Option<&SharedOidcService> {
        self.oidc.as_ref()
    }

    pub fn instance_id(&self) -> Uuid {
        self.instance_id
    }

    pub fn db(&self) -> Option<&PgPool> {
        self.db.as_ref()
    }

    pub fn storage(&self) -> Option<&S3Storage> {
        self.storage.as_ref()
    }

    pub fn sync_hub(&self) -> Option<&SyncHub> {
        self.sync_hub.as_ref()
    }

    pub fn preview_cache(&self) -> &PreviewCache {
        &self.preview_cache
    }

    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    pub fn rate_limiter(&self) -> &RateLimiter {
        &self.rate_limiter
    }

    pub fn access_audit_deduper(&self) -> &AccessAuditDeduper {
        &self.access_audit_deduper
    }

    /// Override the access audit deduplication window (used by integration tests).
    pub fn with_access_audit_dedupe_window(mut self, window: std::time::Duration) -> Self {
        self.access_audit_deduper = AccessAuditDeduper::new(window);
        self
    }

    /// Override rate limiting settings (used by integration tests).
    pub fn with_rate_limit_settings(mut self, settings: RateLimitSettings) -> Self {
        self.rate_limiter = RateLimiter::with_metrics(settings, self.metrics.clone());
        self
    }

    /// Replace the rate limiter (used by tests that need a configured Redis backend).
    pub fn with_rate_limiter(mut self, rate_limiter: RateLimiter) -> Self {
        self.rate_limiter = rate_limiter;
        self
    }

    /// Override whether webhooks may target loopback/private networks.
    pub fn with_webhook_allow_private_networks(mut self, allow: bool) -> Self {
        self.webhook_allow_private_networks = allow;
        self
    }

    pub fn webhook_allow_private_networks(&self) -> bool {
        self.webhook_allow_private_networks
    }

    /// Override the preview byte cache (used by integration tests).
    pub fn with_preview_cache(mut self, cache: PreviewCache) -> Self {
        self.preview_cache = cache;
        self
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_id_is_uuid_v7() {
        let state = AppState::new();
        assert_eq!(state.instance_id().get_version_num(), 7);
        assert!(state.db().is_none());
        assert!(state.storage().is_none());
    }
}
