use std::fmt;

use cloudfile_storage::S3Storage;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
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
    instance_id: Uuid,
    db: Option<PgPool>,
    storage: Option<S3Storage>,
    oidc: Option<SharedOidcService>,
    upload: UploadSettings,
    download: DownloadSettings,
    sync_hub: Option<SyncHub>,
    preview_cache: PreviewCache,
    metrics: Metrics,
    rate_limiter: RateLimiter,
    webhook_allow_private_networks: bool,
}

impl fmt::Debug for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppState")
            .field("instance_id", &self.instance_id)
            .field("db", &self.db.is_some())
            .field("storage", &self.storage.is_some())
            .field("oidc", &self.oidc.is_some())
            .field("upload", &self.upload)
            .field("download", &self.download)
            .field("sync_hub", &self.sync_hub)
            .field("preview_cache_max_bytes", &self.preview_cache.max_bytes())
            .field("metrics", &self.metrics)
            .field("rate_limiter", &self.rate_limiter)
            .field(
                "webhook_allow_private_networks",
                &self.webhook_allow_private_networks,
            )
            .finish()
    }
}

impl AppState {
    /// Create a state without dependencies. Useful for unit tests that only
    /// exercise liveness and contract endpoints.
    pub fn new() -> Self {
        let metrics = Metrics::new();
        let rate_limiter = RateLimiter::from_env(metrics.clone());
        Self {
            instance_id: Uuid::now_v7(),
            db: None,
            storage: None,
            oidc: None,
            upload: UploadSettings::from_env(),
            download: DownloadSettings::from_env(),
            sync_hub: None,
            preview_cache: PreviewCache::from_env(),
            metrics,
            rate_limiter,
            webhook_allow_private_networks: crate::webhook::allow_private_networks_from_env(),
        }
    }

    /// Create a state backed by PostgreSQL and object storage. The instance
    /// identifier uses UUIDv7 as required by the architecture.
    pub fn with_dependencies(db: PgPool, storage: S3Storage) -> Self {
        let sync_hub = Some(SyncHub::start(db.clone()));
        let metrics = Metrics::new();
        let rate_limiter = RateLimiter::from_env(metrics.clone());
        Self {
            instance_id: Uuid::now_v7(),
            db: Some(db),
            storage: Some(storage),
            oidc: None,
            upload: UploadSettings::from_env(),
            download: DownloadSettings::from_env(),
            sync_hub,
            preview_cache: PreviewCache::from_env(),
            metrics,
            rate_limiter,
            webhook_allow_private_networks: crate::webhook::allow_private_networks_from_env(),
        }
    }

    /// Create a state backed only by PostgreSQL. Readiness reports object
    /// storage as `not_configured`.
    pub fn with_db(db: PgPool) -> Self {
        let sync_hub = Some(SyncHub::start(db.clone()));
        let metrics = Metrics::new();
        let rate_limiter = RateLimiter::from_env(metrics.clone());
        Self {
            instance_id: Uuid::now_v7(),
            db: Some(db),
            storage: None,
            oidc: None,
            upload: UploadSettings::from_env(),
            download: DownloadSettings::from_env(),
            sync_hub,
            preview_cache: PreviewCache::from_env(),
            metrics,
            rate_limiter,
            webhook_allow_private_networks: crate::webhook::allow_private_networks_from_env(),
        }
    }

    /// Attach an optional OIDC client for browser login flows.
    pub fn with_oidc(mut self, oidc: Option<SharedOidcService>) -> Self {
        self.oidc = oidc;
        self
    }

    /// Override upload policy values (used by integration tests).
    pub fn with_upload_settings(mut self, upload: UploadSettings) -> Self {
        self.upload = upload;
        self
    }

    pub fn upload_settings(&self) -> UploadSettings {
        self.upload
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
