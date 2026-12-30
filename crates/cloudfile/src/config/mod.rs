//! Unified configuration schema, strict parsing and validation.
//!
//! Every supported `CLOUDFILE_*` variable is declared in [`schema`]. Runtime
//! entrypoints parse the environment through this module once and pass the
//! resulting typed [`Config`] to application state, workers and protocol
//! gateways. Invalid values fail startup instead of silently falling back.

pub mod docs;
pub mod schema;

use std::{collections::BTreeMap, fmt, net::SocketAddr};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::Serialize;

use crate::{
    download::DownloadSettings, preview::PreviewPackSettings, rate_limit::RateLimitSettings,
    sync::SyncMaintenanceSettings, trash::TrashSettings, upload::UploadSettings,
    version::VersionSettings,
};

use schema::{
    ConfigScope, ConfigSection, EnvSpec, ROLE_ADMIN_RESET_TOTP, ROLE_API, ROLE_DAV, ROLE_DB_CHECK,
    ROLE_MIGRATE, ROLE_PREVIEW_WORKER, ROLE_WORKER, RoleMask, ValueKind, find_spec,
};

pub use schema::{ConfigScope as Scope, ConfigSection as Section};

/// Runtime process role used to decide which dependencies are required.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceRole {
    Api,
    Worker,
    Dav,
    PreviewWorker,
    Migrate,
    DbCheck,
    AdminResetTotp,
    All,
}

impl ServiceRole {
    pub const ALL_VALUES: &'static [ServiceRole] = &[
        ServiceRole::Api,
        ServiceRole::Worker,
        ServiceRole::Dav,
        ServiceRole::PreviewWorker,
        ServiceRole::Migrate,
        ServiceRole::DbCheck,
        ServiceRole::AdminResetTotp,
        ServiceRole::All,
    ];

    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "api" => Ok(Self::Api),
            "worker" => Ok(Self::Worker),
            "dav" => Ok(Self::Dav),
            "preview-worker" | "preview" => Ok(Self::PreviewWorker),
            "migrate" => Ok(Self::Migrate),
            "db-check" | "dbcheck" => Ok(Self::DbCheck),
            "admin-reset-totp" | "admin" => Ok(Self::AdminResetTotp),
            "all" => Ok(Self::All),
            other => Err(format!(
                "unknown config role '{other}'; expected one of: api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp, all"
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Worker => "worker",
            Self::Dav => "dav",
            Self::PreviewWorker => "preview-worker",
            Self::Migrate => "migrate",
            Self::DbCheck => "db-check",
            Self::AdminResetTotp => "admin-reset-totp",
            Self::All => "all",
        }
    }

    pub const fn mask(self) -> RoleMask {
        match self {
            Self::Api => RoleMask(ROLE_API),
            Self::Worker => RoleMask(ROLE_WORKER),
            Self::Dav => RoleMask(ROLE_DAV),
            Self::PreviewWorker => RoleMask(ROLE_PREVIEW_WORKER),
            Self::Migrate => RoleMask(ROLE_MIGRATE),
            Self::DbCheck => RoleMask(ROLE_DB_CHECK),
            Self::AdminResetTotp => RoleMask(ROLE_ADMIN_RESET_TOTP),
            Self::All => RoleMask(
                ROLE_API
                    | ROLE_WORKER
                    | ROLE_DAV
                    | ROLE_PREVIEW_WORKER
                    | ROLE_MIGRATE
                    | ROLE_DB_CHECK
                    | ROLE_ADMIN_RESET_TOTP,
            ),
        }
    }

    pub const fn requires_storage(self) -> bool {
        let storage = ROLE_API | ROLE_WORKER | ROLE_DAV | ROLE_PREVIEW_WORKER;
        self.mask().0 & storage != 0
    }

    pub const fn is_api(self) -> bool {
        self.mask().contains(ROLE_API)
    }
}

impl fmt::Display for ServiceRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Sensitive string value whose Debug output never reveals the raw value.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(***)")
    }
}

/// Deterministic environment source used by runtime and tests.
#[derive(Debug, Clone, Default)]
pub struct ConfigSource {
    values: BTreeMap<String, String>,
}

impl ConfigSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn process() -> Self {
        let mut source = Self::new();
        for (name, value) in std::env::vars() {
            source.values.insert(name, value);
        }
        source
    }

    pub fn set(mut self, name: &str, value: impl Into<String>) -> Self {
        self.values.insert(name.to_owned(), value.into());
        self
    }

    pub fn unset(mut self, name: &str) -> Self {
        self.values.remove(name);
        self
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    pub fn from_pairs<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let mut source = Self::new();
        for (name, value) in pairs {
            source.values.insert(name.into(), value.into());
        }
        source
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ConfigIssue {
    pub variable: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ConfigWarning {
    pub variable: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ConfigError {
    pub issues: Vec<ConfigIssue>,
}

impl ConfigError {
    pub fn issues(&self) -> &[ConfigIssue] {
        &self.issues
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "invalid configuration ({} error(s)):", self.issues.len())?;
        for issue in &self.issues {
            writeln!(f, "  - {}: {}", issue.variable, issue.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Text,
    Json,
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind: String,
    pub log_format: LogFormat,
}

#[derive(Debug, Clone)]
pub struct WebConfig {
    pub web_base_url: String,
    pub cookie_secure: bool,
    pub session_hours: i64,
    pub share_access_minutes: i64,
    pub file_request_max_file_bytes: i64,
}

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    pub url: SecretString,
    pub max_connections: u32,
    pub acquire_timeout_seconds: u64,
    pub idle_in_transaction_timeout_seconds: u64,
}

#[derive(Debug, Clone)]
pub struct StorageConfig {
    pub endpoint: String,
    pub public_endpoint: Option<String>,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: SecretString,
    pub force_path_style: bool,
    pub checksum_algorithm: String,
}

#[derive(Debug, Clone)]
pub struct BootstrapConfig {
    pub admin_username: Option<String>,
    pub admin_password: Option<SecretString>,
    pub tenant_slug: String,
    pub tenant_name: String,
}

#[derive(Debug, Clone)]
pub struct TotpSettings {
    pub enabled: bool,
    pub encryption_key: Option<SecretString>,
    pub issuer: String,
    pub window: i64,
}

#[derive(Debug, Clone)]
pub struct OidcSettings {
    pub issuer: Option<String>,
    pub web_base_url: String,
    pub internal_base: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<SecretString>,
    pub redirect_uri: Option<String>,
    pub provider_slug: String,
    pub scopes: Vec<String>,
    pub auto_provision: bool,
    pub session_hours: i64,
    pub tenant_slug: String,
}

impl OidcSettings {
    pub fn is_enabled(&self) -> bool {
        self.issuer.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct AuthConfig {
    pub bootstrap: BootstrapConfig,
    pub totp: TotpSettings,
    pub oidc: OidcSettings,
}

#[derive(Debug, Clone)]
pub struct RateLimitConfig {
    pub settings: RateLimitSettings,
    pub redis_url: Option<SecretString>,
    pub redis_prefix: String,
    pub redis_operation_timeout_ms: u64,
    pub multi_instance: bool,
}

#[derive(Debug, Clone)]
pub struct SyncConfig {
    pub maintenance: SyncMaintenanceSettings,
    pub sse_heartbeat_seconds: u64,
}

#[derive(Debug, Clone)]
pub struct PreviewConfig {
    pub pack: PreviewPackSettings,
    pub cache_max_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct DavConfig {
    pub enabled: bool,
    pub internal_url: Option<String>,
    pub bind: String,
    pub max_upload_bytes: i64,
    pub default_lock_seconds: i64,
    pub max_lock_seconds: i64,
    pub propfind_max_resources: usize,
    pub copy_max_resources: usize,
    pub rate_limit_per_minute: u32,
}

#[derive(Debug, Clone)]
pub struct WebhookConfig {
    pub allow_private_networks: bool,
}

#[derive(Debug, Clone)]
pub struct WorkerProcessConfig {
    pub worker_id: Option<String>,
    pub queues: String,
    pub poll_ms: u64,
    pub sweep_ms: u64,
    pub lease_seconds: u64,
    pub retry_base_ms: u64,
    pub retry_max_ms: u64,
}

impl WorkerProcessConfig {
    pub fn queue_names(&self) -> Vec<String> {
        self.queues
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct PreviewWorkerProcessConfig {
    pub worker_id: Option<String>,
    pub poll_ms: u64,
    pub lease_seconds: u64,
    pub retry_base_ms: u64,
    pub retry_max_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub role: ServiceRole,
    pub server: ServerConfig,
    pub web: WebConfig,
    pub database: DatabaseConfig,
    pub storage: StorageConfig,
    pub auth: AuthConfig,
    pub rate_limit: RateLimitConfig,
    pub upload: UploadSettings,
    pub download: DownloadSettings,
    pub versions: VersionSettings,
    pub trash: TrashSettings,
    pub sync: SyncConfig,
    pub preview: PreviewConfig,
    pub dav: DavConfig,
    pub webhook: WebhookConfig,
    pub copy_max_files: i64,
    pub task_retention_days: i32,
    pub worker: WorkerProcessConfig,
    pub preview_worker: PreviewWorkerProcessConfig,
    pub warnings: Vec<ConfigWarning>,
}

impl StorageConfig {
    /// Convert validated storage settings into the low-level S3 adapter config.
    pub fn to_s3_config(&self) -> cloudfile_storage::S3Config {
        cloudfile_storage::S3Config {
            endpoint: self.endpoint.clone(),
            public_endpoint: self.public_endpoint.clone(),
            region: self.region.clone(),
            bucket: self.bucket.clone(),
            access_key_id: self.access_key_id.clone(),
            secret_access_key: self.secret_access_key.as_str().to_owned(),
            force_path_style: self.force_path_style,
            checksum_algorithm: self
                .checksum_algorithm
                .parse()
                .unwrap_or(cloudfile_storage::ChecksumAlgorithm::Crc64Nvme),
        }
    }
}

impl Config {
    /// Deterministic test configuration. Runtime entrypoints never use this;
    /// integration tests use it to construct state without mutating process
    /// environment variables.
    pub fn test_default(role: ServiceRole) -> Self {
        let source = ConfigSource::new()
            .set(
                "CLOUDFILE_DATABASE_URL",
                "postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile",
            )
            .set("CLOUDFILE_S3_ENDPOINT", "http://127.0.0.1:9000")
            .set("CLOUDFILE_S3_ACCESS_KEY_ID", "cloudfile-dev")
            .set(
                "CLOUDFILE_S3_SECRET_ACCESS_KEY",
                "cloudfile-dev-secret-0123456789",
            )
            .set("CLOUDFILE_TOTP_ENABLED", "true")
            .set(
                "CLOUDFILE_TOTP_ENCRYPTION_KEY",
                "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=",
            )
            .set("CLOUDFILE_WEB_BASE_URL", "http://127.0.0.1:5173")
            .set("CLOUDFILE_COOKIE_SECURE", "false")
            .set("CLOUDFILE_LOG_FORMAT", "text")
            .set("CLOUDFILE_BIND_ADDR", "127.0.0.1:8080")
            .set("CLOUDFILE_DAV_BIND", "0.0.0.0:8081")
            .set("CLOUDFILE_DAV_ENABLED", "false")
            .set("CLOUDFILE_MULTI_INSTANCE", "false")
            .set("CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS", "false");
        Self::from_source(role, &source).expect("test configuration must be valid")
    }

    pub fn from_env(role: ServiceRole) -> Result<Self, ConfigError> {
        Self::load(role, &ConfigSource::process(), false)
    }

    pub fn from_env_strict(role: ServiceRole) -> Result<Self, ConfigError> {
        Self::load(role, &ConfigSource::process(), true)
    }

    pub fn from_source(role: ServiceRole, source: &ConfigSource) -> Result<Self, ConfigError> {
        Self::load(role, source, false)
    }

    pub fn from_source_strict(
        role: ServiceRole,
        source: &ConfigSource,
    ) -> Result<Self, ConfigError> {
        Self::load(role, source, true)
    }

    fn load(role: ServiceRole, source: &ConfigSource, strict: bool) -> Result<Self, ConfigError> {
        let mut r = Reader::new(source);

        let server = ServerConfig {
            bind: r.socket_addr("CLOUDFILE_BIND_ADDR"),
            log_format: r.log_format("CLOUDFILE_LOG_FORMAT"),
        };
        let web = WebConfig {
            web_base_url: r.url("CLOUDFILE_WEB_BASE_URL").unwrap_or_default(),
            cookie_secure: r.bool_value("CLOUDFILE_COOKIE_SECURE"),
            session_hours: r.int_value("CLOUDFILE_SESSION_HOURS"),
            share_access_minutes: r.int_value("CLOUDFILE_SHARE_ACCESS_MINUTES"),
            file_request_max_file_bytes: r.int_value("CLOUDFILE_FILE_REQUEST_MAX_FILE_BYTES"),
        };
        if web.web_base_url.starts_with("https://") && !web.cookie_secure {
            r.warn(
                "CLOUDFILE_COOKIE_SECURE",
                "is false while CLOUDFILE_WEB_BASE_URL uses https://",
            );
        }
        if web.web_base_url.starts_with("http://") && web.cookie_secure {
            r.warn(
                "CLOUDFILE_COOKIE_SECURE",
                "is true while CLOUDFILE_WEB_BASE_URL uses http://",
            );
        }

        let database = DatabaseConfig {
            url: r.database_url(),
            max_connections: r.int_value("CLOUDFILE_DB_MAX_CONNECTIONS") as u32,
            acquire_timeout_seconds: r.int_value("CLOUDFILE_DB_ACQUIRE_TIMEOUT_SECONDS") as u64,
            idle_in_transaction_timeout_seconds: r
                .int_value("CLOUDFILE_DB_IDLE_IN_TRANSACTION_TIMEOUT_SECONDS")
                as u64,
        };

        let storage = StorageConfig {
            endpoint: r.url("CLOUDFILE_S3_ENDPOINT").unwrap_or_default(),
            public_endpoint: r.url("CLOUDFILE_S3_PUBLIC_ENDPOINT"),
            region: r.string_value("CLOUDFILE_S3_REGION").unwrap_or_default(),
            bucket: r.string_value("CLOUDFILE_S3_BUCKET").unwrap_or_default(),
            access_key_id: r
                .string_value("CLOUDFILE_S3_ACCESS_KEY_ID")
                .unwrap_or_default(),
            secret_access_key: SecretString::new(
                r.string_value("CLOUDFILE_S3_SECRET_ACCESS_KEY")
                    .unwrap_or_default(),
            ),
            force_path_style: r.bool_value("CLOUDFILE_S3_FORCE_PATH_STYLE"),
            checksum_algorithm: r.checksum("CLOUDFILE_S3_CHECKSUM"),
        };
        if role.requires_storage() {
            r.require_value("CLOUDFILE_S3_ENDPOINT", !storage.endpoint.is_empty());
            r.require_value(
                "CLOUDFILE_S3_ACCESS_KEY_ID",
                !storage.access_key_id.is_empty(),
            );
            r.require_value(
                "CLOUDFILE_S3_SECRET_ACCESS_KEY",
                !storage.secret_access_key.is_empty(),
            );
        }

        let bootstrap_username = r.string_value("CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME");
        let bootstrap_password = r
            .string_value("CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD")
            .map(SecretString::new);
        if bootstrap_username.is_some() && bootstrap_password.is_none() {
            r.require_value("CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD", false);
        }
        if bootstrap_username.is_none() && bootstrap_password.is_some() {
            r.require_value("CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME", false);
        }

        let totp_key = r.totp_key("CLOUDFILE_TOTP_ENCRYPTION_KEY");
        let totp = TotpSettings {
            enabled: r.bool_value("CLOUDFILE_TOTP_ENABLED"),
            encryption_key: totp_key,
            issuer: r.string_value("CLOUDFILE_TOTP_ISSUER").unwrap_or_default(),
            window: r.int_value("CLOUDFILE_TOTP_WINDOW"),
        };
        if role.is_api() && totp.enabled && totp.encryption_key.is_none() {
            r.issue(
                "CLOUDFILE_TOTP_ENCRYPTION_KEY",
                "is required when CLOUDFILE_TOTP_ENABLED=true; set CLOUDFILE_TOTP_ENABLED=false to temporarily disable TOTP",
            );
        }
        if totp.issuer.trim().is_empty() {
            r.issue("CLOUDFILE_TOTP_ISSUER", "must not be empty");
        }

        let oidc = parse_oidc(&mut r);

        let bootstrap = BootstrapConfig {
            admin_username: bootstrap_username,
            admin_password: bootstrap_password,
            tenant_slug: r.slug_value("CLOUDFILE_BOOTSTRAP_TENANT_SLUG"),
            tenant_name: r
                .string_value("CLOUDFILE_BOOTSTRAP_TENANT_NAME")
                .unwrap_or_default(),
        };

        let rate_limit_settings = RateLimitSettings {
            enabled: r.bool_value("CLOUDFILE_RATE_LIMIT_ENABLED"),
            api_per_minute: r.int_value("CLOUDFILE_RATE_LIMIT_PER_MINUTE") as u32,
            auth_per_minute: r.int_value("CLOUDFILE_RATE_LIMIT_AUTH_PER_MINUTE") as u32,
            upload_per_minute: r.int_value("CLOUDFILE_RATE_LIMIT_UPLOAD_PER_MINUTE") as u32,
            download_per_minute: r.int_value("CLOUDFILE_RATE_LIMIT_DOWNLOAD_PER_MINUTE") as u32,
            preview_per_minute: r.int_value("CLOUDFILE_RATE_LIMIT_PREVIEW_PER_MINUTE") as u32,
            max_concurrent_requests: r.int_value("CLOUDFILE_MAX_CONCURRENT_REQUESTS") as usize,
        };
        let redis_url = r.redis_url("CLOUDFILE_REDIS_URL");
        let multi_instance = r.bool_value("CLOUDFILE_MULTI_INSTANCE");
        if multi_instance && redis_url.is_none() {
            r.issue(
                "CLOUDFILE_REDIS_URL",
                "is required when CLOUDFILE_MULTI_INSTANCE=true (shared rate limiting)",
            );
        }
        let rate_limit = RateLimitConfig {
            settings: rate_limit_settings,
            redis_url,
            redis_prefix: r.string_value("CLOUDFILE_REDIS_PREFIX").unwrap_or_default(),
            redis_operation_timeout_ms: r.int_value("CLOUDFILE_REDIS_OPERATION_TIMEOUT_MS") as u64,
            multi_instance,
        };

        let upload = UploadSettings {
            single_threshold_bytes: r.int_value("CLOUDFILE_UPLOAD_SINGLE_THRESHOLD_BYTES"),
            default_space_quota_bytes: r.int_value("CLOUDFILE_DEFAULT_SPACE_QUOTA_BYTES"),
            idle_ttl_hours: UploadSettings::default().idle_ttl_hours,
            absolute_ttl_days: UploadSettings::default().absolute_ttl_days,
            presign_ttl_minutes: r.int_value("CLOUDFILE_UPLOAD_PRESIGN_TTL_MINUTES"),
            direct_upload_enabled: r.bool_value("CLOUDFILE_UPLOAD_DIRECT_ENABLED"),
            control_lease_seconds: r.int_value("CLOUDFILE_UPLOAD_CONTROL_LEASE_SECONDS"),
            stream_idle_timeout_seconds: r.int_value("CLOUDFILE_UPLOAD_STREAM_IDLE_TIMEOUT_SECONDS")
                as u64,
            stream_timeout_seconds: r.int_value("CLOUDFILE_UPLOAD_STREAM_TIMEOUT_SECONDS") as u64,
            max_concurrent_streams: r.int_value("CLOUDFILE_UPLOAD_MAX_CONCURRENT_STREAMS") as usize,
        };
        let download = DownloadSettings {
            direct_download_enabled: r.bool_value("CLOUDFILE_DOWNLOAD_DIRECT_ENABLED"),
            presign_ttl_minutes: r.int_value("CLOUDFILE_DOWNLOAD_PRESIGN_TTL_MINUTES"),
        };
        let versions = VersionSettings {
            enabled: r.bool_value("CLOUDFILE_VERSIONING_ENABLED"),
            max_versions_per_file: r.int_value("CLOUDFILE_VERSION_MAX_PER_FILE"),
            retention_days: r.int_value("CLOUDFILE_VERSION_RETENTION_DAYS"),
        };
        let trash = TrashSettings {
            retention_days: r.int_value("CLOUDFILE_TRASH_RETENTION_DAYS"),
        };
        let sync = SyncConfig {
            maintenance: SyncMaintenanceSettings {
                retention_days: r.int_value("CLOUDFILE_SYNC_RETENTION_DAYS"),
                compact_rows: r.int_value("CLOUDFILE_SYNC_COMPACT_ROWS"),
                compact_after_hours: r.int_value("CLOUDFILE_SYNC_COMPACT_AFTER_HOURS"),
            },
            sse_heartbeat_seconds: r.int_value("CLOUDFILE_SYNC_SSE_HEARTBEAT_SECONDS") as u64,
        };
        let copy_max_files = r.int_value("CLOUDFILE_COPY_MAX_FILES");
        let task_retention_days = r.int_value("CLOUDFILE_TASK_RETENTION_DAYS") as i32;

        let preview_pack_min = r.int_value("CLOUDFILE_PREVIEW_PACK_MIN_ASSETS") as usize;
        let preview_pack_max_assets = r.int_value("CLOUDFILE_PREVIEW_PACK_MAX_ASSETS") as usize;
        if preview_pack_min > 0 && preview_pack_min > preview_pack_max_assets {
            r.issue(
                "CLOUDFILE_PREVIEW_PACK_MIN_ASSETS",
                "must be 0 or less than or equal to CLOUDFILE_PREVIEW_PACK_MAX_ASSETS",
            );
        }
        let preview = PreviewConfig {
            pack: PreviewPackSettings {
                min_assets: preview_pack_min,
                max_assets: preview_pack_max_assets,
                max_bytes: r.int_value("CLOUDFILE_PREVIEW_PACK_MAX_BYTES") as u64,
            },
            cache_max_bytes: r.int_value("CLOUDFILE_PREVIEW_CACHE_MAX_BYTES") as usize,
        };

        let dav = DavConfig {
            enabled: r.bool_value("CLOUDFILE_DAV_ENABLED"),
            internal_url: r.url("CLOUDFILE_DAV_INTERNAL_URL"),
            bind: r.socket_addr("CLOUDFILE_DAV_BIND"),
            max_upload_bytes: r.int_value("CLOUDFILE_DAV_MAX_UPLOAD_BYTES"),
            default_lock_seconds: r.int_value("CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS"),
            max_lock_seconds: r.int_value("CLOUDFILE_DAV_LOCK_MAX_SECONDS"),
            propfind_max_resources: r.int_value("CLOUDFILE_DAV_PROPFIND_MAX_RESOURCES") as usize,
            copy_max_resources: r.int_value("CLOUDFILE_DAV_COPY_MAX_RESOURCES") as usize,
            rate_limit_per_minute: r.int_value("CLOUDFILE_DAV_RATE_LIMIT_PER_MINUTE") as u32,
        };
        if dav.default_lock_seconds > dav.max_lock_seconds {
            r.issue(
                "CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS",
                "must be less than or equal to CLOUDFILE_DAV_LOCK_MAX_SECONDS",
            );
        }

        let webhook = WebhookConfig {
            allow_private_networks: r.bool_value("CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS"),
        };

        let worker = WorkerProcessConfig {
            worker_id: r.string_value("CLOUDFILE_WORKER_ID"),
            queues: r
                .string_value("CLOUDFILE_WORKER_QUEUES")
                .unwrap_or_default(),
            poll_ms: r.int_value("CLOUDFILE_WORKER_POLL_MS") as u64,
            sweep_ms: r.int_value("CLOUDFILE_WORKER_SWEEP_MS") as u64,
            lease_seconds: r.int_value("CLOUDFILE_WORKER_LEASE_SECONDS") as u64,
            retry_base_ms: r.int_value("CLOUDFILE_WORKER_RETRY_BASE_MS") as u64,
            retry_max_ms: r.int_value("CLOUDFILE_WORKER_RETRY_MAX_MS") as u64,
        };
        if worker.queue_names().is_empty() {
            r.issue("CLOUDFILE_WORKER_QUEUES", "must contain at least one queue");
        }
        if worker.retry_max_ms < worker.retry_base_ms {
            r.issue(
                "CLOUDFILE_WORKER_RETRY_MAX_MS",
                "must be greater than or equal to CLOUDFILE_WORKER_RETRY_BASE_MS",
            );
        }

        let preview_worker = PreviewWorkerProcessConfig {
            worker_id: r.string_value("CLOUDFILE_PREVIEW_WORKER_ID"),
            poll_ms: r.int_value("CLOUDFILE_PREVIEW_POLL_MS") as u64,
            lease_seconds: r.int_value("CLOUDFILE_PREVIEW_LEASE_SECONDS") as u64,
            retry_base_ms: r.int_value("CLOUDFILE_PREVIEW_RETRY_BASE_MS") as u64,
            retry_max_ms: r.int_value("CLOUDFILE_PREVIEW_RETRY_MAX_MS") as u64,
        };
        if preview_worker.retry_max_ms < preview_worker.retry_base_ms {
            r.issue(
                "CLOUDFILE_PREVIEW_RETRY_MAX_MS",
                "must be greater than or equal to CLOUDFILE_PREVIEW_RETRY_BASE_MS",
            );
        }

        let mut warnings = std::mem::take(&mut r.warnings);
        warnings.extend(r.unknown_variable_warnings());
        if strict {
            for warning in &warnings {
                r.issue(
                    &warning.variable,
                    format!("{} (strict mode)", warning.message),
                );
            }
        }
        if !r.issues.is_empty() {
            return Err(ConfigError { issues: r.issues });
        }

        Ok(Self {
            role,
            server,
            web,
            database,
            storage,
            auth: AuthConfig {
                bootstrap,
                totp,
                oidc,
            },
            rate_limit,
            upload,
            download,
            versions,
            trash,
            sync,
            preview,
            dav,
            webhook,
            copy_max_files,
            task_retention_days,
            worker,
            preview_worker,
            warnings,
        })
    }
}

fn parse_oidc(r: &mut Reader<'_>) -> OidcSettings {
    let issuer = r.url("CLOUDFILE_OIDC_ISSUER");
    let web_base_url = r
        .url("CLOUDFILE_WEB_BASE_URL")
        .unwrap_or_else(|| "http://127.0.0.1:5173".to_owned());
    let internal_base = r.url("CLOUDFILE_OIDC_INTERNAL_BASE");
    let client_id = r.string_value("CLOUDFILE_OIDC_CLIENT_ID");
    let client_secret = r
        .string_value("CLOUDFILE_OIDC_CLIENT_SECRET")
        .map(SecretString::new);
    let redirect_uri = r.url("CLOUDFILE_OIDC_REDIRECT_URI");
    let provider_slug = r.slug_value("CLOUDFILE_OIDC_PROVIDER_SLUG");
    let scopes_raw = r.string_value("CLOUDFILE_OIDC_SCOPES").unwrap_or_default();
    let scopes: Vec<String> = scopes_raw.split_whitespace().map(str::to_owned).collect();
    let auto_provision = r.bool_value("CLOUDFILE_OIDC_AUTO_PROVISION");
    let session_hours = r.int_value("CLOUDFILE_OIDC_SESSION_HOURS");
    let tenant_slug = r.slug_value("CLOUDFILE_OIDC_TENANT_SLUG");

    let other_present = [
        "CLOUDFILE_OIDC_CLIENT_ID",
        "CLOUDFILE_OIDC_CLIENT_SECRET",
        "CLOUDFILE_OIDC_REDIRECT_URI",
        "CLOUDFILE_OIDC_INTERNAL_BASE",
        "CLOUDFILE_OIDC_PROVIDER_SLUG",
        "CLOUDFILE_OIDC_SCOPES",
        "CLOUDFILE_OIDC_AUTO_PROVISION",
        "CLOUDFILE_OIDC_SESSION_HOURS",
        "CLOUDFILE_OIDC_TENANT_SLUG",
    ]
    .iter()
    .any(|name| r.present(name));

    if issuer.is_none() {
        if other_present {
            r.issue(
                "CLOUDFILE_OIDC_ISSUER",
                "is required when other CLOUDFILE_OIDC_* variables are set",
            );
        }
        return OidcSettings {
            issuer,
            web_base_url,
            internal_base,
            client_id,
            client_secret,
            redirect_uri,
            provider_slug,
            scopes,
            auto_provision,
            session_hours,
            tenant_slug,
        };
    }

    if client_id.is_none() {
        r.issue(
            "CLOUDFILE_OIDC_CLIENT_ID",
            "is required when OIDC is enabled",
        );
    }
    if redirect_uri.is_none() {
        r.issue(
            "CLOUDFILE_OIDC_REDIRECT_URI",
            "is required when OIDC is enabled",
        );
    }
    if !scopes.iter().any(|scope| scope == "openid") {
        r.issue("CLOUDFILE_OIDC_SCOPES", "must include the 'openid' scope");
    }

    OidcSettings {
        issuer,
        web_base_url,
        internal_base,
        client_id,
        client_secret,
        redirect_uri,
        provider_slug,
        scopes,
        auto_provision,
        session_hours,
        tenant_slug,
    }
}

pub fn decode_totp_key(raw: &str) -> Result<[u8; 32], String> {
    let raw = raw.trim();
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
        .map_err(|_| "must be a 32-byte key encoded as base64 or 64 hex characters".to_owned())?;
    bytes
        .try_into()
        .map_err(|_| "must decode to exactly 32 bytes".to_owned())
}

struct Reader<'a> {
    source: &'a ConfigSource,
    issues: Vec<ConfigIssue>,
    warnings: Vec<ConfigWarning>,
}

impl<'a> Reader<'a> {
    fn new(source: &'a ConfigSource) -> Self {
        Self {
            source,
            issues: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn spec(&self, name: &str) -> &'static EnvSpec {
        find_spec(name).unwrap_or_else(|| panic!("missing config schema entry for {name}"))
    }

    fn raw(&self, name: &str) -> Option<&'a str> {
        self.source
            .get(name)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    fn present(&self, name: &str) -> bool {
        self.raw(name).is_some()
    }

    fn default_raw(&self, name: &str) -> Option<&'static str> {
        self.spec(name).default
    }

    fn issue(&mut self, variable: &str, message: impl Into<String>) {
        self.issues.push(ConfigIssue {
            variable: variable.to_owned(),
            message: message.into(),
        });
    }

    fn warn(&mut self, variable: &str, message: impl Into<String>) {
        self.warnings.push(ConfigWarning {
            variable: variable.to_owned(),
            message: message.into(),
        });
    }

    fn require_value(&mut self, variable: &str, present: bool) {
        if !present {
            self.issue(variable, "is required for this service role");
        }
    }

    fn parse_bool(&self, raw: &str) -> Option<bool> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        }
    }

    fn bool_value(&mut self, name: &str) -> bool {
        let raw = self.raw(name).or_else(|| self.default_raw(name));
        let Some(raw) = raw else {
            self.issue(name, "is required");
            return false;
        };
        match self.parse_bool(raw) {
            Some(value) => value,
            None => {
                self.issue(name, "must be a boolean (true/false/1/0/yes/no/on/off)");
                false
            }
        }
    }

    fn int_value(&mut self, name: &str) -> i64 {
        let raw = self.raw(name).or_else(|| self.default_raw(name));
        let Some(raw) = raw else {
            self.issue(name, "is required");
            return 0;
        };
        let Ok(value) = raw.parse::<i64>() else {
            self.issue(name, "must be an integer");
            return 0;
        };
        let spec = self.spec(name);
        if let Some(min) = spec.min
            && value < min
        {
            self.issue(name, format!("must be >= {min}"));
        }
        if let Some(max) = spec.max
            && value > max
        {
            self.issue(name, format!("must be <= {max}"));
        }
        value
    }

    fn string_value(&mut self, name: &str) -> Option<String> {
        if let Some(raw) = self.raw(name) {
            Some(raw.to_owned())
        } else {
            self.default_raw(name).map(str::to_owned)
        }
    }

    fn slug_value(&mut self, name: &str) -> String {
        let Some(value) = self.string_value(name) else {
            self.issue(name, "is required");
            return String::new();
        };
        if !(1..=63).contains(&value.len())
            || !value
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        {
            self.issue(name, "must be 1-63 lowercase letters, digits or '-'");
        }
        value
    }

    fn socket_addr(&mut self, name: &str) -> String {
        let Some(value) = self.string_value(name) else {
            self.issue(name, "is required");
            return String::new();
        };
        if value.parse::<SocketAddr>().is_err() {
            self.issue(name, "must be a socket address such as 0.0.0.0:8080");
        }
        value
    }

    fn url(&mut self, name: &str) -> Option<String> {
        let explicit = self.raw(name).map(str::to_owned);
        let value = explicit
            .clone()
            .or_else(|| self.default_raw(name).map(str::to_owned))?;
        let trimmed = value.trim().trim_end_matches('/').to_owned();
        match parse_http_url(&trimmed) {
            Ok(()) => Some(trimmed),
            Err(message) => {
                self.issue(name, message);
                Some(trimmed)
            }
        }
    }

    fn database_url(&mut self) -> SecretString {
        let primary = self.raw("CLOUDFILE_DATABASE_URL").map(str::to_owned);
        let alias = self.raw("DATABASE_URL").map(str::to_owned);
        if let (Some(primary), Some(alias)) = (&primary, &alias)
            && primary != alias
        {
            self.warn(
                "DATABASE_URL",
                "ignored because CLOUDFILE_DATABASE_URL is set",
            );
        }
        let (variable, value) = if let Some(value) = primary {
            ("CLOUDFILE_DATABASE_URL", value)
        } else if let Some(value) = alias {
            ("DATABASE_URL", value)
        } else {
            self.issue(
                "CLOUDFILE_DATABASE_URL",
                "is required (or set DATABASE_URL)",
            );
            return SecretString::new("");
        };
        if let Err(message) = parse_database_url(&value) {
            self.issue(variable, message);
        }
        SecretString::new(value)
    }

    fn redis_url(&mut self, name: &str) -> Option<SecretString> {
        let value = self.raw(name)?.to_owned();
        if redis::Client::open(value.as_str()).is_err() {
            self.issue(name, "must be a valid Redis URL (redis:// or rediss://)");
        }
        Some(SecretString::new(value))
    }

    fn totp_key(&mut self, name: &str) -> Option<SecretString> {
        let value = self.raw(name)?.to_owned();
        if let Err(message) = decode_totp_key(&value) {
            self.issue(name, message);
        }
        Some(SecretString::new(value))
    }

    fn checksum(&mut self, name: &str) -> String {
        let Some(value) = self.string_value(name) else {
            self.issue(name, "is required");
            return String::new();
        };
        let normalized = value.trim().to_ascii_uppercase().replace('_', "-");
        match normalized.as_str() {
            "CRC64NVME" | "CRC64-NVME" => "CRC64NVME".to_owned(),
            "CRC32C" => "CRC32C".to_owned(),
            "SHA256" | "SHA-256" => "SHA-256".to_owned(),
            _ => {
                self.issue(name, "must be one of CRC64NVME, CRC32C or SHA-256");
                "CRC64NVME".to_owned()
            }
        }
    }

    fn log_format(&mut self, name: &str) -> LogFormat {
        let Some(value) = self.string_value(name) else {
            self.issue(name, "is required");
            return LogFormat::Text;
        };
        match value.to_ascii_lowercase().as_str() {
            "text" | "plain" => LogFormat::Text,
            "json" => LogFormat::Json,
            _ => {
                self.issue(name, "must be 'text' or 'json'");
                LogFormat::Text
            }
        }
    }

    fn unknown_variable_warnings(&self) -> Vec<ConfigWarning> {
        self.source
            .keys()
            .filter(|name| name.starts_with("CLOUDFILE_") && find_spec(name).is_none())
            .map(|name| ConfigWarning {
                variable: name.to_owned(),
                message: "is not declared in the configuration schema".to_owned(),
            })
            .collect()
    }
}

fn parse_http_url(raw: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw).map_err(|_| "must be an absolute http(s) URL".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("must be an absolute http(s) URL".to_owned());
    }
    Ok(())
}

fn parse_database_url(raw: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw).map_err(|_| "must be a PostgreSQL URL".to_owned())?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") || parsed.host_str().is_none() {
        return Err("must be a PostgreSQL URL (postgres:// or postgresql://)".to_owned());
    }
    Ok(())
}

/// Serializable metadata entry used by `cloudfile config schema`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaEntry {
    pub name: &'static str,
    pub section: ConfigSection,
    pub kind: ValueKind,
    pub default: Option<&'static str>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub roles: Vec<&'static str>,
    pub scope: ConfigScope,
    pub secret: bool,
    pub description: &'static str,
}

pub fn schema_entries() -> Vec<SchemaEntry> {
    schema::ENV_SPECS
        .iter()
        .map(|spec| SchemaEntry {
            name: spec.name,
            section: spec.section,
            kind: spec.kind,
            default: spec.default,
            min: spec.min,
            max: spec.max,
            roles: spec.roles.role_names(),
            scope: spec.scope,
            secret: spec.secret,
            description: spec.description,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_api() -> ConfigSource {
        ConfigSource::new()
            .set(
                "CLOUDFILE_DATABASE_URL",
                "postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile",
            )
            .set("CLOUDFILE_S3_ENDPOINT", "http://127.0.0.1:9000")
            .set("CLOUDFILE_S3_ACCESS_KEY_ID", "access")
            .set("CLOUDFILE_S3_SECRET_ACCESS_KEY", "secret-value")
            .set("CLOUDFILE_TOTP_ENABLED", "false")
            .set("CLOUDFILE_COOKIE_SECURE", "false")
            .set("CLOUDFILE_WEB_BASE_URL", "http://127.0.0.1:5173")
            .set("CLOUDFILE_LOG_FORMAT", "text")
            .set("CLOUDFILE_DAV_ENABLED", "false")
            .set("CLOUDFILE_MULTI_INSTANCE", "false")
            .set("CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS", "false")
            .set(
                "CLOUDFILE_TOTP_ENCRYPTION_KEY",
                "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=",
            )
            .set("CLOUDFILE_LOG_FORMAT", "text")
            .set("CLOUDFILE_BIND_ADDR", "127.0.0.1:8080")
            .set("CLOUDFILE_DAV_BIND", "0.0.0.0:8081")
            .set("CLOUDFILE_WORKER_QUEUES", "cleanup")
            .set("CLOUDFILE_WORKER_RETRY_BASE_MS", "5000")
            .set("CLOUDFILE_WORKER_RETRY_MAX_MS", "300000")
            .set("CLOUDFILE_PREVIEW_RETRY_BASE_MS", "5000")
            .set("CLOUDFILE_PREVIEW_RETRY_MAX_MS", "300000")
    }

    #[test]
    fn defaults_and_basic_config_parse() {
        let source = base_api();
        let config = Config::from_source(ServiceRole::Api, &source).expect("valid config");
        assert_eq!(config.server.bind, "127.0.0.1:8080");
        assert_eq!(config.server.log_format, LogFormat::Text);
        assert_eq!(config.web.session_hours, 12);
        assert_eq!(config.rate_limit.settings.api_per_minute, 1200);
        assert_eq!(config.storage.region, "us-east-1");
        assert_eq!(config.dav.max_upload_bytes, 5 * 1024 * 1024 * 1024);
        assert!(!config.dav.enabled);
    }

    #[test]
    fn invalid_boolean_is_reported() {
        let source = base_api().set("CLOUDFILE_COOKIE_SECURE", "maybe");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("invalid bool");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_COOKIE_SECURE")
        );
    }

    #[test]
    fn invalid_integer_range_is_reported() {
        let source = base_api().set("CLOUDFILE_SESSION_HOURS", "0");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("invalid int");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_SESSION_HOURS")
        );
    }

    #[test]
    fn invalid_url_is_reported() {
        let source = base_api().set("CLOUDFILE_WEB_BASE_URL", "ftp://example.com");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("invalid url");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_WEB_BASE_URL")
        );
    }

    #[test]
    fn multi_instance_requires_redis_url() {
        let source = base_api().set("CLOUDFILE_MULTI_INSTANCE", "true");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("missing redis");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_REDIS_URL")
        );

        let source = source.set("CLOUDFILE_REDIS_URL", "redis://127.0.0.1:6379/0");
        let config = Config::from_source(ServiceRole::Api, &source).expect("valid redis");
        assert!(config.rate_limit.multi_instance);
        assert!(config.rate_limit.redis_url.is_some());
    }

    #[test]
    fn invalid_redis_url_is_reported() {
        let source = base_api().set("CLOUDFILE_REDIS_URL", "http://not-redis");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("invalid redis");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_REDIS_URL")
        );
    }

    #[test]
    fn oidc_requires_complete_group() {
        let source = base_api().set("CLOUDFILE_OIDC_ISSUER", "https://idp.example.com");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("partial oidc");
        let vars: Vec<_> = error
            .issues
            .iter()
            .map(|issue| issue.variable.as_str())
            .collect();
        assert!(vars.contains(&"CLOUDFILE_OIDC_CLIENT_ID"));
        assert!(vars.contains(&"CLOUDFILE_OIDC_REDIRECT_URI"));

        let source = base_api()
            .set("CLOUDFILE_OIDC_ISSUER", "https://idp.example.com")
            .set("CLOUDFILE_OIDC_CLIENT_ID", "cloudfile")
            .set(
                "CLOUDFILE_OIDC_REDIRECT_URI",
                "https://drive.example.com/api/v1/auth/oidc/dex/callback",
            );
        let config = Config::from_source(ServiceRole::Api, &source).expect("valid oidc");
        assert!(config.auth.oidc.is_enabled());
        assert_eq!(config.auth.oidc.provider_slug, "dex");
    }

    #[test]
    fn totp_enabled_requires_valid_key_for_api_only() {
        let source = base_api()
            .set("CLOUDFILE_TOTP_ENABLED", "true")
            .unset("CLOUDFILE_TOTP_ENCRYPTION_KEY");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("missing key");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_TOTP_ENCRYPTION_KEY")
        );

        let source = base_api()
            .set("CLOUDFILE_TOTP_ENABLED", "true")
            .set("CLOUDFILE_TOTP_ENCRYPTION_KEY", "not-a-valid-key");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("invalid key");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_TOTP_ENCRYPTION_KEY")
        );

        let source = base_api()
            .set("CLOUDFILE_TOTP_ENABLED", "true")
            .unset("CLOUDFILE_TOTP_ENCRYPTION_KEY");
        Config::from_source(ServiceRole::Worker, &source).expect("worker does not need key");

        let source = base_api().set("CLOUDFILE_TOTP_ENABLED", "true").set(
            "CLOUDFILE_TOTP_ENCRYPTION_KEY",
            "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=",
        );
        let config = Config::from_source(ServiceRole::Api, &source).expect("valid key");
        assert!(config.auth.totp.enabled);
    }

    #[test]
    fn storage_required_only_for_storage_roles() {
        let source = ConfigSource::new()
            .set(
                "CLOUDFILE_DATABASE_URL",
                "postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile",
            )
            .set("CLOUDFILE_TOTP_ENABLED", "false");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("missing storage");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_S3_ENDPOINT")
        );
        Config::from_source(ServiceRole::Migrate, &source).expect("migrate only needs db");
    }

    #[test]
    fn dav_and_preview_cross_field_validation() {
        let source = base_api()
            .set("CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS", "999999")
            .set("CLOUDFILE_DAV_LOCK_MAX_SECONDS", "86400");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("lock range");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS")
        );

        let source = base_api()
            .set("CLOUDFILE_PREVIEW_PACK_MIN_ASSETS", "512")
            .set("CLOUDFILE_PREVIEW_PACK_MAX_ASSETS", "256");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("pack order");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_PREVIEW_PACK_MIN_ASSETS")
        );
    }

    #[test]
    fn unknown_cloufile_variable_is_warning_unless_strict() {
        let source = base_api().set("CLOUDFILE_UNKNOWN_OPTION", "x");
        let config = Config::from_source(ServiceRole::Api, &source).expect("warning only");
        assert!(
            config
                .warnings
                .iter()
                .any(|warning| warning.variable == "CLOUDFILE_UNKNOWN_OPTION")
        );
        let error = Config::from_source_strict(ServiceRole::Api, &source).expect_err("strict");
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.variable == "CLOUDFILE_UNKNOWN_OPTION")
        );
    }

    #[test]
    fn secrets_are_redacted_in_debug_and_errors() {
        let source = base_api().set("CLOUDFILE_S3_SECRET_ACCESS_KEY", "top-secret");
        let config = Config::from_source(ServiceRole::Api, &source).expect("valid");
        let debug = format!("{config:?}");
        assert!(!debug.contains("top-secret"));
        assert!(debug.contains("SecretString(***)"));

        let source = base_api().set("CLOUDFILE_DATABASE_URL", "not-a-url-secret");
        let error = Config::from_source(ServiceRole::Api, &source).expect_err("bad db");
        let text = error.to_string();
        assert!(!text.contains("not-a-url-secret"));
    }

    #[test]
    fn schema_has_unique_names_and_known_variables() {
        let mut names = std::collections::BTreeSet::new();
        for entry in schema::ENV_SPECS {
            assert!(
                names.insert(entry.name),
                "duplicate schema entry {}",
                entry.name
            );
        }
        for required in [
            "CLOUDFILE_DATABASE_URL",
            "CLOUDFILE_S3_ENDPOINT",
            "CLOUDFILE_TOTP_ENCRYPTION_KEY",
            "CLOUDFILE_RATE_LIMIT_ENABLED",
            "CLOUDFILE_DAV_ENABLED",
            "CLOUDFILE_EDGE_TRUSTED_PROXIES",
        ] {
            assert!(find_spec(required).is_some(), "missing schema {required}");
        }
        assert!(
            schema_entries()
                .iter()
                .any(|entry| entry.name == "CLOUDFILE_TOTP_ENCRYPTION_KEY")
        );
    }

    #[test]
    fn database_pool_and_upload_stream_settings_are_parsed_and_validated() {
        let source = base_api()
            .set("CLOUDFILE_DB_MAX_CONNECTIONS", "12")
            .set("CLOUDFILE_DB_ACQUIRE_TIMEOUT_SECONDS", "9")
            .set("CLOUDFILE_DB_IDLE_IN_TRANSACTION_TIMEOUT_SECONDS", "45")
            .set("CLOUDFILE_UPLOAD_CONTROL_LEASE_SECONDS", "90")
            .set("CLOUDFILE_UPLOAD_STREAM_IDLE_TIMEOUT_SECONDS", "12")
            .set("CLOUDFILE_UPLOAD_STREAM_TIMEOUT_SECONDS", "1800")
            .set("CLOUDFILE_UPLOAD_MAX_CONCURRENT_STREAMS", "7");
        let config = Config::from_source(ServiceRole::Api, &source).expect("valid settings");
        assert_eq!(config.database.max_connections, 12);
        assert_eq!(config.database.acquire_timeout_seconds, 9);
        assert_eq!(config.database.idle_in_transaction_timeout_seconds, 45);
        assert_eq!(config.upload.control_lease_seconds, 90);
        assert_eq!(config.upload.stream_idle_timeout_seconds, 12);
        assert_eq!(config.upload.stream_timeout_seconds, 1800);
        assert_eq!(config.upload.max_concurrent_streams, 7);

        let defaults = Config::from_source(ServiceRole::Api, &base_api()).expect("defaults");
        assert_eq!(defaults.database.max_connections, 20);
        assert_eq!(defaults.upload.max_concurrent_streams, 32);

        for (variable, value) in [
            ("CLOUDFILE_DB_MAX_CONNECTIONS", "0"),
            ("CLOUDFILE_DB_ACQUIRE_TIMEOUT_SECONDS", "0"),
            ("CLOUDFILE_DB_IDLE_IN_TRANSACTION_TIMEOUT_SECONDS", "0"),
            ("CLOUDFILE_UPLOAD_CONTROL_LEASE_SECONDS", "1"),
            ("CLOUDFILE_UPLOAD_STREAM_IDLE_TIMEOUT_SECONDS", "0"),
            ("CLOUDFILE_UPLOAD_MAX_CONCURRENT_STREAMS", "0"),
        ] {
            let invalid = base_api().set(variable, value);
            let error = Config::from_source(ServiceRole::Api, &invalid).expect_err("invalid range");
            assert!(
                error.issues.iter().any(|issue| issue.variable == variable),
                "missing issue for {variable}: {error}"
            );
        }
    }
}
