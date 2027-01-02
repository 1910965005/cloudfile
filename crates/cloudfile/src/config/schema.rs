//! Static configuration schema shared by runtime validation, the CLI
//! `config` commands, and generated documentation / environment templates.

use serde::Serialize;

pub const ROLE_API: u8 = 1 << 0;
pub const ROLE_WORKER: u8 = 1 << 1;
pub const ROLE_DAV: u8 = 1 << 2;
pub const ROLE_PREVIEW_WORKER: u8 = 1 << 3;
pub const ROLE_MIGRATE: u8 = 1 << 4;
pub const ROLE_DB_CHECK: u8 = 1 << 5;
pub const ROLE_ADMIN_RESET_TOTP: u8 = 1 << 6;

/// Roles that consume an environment variable. Documentation-only and
/// deployment-only variables have an empty mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleMask(pub u8);

impl RoleMask {
    pub const fn contains(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn role_names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        for (bit, name) in [
            (ROLE_API, "api"),
            (ROLE_WORKER, "worker"),
            (ROLE_DAV, "dav"),
            (ROLE_PREVIEW_WORKER, "preview-worker"),
            (ROLE_MIGRATE, "migrate"),
            (ROLE_DB_CHECK, "db-check"),
            (ROLE_ADMIN_RESET_TOTP, "admin-reset-totp"),
        ] {
            if self.contains(bit) {
                names.push(name);
            }
        }
        names
    }
}

pub const R_NONE: RoleMask = RoleMask(0);
pub const R_API: RoleMask = RoleMask(ROLE_API);
pub const R_WORKER: RoleMask = RoleMask(ROLE_WORKER);
pub const R_DAV: RoleMask = RoleMask(ROLE_DAV);
pub const R_PREVIEW: RoleMask = RoleMask(ROLE_PREVIEW_WORKER);
pub const R_API_WORKER: RoleMask = RoleMask(ROLE_API | ROLE_WORKER);
pub const R_API_DAV: RoleMask = RoleMask(ROLE_API | ROLE_DAV);
pub const R_STORAGE: RoleMask = RoleMask(ROLE_API | ROLE_WORKER | ROLE_DAV | ROLE_PREVIEW_WORKER);
pub const R_DB: RoleMask = RoleMask(
    ROLE_API
        | ROLE_WORKER
        | ROLE_DAV
        | ROLE_PREVIEW_WORKER
        | ROLE_MIGRATE
        | ROLE_DB_CHECK
        | ROLE_ADMIN_RESET_TOTP,
);
pub const R_ALL: RoleMask = R_DB;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigScope {
    Server,
    Edge,
    Compose,
    Script,
    Test,
    Client,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigSection {
    Server,
    Web,
    Database,
    Storage,
    Auth,
    Totp,
    Oidc,
    RateLimit,
    Redis,
    Upload,
    Download,
    Version,
    Trash,
    Sync,
    Preview,
    Dav,
    Webhook,
    Worker,
    PreviewWorker,
    Edge,
    Compose,
    Script,
    Test,
    Client,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ValueKind {
    Bool,
    Int,
    Url,
    SocketAddr,
    Slug,
    String,
    Secret,
    Checksum,
    LogFormat,
    DatabaseUrl,
    RedisUrl,
    TotpKey,
}

#[derive(Debug, Clone, Copy)]
pub struct EnvSpec {
    pub name: &'static str,
    pub section: ConfigSection,
    pub kind: ValueKind,
    pub default: Option<&'static str>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub roles: RoleMask,
    pub scope: ConfigScope,
    pub secret: bool,
    pub description: &'static str,
}

macro_rules! define_env {
    ($name:literal, $section:ident, $kind:ident, $default:expr, $min:expr, $max:expr, $roles:expr, $scope:ident, $secret:literal, $desc:literal) => {
        EnvSpec {
            name: $name,
            section: ConfigSection::$section,
            kind: ValueKind::$kind,
            default: $default,
            min: $min,
            max: $max,
            roles: $roles,
            scope: ConfigScope::$scope,
            secret: $secret,
            description: $desc,
        }
    };
}

/// Single source of truth for all supported environment variable names.
pub const ENV_SPECS: &[EnvSpec] = &[
    // --- Server / web ------------------------------------------------------
    define_env!(
        "CLOUDFILE_BIND_ADDR",
        Server,
        SocketAddr,
        Some("127.0.0.1:8080"),
        None,
        None,
        R_API,
        Server,
        false,
        "HTTP API listen address"
    ),
    define_env!(
        "CLOUDFILE_LOG_FORMAT",
        Server,
        LogFormat,
        Some("text"),
        None,
        None,
        R_ALL,
        Server,
        false,
        "Log output format: text or json"
    ),
    define_env!(
        "CLOUDFILE_WEB_BASE_URL",
        Web,
        Url,
        Some("http://127.0.0.1:5173"),
        None,
        None,
        R_API,
        Server,
        false,
        "Public browser-facing site origin"
    ),
    define_env!(
        "CLOUDFILE_COOKIE_SECURE",
        Web,
        Bool,
        Some("false"),
        None,
        None,
        R_API,
        Server,
        false,
        "Mark browser session cookies Secure (HTTPS deployments)"
    ),
    define_env!(
        "CLOUDFILE_SESSION_HOURS",
        Web,
        Int,
        Some("12"),
        Some(1),
        Some(720),
        R_API,
        Server,
        false,
        "Browser session lifetime in hours"
    ),
    define_env!(
        "CLOUDFILE_SHARE_ACCESS_MINUTES",
        Web,
        Int,
        Some("30"),
        Some(5),
        Some(1440),
        R_API,
        Server,
        false,
        "Public share password-unlock session lifetime in minutes"
    ),
    define_env!(
        "CLOUDFILE_FILE_REQUEST_MAX_FILE_BYTES",
        Web,
        Int,
        Some("104857600"),
        Some(1),
        Some(104857600),
        R_API,
        Server,
        false,
        "Maximum single file size for public file requests"
    ),
    // --- Database ----------------------------------------------------------
    define_env!(
        "CLOUDFILE_DATABASE_URL",
        Database,
        DatabaseUrl,
        None,
        None,
        None,
        R_ALL,
        Server,
        true,
        "PostgreSQL connection URL"
    ),
    define_env!(
        "CLOUDFILE_DB_MAX_CONNECTIONS",
        Database,
        Int,
        Some("20"),
        Some(1),
        Some(200),
        R_DB,
        Server,
        false,
        "Maximum PostgreSQL pool connections per process"
    ),
    define_env!(
        "CLOUDFILE_DB_ACQUIRE_TIMEOUT_SECONDS",
        Database,
        Int,
        Some("5"),
        Some(1),
        Some(300),
        R_DB,
        Server,
        false,
        "PostgreSQL pool connection acquire timeout in seconds"
    ),
    define_env!(
        "CLOUDFILE_DB_IDLE_IN_TRANSACTION_TIMEOUT_SECONDS",
        Database,
        Int,
        Some("30"),
        Some(1),
        Some(3600),
        R_DB,
        Server,
        false,
        "PostgreSQL idle-in-transaction session timeout in seconds"
    ),
    define_env!(
        "DATABASE_URL",
        Database,
        DatabaseUrl,
        None,
        None,
        None,
        R_ALL,
        Server,
        true,
        "Legacy PostgreSQL URL alias when CLOUDFILE_DATABASE_URL is unset"
    ),
    // --- Object storage ----------------------------------------------------
    define_env!(
        "CLOUDFILE_S3_ENDPOINT",
        Storage,
        Url,
        None,
        None,
        None,
        R_STORAGE,
        Server,
        false,
        "S3-compatible object storage endpoint"
    ),
    define_env!(
        "CLOUDFILE_S3_PUBLIC_ENDPOINT",
        Storage,
        Url,
        None,
        None,
        None,
        R_STORAGE,
        Server,
        false,
        "Browser-reachable endpoint used for presigned URLs"
    ),
    define_env!(
        "CLOUDFILE_S3_REGION",
        Storage,
        String,
        Some("us-east-1"),
        None,
        None,
        R_STORAGE,
        Server,
        false,
        "S3 region"
    ),
    define_env!(
        "CLOUDFILE_S3_BUCKET",
        Storage,
        String,
        Some("cloudfile"),
        None,
        None,
        R_STORAGE,
        Server,
        false,
        "S3 bucket name"
    ),
    define_env!(
        "CLOUDFILE_S3_ACCESS_KEY_ID",
        Storage,
        String,
        None,
        None,
        None,
        R_STORAGE,
        Server,
        false,
        "S3 access key id"
    ),
    define_env!(
        "CLOUDFILE_S3_SECRET_ACCESS_KEY",
        Storage,
        Secret,
        None,
        None,
        None,
        R_STORAGE,
        Server,
        true,
        "S3 secret access key"
    ),
    define_env!(
        "CLOUDFILE_S3_FORCE_PATH_STYLE",
        Storage,
        Bool,
        Some("true"),
        None,
        None,
        R_STORAGE,
        Server,
        false,
        "Use path-style S3 addressing"
    ),
    define_env!(
        "CLOUDFILE_S3_CHECKSUM",
        Storage,
        Checksum,
        Some("CRC64NVME"),
        None,
        None,
        R_STORAGE,
        Server,
        false,
        "S3 checksum algorithm: CRC64NVME, CRC32C or SHA-256"
    ),
    // --- Auth / bootstrap --------------------------------------------------
    define_env!(
        "CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME",
        Auth,
        String,
        None,
        None,
        None,
        R_API,
        Server,
        false,
        "Optional first local administrator username"
    ),
    define_env!(
        "CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD",
        Auth,
        Secret,
        None,
        None,
        None,
        R_API,
        Server,
        true,
        "Optional first local administrator password"
    ),
    define_env!(
        "CLOUDFILE_BOOTSTRAP_TENANT_SLUG",
        Auth,
        Slug,
        Some("default"),
        None,
        None,
        R_API,
        Server,
        false,
        "Bootstrap tenant slug"
    ),
    define_env!(
        "CLOUDFILE_BOOTSTRAP_TENANT_NAME",
        Auth,
        String,
        Some("Default tenant"),
        None,
        None,
        R_API,
        Server,
        false,
        "Bootstrap tenant display name"
    ),
    // --- TOTP --------------------------------------------------------------
    define_env!(
        "CLOUDFILE_TOTP_ENABLED",
        Totp,
        Bool,
        Some("true"),
        None,
        None,
        R_API,
        Server,
        false,
        "Enable TOTP two-factor authentication"
    ),
    define_env!(
        "CLOUDFILE_TOTP_ENCRYPTION_KEY",
        Totp,
        TotpKey,
        None,
        None,
        None,
        R_API,
        Server,
        true,
        "32-byte TOTP secret encryption key (base64 or 64-char hex)"
    ),
    define_env!(
        "CLOUDFILE_TOTP_ISSUER",
        Totp,
        String,
        Some("cloudfile"),
        None,
        None,
        R_API,
        Server,
        false,
        "TOTP issuer label shown by authenticator apps"
    ),
    define_env!(
        "CLOUDFILE_TOTP_WINDOW",
        Totp,
        Int,
        Some("1"),
        Some(0),
        Some(2),
        R_API,
        Server,
        false,
        "Allowed TOTP clock skew steps"
    ),
    // --- OIDC --------------------------------------------------------------
    define_env!(
        "CLOUDFILE_OIDC_ISSUER",
        Oidc,
        Url,
        None,
        None,
        None,
        R_API,
        Server,
        false,
        "OIDC provider issuer URL (enables OIDC when set)"
    ),
    define_env!(
        "CLOUDFILE_OIDC_INTERNAL_BASE",
        Oidc,
        Url,
        None,
        None,
        None,
        R_API,
        Server,
        false,
        "Internal OIDC base URL for container-to-container requests"
    ),
    define_env!(
        "CLOUDFILE_OIDC_CLIENT_ID",
        Oidc,
        String,
        None,
        None,
        None,
        R_API,
        Server,
        false,
        "OIDC client id"
    ),
    define_env!(
        "CLOUDFILE_OIDC_CLIENT_SECRET",
        Oidc,
        Secret,
        None,
        None,
        None,
        R_API,
        Server,
        true,
        "Optional OIDC client secret"
    ),
    define_env!(
        "CLOUDFILE_OIDC_REDIRECT_URI",
        Oidc,
        Url,
        None,
        None,
        None,
        R_API,
        Server,
        false,
        "OIDC callback URL"
    ),
    define_env!(
        "CLOUDFILE_OIDC_PROVIDER_SLUG",
        Oidc,
        Slug,
        Some("dex"),
        None,
        None,
        R_API,
        Server,
        false,
        "OIDC provider slug"
    ),
    define_env!(
        "CLOUDFILE_OIDC_SCOPES",
        Oidc,
        String,
        Some("openid profile email"),
        None,
        None,
        R_API,
        Server,
        false,
        "Space-separated OIDC scopes (must include openid)"
    ),
    define_env!(
        "CLOUDFILE_OIDC_AUTO_PROVISION",
        Oidc,
        Bool,
        Some("true"),
        None,
        None,
        R_API,
        Server,
        false,
        "Automatically create local users on first OIDC login"
    ),
    define_env!(
        "CLOUDFILE_OIDC_SESSION_HOURS",
        Oidc,
        Int,
        Some("12"),
        Some(1),
        Some(720),
        R_API,
        Server,
        false,
        "OIDC login session lifetime in hours"
    ),
    define_env!(
        "CLOUDFILE_OIDC_TENANT_SLUG",
        Oidc,
        Slug,
        Some("default"),
        None,
        None,
        R_API,
        Server,
        false,
        "Tenant slug for OIDC-provisioned users"
    ),
    // --- Rate limiting -----------------------------------------------------
    define_env!(
        "CLOUDFILE_RATE_LIMIT_ENABLED",
        RateLimit,
        Bool,
        Some("true"),
        None,
        None,
        R_API,
        Server,
        false,
        "Enable API rate limiting"
    ),
    define_env!(
        "CLOUDFILE_RATE_LIMIT_PER_MINUTE",
        RateLimit,
        Int,
        Some("1200"),
        Some(0),
        Some(1000000),
        R_API,
        Server,
        false,
        "General API requests per minute per client"
    ),
    define_env!(
        "CLOUDFILE_RATE_LIMIT_AUTH_PER_MINUTE",
        RateLimit,
        Int,
        Some("60"),
        Some(0),
        Some(1000000),
        R_API,
        Server,
        false,
        "Auth requests per minute per client"
    ),
    define_env!(
        "CLOUDFILE_RATE_LIMIT_UPLOAD_PER_MINUTE",
        RateLimit,
        Int,
        Some("600"),
        Some(0),
        Some(1000000),
        R_API,
        Server,
        false,
        "Upload requests per minute per client"
    ),
    define_env!(
        "CLOUDFILE_RATE_LIMIT_DOWNLOAD_PER_MINUTE",
        RateLimit,
        Int,
        Some("600"),
        Some(0),
        Some(1000000),
        R_API,
        Server,
        false,
        "Download/share requests per minute per client"
    ),
    define_env!(
        "CLOUDFILE_RATE_LIMIT_PREVIEW_PER_MINUTE",
        RateLimit,
        Int,
        Some("1200"),
        Some(0),
        Some(1000000),
        R_API,
        Server,
        false,
        "Preview requests per minute per client"
    ),
    define_env!(
        "CLOUDFILE_MAX_CONCURRENT_REQUESTS",
        RateLimit,
        Int,
        Some("256"),
        Some(0),
        Some(1000000),
        R_API,
        Server,
        false,
        "Maximum concurrent API requests per process"
    ),
    // --- Redis / multi-instance -------------------------------------------
    define_env!(
        "CLOUDFILE_REDIS_URL",
        Redis,
        RedisUrl,
        None,
        None,
        None,
        R_API,
        Server,
        true,
        "Redis URL for shared rate limiting"
    ),
    define_env!(
        "CLOUDFILE_REDIS_PREFIX",
        Redis,
        String,
        Some("cloudfile"),
        None,
        None,
        R_API,
        Server,
        false,
        "Redis key prefix for shared rate limiting"
    ),
    define_env!(
        "CLOUDFILE_REDIS_OPERATION_TIMEOUT_MS",
        Redis,
        Int,
        Some("1000"),
        Some(100),
        Some(30000),
        R_API,
        Server,
        false,
        "Redis operation timeout in milliseconds"
    ),
    define_env!(
        "CLOUDFILE_MULTI_INSTANCE",
        Redis,
        Bool,
        Some("false"),
        None,
        None,
        R_API,
        Server,
        false,
        "Enable multi-instance startup guards requiring shared Redis"
    ),
    // --- Upload / download -------------------------------------------------
    define_env!(
        "CLOUDFILE_UPLOAD_SINGLE_THRESHOLD_BYTES",
        Upload,
        Int,
        Some("104857600"),
        Some(5242880),
        Some(5368709120),
        R_API_WORKER,
        Server,
        false,
        "File size threshold between single and multipart upload"
    ),
    define_env!(
        "CLOUDFILE_DEFAULT_SPACE_QUOTA_BYTES",
        Upload,
        Int,
        Some("107374182400"),
        Some(1),
        Some(i64::MAX),
        R_API_WORKER,
        Server,
        false,
        "Default space quota in bytes"
    ),
    define_env!(
        "CLOUDFILE_UPLOAD_PRESIGN_TTL_MINUTES",
        Upload,
        Int,
        Some("15"),
        Some(1),
        Some(10080),
        R_API_WORKER,
        Server,
        false,
        "Upload presigned URL lifetime in minutes"
    ),
    define_env!(
        "CLOUDFILE_UPLOAD_DIRECT_ENABLED",
        Upload,
        Bool,
        Some("true"),
        None,
        None,
        R_API_WORKER,
        Server,
        false,
        "Allow direct-to-storage uploads when requested"
    ),
    define_env!(
        "CLOUDFILE_UPLOAD_CONTROL_LEASE_SECONDS",
        Upload,
        Int,
        Some("60"),
        Some(5),
        Some(600),
        R_STORAGE,
        Server,
        false,
        "Upload control-plane lease lifetime in seconds"
    ),
    define_env!(
        "CLOUDFILE_UPLOAD_STREAM_IDLE_TIMEOUT_SECONDS",
        Upload,
        Int,
        Some("30"),
        Some(1),
        Some(3600),
        R_STORAGE,
        Server,
        false,
        "Idle timeout while waiting for the next upload request body frame"
    ),
    define_env!(
        "CLOUDFILE_UPLOAD_STREAM_TIMEOUT_SECONDS",
        Upload,
        Int,
        Some("3600"),
        Some(1),
        Some(86400),
        R_STORAGE,
        Server,
        false,
        "Maximum total duration of a streamed proxy upload request"
    ),
    define_env!(
        "CLOUDFILE_UPLOAD_MAX_CONCURRENT_STREAMS",
        Upload,
        Int,
        Some("32"),
        Some(1),
        Some(1024),
        R_STORAGE,
        Server,
        false,
        "Maximum concurrent streamed proxy upload requests per process"
    ),
    define_env!(
        "CLOUDFILE_DOWNLOAD_PRESIGN_TTL_MINUTES",
        Download,
        Int,
        Some("15"),
        Some(1),
        Some(10080),
        R_API_WORKER,
        Server,
        false,
        "Download presigned URL lifetime in minutes"
    ),
    define_env!(
        "CLOUDFILE_DOWNLOAD_DIRECT_ENABLED",
        Download,
        Bool,
        Some("true"),
        None,
        None,
        R_API_WORKER,
        Server,
        false,
        "Allow direct-from-storage downloads when requested"
    ),
    // --- Versions / trash / sync / copy / tasks ---------------------------
    define_env!(
        "CLOUDFILE_VERSIONING_ENABLED",
        Version,
        Bool,
        Some("true"),
        None,
        None,
        R_API_WORKER,
        Server,
        false,
        "Enable file version history"
    ),
    define_env!(
        "CLOUDFILE_VERSION_MAX_PER_FILE",
        Version,
        Int,
        Some("10"),
        Some(1),
        Some(10000),
        R_API_WORKER,
        Server,
        false,
        "Maximum retained historical versions per file"
    ),
    define_env!(
        "CLOUDFILE_VERSION_RETENTION_DAYS",
        Version,
        Int,
        Some("90"),
        Some(1),
        Some(3650),
        R_API_WORKER,
        Server,
        false,
        "Historical file version retention in days"
    ),
    define_env!(
        "CLOUDFILE_TRASH_RETENTION_DAYS",
        Trash,
        Int,
        Some("30"),
        Some(1),
        Some(3650),
        R_API_WORKER,
        Server,
        false,
        "Recycle bin retention in days"
    ),
    define_env!(
        "CLOUDFILE_SYNC_RETENTION_DAYS",
        Sync,
        Int,
        Some("30"),
        Some(1),
        Some(3650),
        R_API_WORKER,
        Server,
        false,
        "Sync change log retention in days"
    ),
    define_env!(
        "CLOUDFILE_SYNC_COMPACT_ROWS",
        Sync,
        Int,
        Some("100000"),
        Some(1),
        Some(i64::MAX),
        R_API_WORKER,
        Server,
        false,
        "Sync change log compaction row threshold"
    ),
    define_env!(
        "CLOUDFILE_SYNC_COMPACT_AFTER_HOURS",
        Sync,
        Int,
        Some("24"),
        Some(1),
        Some(i64::MAX),
        R_API_WORKER,
        Server,
        false,
        "Sync change log compaction age threshold in hours"
    ),
    define_env!(
        "CLOUDFILE_SYNC_SSE_HEARTBEAT_SECONDS",
        Sync,
        Int,
        Some("25"),
        Some(5),
        Some(300),
        R_API,
        Server,
        false,
        "SSE heartbeat interval in seconds"
    ),
    define_env!(
        "CLOUDFILE_COPY_MAX_FILES",
        Worker,
        Int,
        Some("100000"),
        Some(1),
        Some(1000000),
        R_API_WORKER,
        Server,
        false,
        "Maximum files in an asynchronous folder copy"
    ),
    define_env!(
        "CLOUDFILE_TASK_RETENTION_DAYS",
        Worker,
        Int,
        Some("7"),
        Some(1),
        Some(3650),
        R_WORKER,
        Server,
        false,
        "Retention for completed and cancelled tasks in days"
    ),
    // --- Preview -----------------------------------------------------------
    define_env!(
        "CLOUDFILE_PREVIEW_PACK_MIN_ASSETS",
        Preview,
        Int,
        Some("32"),
        Some(0),
        Some(100000),
        R_API_WORKER,
        Server,
        false,
        "Ready preview asset threshold for pack sealing (0 disables)"
    ),
    define_env!(
        "CLOUDFILE_PREVIEW_PACK_MAX_ASSETS",
        Preview,
        Int,
        Some("256"),
        Some(1),
        Some(100000),
        R_API_WORKER,
        Server,
        false,
        "Maximum preview assets per pack"
    ),
    define_env!(
        "CLOUDFILE_PREVIEW_PACK_MAX_BYTES",
        Preview,
        Int,
        Some("67108864"),
        Some(1),
        Some(i64::MAX),
        R_API_WORKER,
        Server,
        false,
        "Target preview pack size in bytes"
    ),
    define_env!(
        "CLOUDFILE_PREVIEW_CACHE_MAX_BYTES",
        Preview,
        Int,
        Some("16777216"),
        Some(0),
        Some(i64::MAX),
        R_API,
        Server,
        false,
        "In-process preview cache size in bytes (0 disables)"
    ),
    // --- WebDAV ------------------------------------------------------------
    define_env!(
        "CLOUDFILE_DAV_ENABLED",
        Dav,
        Bool,
        Some("false"),
        None,
        None,
        R_API_DAV,
        Server,
        false,
        "Advertise WebDAV gateway in capabilities"
    ),
    define_env!(
        "CLOUDFILE_DAV_INTERNAL_URL",
        Dav,
        Url,
        None,
        None,
        None,
        R_API,
        Server,
        false,
        "Internal WebDAV readiness probe URL"
    ),
    define_env!(
        "CLOUDFILE_DAV_BIND",
        Dav,
        SocketAddr,
        Some("0.0.0.0:8081"),
        None,
        None,
        R_DAV,
        Server,
        false,
        "WebDAV gateway listen address"
    ),
    define_env!(
        "CLOUDFILE_DAV_MAX_UPLOAD_BYTES",
        Dav,
        Int,
        Some("5368709120"),
        Some(1),
        Some(5368709120),
        R_API_DAV,
        Server,
        false,
        "Maximum single WebDAV request body bytes"
    ),
    define_env!(
        "CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS",
        Dav,
        Int,
        Some("3600"),
        Some(1),
        Some(604800),
        R_DAV,
        Server,
        false,
        "Default WebDAV lock duration in seconds"
    ),
    define_env!(
        "CLOUDFILE_DAV_LOCK_MAX_SECONDS",
        Dav,
        Int,
        Some("86400"),
        Some(1),
        Some(604800),
        R_DAV,
        Server,
        false,
        "Maximum WebDAV lock duration in seconds"
    ),
    define_env!(
        "CLOUDFILE_DAV_PROPFIND_MAX_RESOURCES",
        Dav,
        Int,
        Some("5000"),
        Some(1),
        Some(100000),
        R_DAV,
        Server,
        false,
        "Maximum resources returned by WebDAV PROPFIND"
    ),
    define_env!(
        "CLOUDFILE_DAV_COPY_MAX_RESOURCES",
        Dav,
        Int,
        Some("500"),
        Some(1),
        Some(10000),
        R_DAV,
        Server,
        false,
        "Maximum resources copied by WebDAV COPY"
    ),
    define_env!(
        "CLOUDFILE_DAV_RATE_LIMIT_PER_MINUTE",
        Dav,
        Int,
        Some("1200"),
        Some(0),
        Some(1000000),
        R_DAV,
        Server,
        false,
        "WebDAV gateway requests per minute per client"
    ),
    // --- Webhook -----------------------------------------------------------
    define_env!(
        "CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS",
        Webhook,
        Bool,
        Some("false"),
        None,
        None,
        R_API_WORKER,
        Server,
        false,
        "Allow webhook delivery to loopback/private networks (development only)"
    ),
    // --- Worker process ----------------------------------------------------
    define_env!(
        "CLOUDFILE_WORKER_ID",
        Worker,
        String,
        None,
        None,
        None,
        R_WORKER,
        Server,
        false,
        "Stable lifecycle worker identifier"
    ),
    define_env!(
        "CLOUDFILE_WORKER_QUEUES",
        Worker,
        String,
        Some("cleanup"),
        None,
        None,
        R_WORKER,
        Server,
        false,
        "Comma-separated task queues consumed by the worker"
    ),
    define_env!(
        "CLOUDFILE_WORKER_POLL_MS",
        Worker,
        Int,
        Some("1000"),
        Some(10),
        Some(i64::MAX),
        R_WORKER,
        Server,
        false,
        "Worker idle poll interval in milliseconds"
    ),
    define_env!(
        "CLOUDFILE_WORKER_SWEEP_MS",
        Worker,
        Int,
        Some("60000"),
        Some(10),
        Some(i64::MAX),
        R_WORKER,
        Server,
        false,
        "Worker maintenance sweep interval in milliseconds"
    ),
    define_env!(
        "CLOUDFILE_WORKER_LEASE_SECONDS",
        Worker,
        Int,
        Some("60"),
        Some(1),
        Some(i64::MAX),
        R_WORKER,
        Server,
        false,
        "Task lease duration in seconds"
    ),
    define_env!(
        "CLOUDFILE_WORKER_RETRY_BASE_MS",
        Worker,
        Int,
        Some("5000"),
        Some(0),
        Some(i64::MAX),
        R_WORKER,
        Server,
        false,
        "Base retry backoff in milliseconds"
    ),
    define_env!(
        "CLOUDFILE_WORKER_RETRY_MAX_MS",
        Worker,
        Int,
        Some("300000"),
        Some(0),
        Some(i64::MAX),
        R_WORKER,
        Server,
        false,
        "Maximum retry backoff in milliseconds"
    ),
    // --- Preview worker process -------------------------------------------
    define_env!(
        "CLOUDFILE_PREVIEW_WORKER_ID",
        PreviewWorker,
        String,
        None,
        None,
        None,
        R_PREVIEW,
        Server,
        false,
        "Stable preview worker identifier"
    ),
    define_env!(
        "CLOUDFILE_PREVIEW_POLL_MS",
        PreviewWorker,
        Int,
        Some("1000"),
        Some(10),
        Some(i64::MAX),
        R_PREVIEW,
        Server,
        false,
        "Preview worker idle poll interval in milliseconds"
    ),
    define_env!(
        "CLOUDFILE_PREVIEW_LEASE_SECONDS",
        PreviewWorker,
        Int,
        Some("120"),
        Some(1),
        Some(i64::MAX),
        R_PREVIEW,
        Server,
        false,
        "Preview task lease duration in seconds"
    ),
    define_env!(
        "CLOUDFILE_PREVIEW_RETRY_BASE_MS",
        PreviewWorker,
        Int,
        Some("5000"),
        Some(0),
        Some(i64::MAX),
        R_PREVIEW,
        Server,
        false,
        "Base preview retry backoff in milliseconds"
    ),
    define_env!(
        "CLOUDFILE_PREVIEW_RETRY_MAX_MS",
        PreviewWorker,
        Int,
        Some("300000"),
        Some(0),
        Some(i64::MAX),
        R_PREVIEW,
        Server,
        false,
        "Maximum preview retry backoff in milliseconds"
    ),
    // --- Compose / scripts / tests ----------------------------------------
    define_env!(
        "POSTGRES_USER",
        Compose,
        String,
        Some("cloudfile"),
        None,
        None,
        R_NONE,
        Compose,
        false,
        "PostgreSQL user for the production Compose stack"
    ),
    define_env!(
        "POSTGRES_PASSWORD",
        Compose,
        Secret,
        None,
        None,
        None,
        R_NONE,
        Compose,
        true,
        "PostgreSQL password for the production Compose stack"
    ),
    define_env!(
        "POSTGRES_DB",
        Compose,
        String,
        Some("cloudfile"),
        None,
        None,
        R_NONE,
        Compose,
        false,
        "PostgreSQL database for the production Compose stack"
    ),
    define_env!(
        "RUSTFS_ACCESS_KEY",
        Compose,
        String,
        None,
        None,
        None,
        R_NONE,
        Compose,
        false,
        "RustFS access key for the production Compose stack"
    ),
    define_env!(
        "RUSTFS_SECRET_KEY",
        Compose,
        Secret,
        None,
        None,
        None,
        R_NONE,
        Compose,
        true,
        "RustFS secret key for the production Compose stack"
    ),
    define_env!(
        "REDIS_PASSWORD",
        Compose,
        Secret,
        None,
        None,
        None,
        R_NONE,
        Compose,
        true,
        "Redis password for the optional production Redis overlay"
    ),
    define_env!(
        "CLOUDFILE_VERSION",
        Compose,
        String,
        Some("v0.12.1"),
        None,
        None,
        R_NONE,
        Compose,
        false,
        "Released image tag"
    ),
    define_env!(
        "CLOUDFILE_IMAGE_REPO",
        Compose,
        String,
        Some("ghcr.io/1910965005"),
        None,
        None,
        R_NONE,
        Compose,
        false,
        "Container image repository prefix"
    ),
    define_env!(
        "CLOUDFILE_HTTP_BIND",
        Compose,
        String,
        Some("0.0.0.0"),
        None,
        None,
        R_NONE,
        Compose,
        false,
        "HTTP edge host bind address"
    ),
    define_env!(
        "CLOUDFILE_HTTP_PORT",
        Compose,
        Int,
        Some("80"),
        Some(1),
        Some(65535),
        R_NONE,
        Compose,
        false,
        "HTTP edge published port"
    ),
    define_env!(
        "CLOUDFILE_DOMAIN",
        Compose,
        String,
        None,
        None,
        None,
        R_NONE,
        Compose,
        false,
        "HTTPS Caddy site hostname"
    ),
    define_env!(
        "CLOUDFILE_NETWORK_SUBNET",
        Compose,
        String,
        Some("172.30.0.0/24"),
        None,
        None,
        R_NONE,
        Compose,
        false,
        "Caddy Compose network subnet"
    ),
    define_env!(
        "CLOUDFILE_BACKUP_DIR",
        Script,
        String,
        Some("./backups"),
        None,
        None,
        R_NONE,
        Script,
        false,
        "PostgreSQL backup directory"
    ),
    define_env!(
        "CLOUDFILE_COMPOSE_PROJECT",
        Script,
        String,
        Some("cloudfile-prod"),
        None,
        None,
        R_NONE,
        Script,
        false,
        "Compose project name for scripts"
    ),
    define_env!(
        "CLOUDFILE_COMPOSE_DIR",
        Script,
        String,
        None,
        None,
        None,
        R_NONE,
        Script,
        false,
        "Compose directory for backup/restore scripts"
    ),
    define_env!(
        "CLOUDFILE_ENV_FILE",
        Script,
        String,
        None,
        None,
        None,
        R_NONE,
        Script,
        false,
        "Env file for backup/restore scripts"
    ),
    define_env!(
        "CLOUDFILE_TEST_REDIS_URL",
        Test,
        RedisUrl,
        None,
        None,
        None,
        R_NONE,
        Test,
        false,
        "Redis URL used by integration tests"
    ),
    define_env!(
        "CLOUDFILE_BACKUP_DRILL_PORT",
        Test,
        Int,
        Some("18086"),
        Some(1),
        Some(65535),
        R_NONE,
        Test,
        false,
        "HTTP port used by the backup restore drill"
    ),
    define_env!(
        "CLOUDFILE_CLI_BIN",
        Client,
        String,
        None,
        None,
        None,
        R_NONE,
        Client,
        false,
        "Explicit path to cloudfile-cli for passthrough"
    ),
    define_env!(
        "CLOUDFILE_API_URL",
        Client,
        Url,
        None,
        None,
        None,
        R_NONE,
        Client,
        false,
        "cloudfile-cli API URL"
    ),
    define_env!(
        "CLOUDFILE_API_TOKEN",
        Client,
        Secret,
        None,
        None,
        None,
        R_NONE,
        Client,
        true,
        "cloudfile-cli API token"
    ),
    define_env!(
        "CLOUDFILE_CONFIG",
        Client,
        String,
        None,
        None,
        None,
        R_NONE,
        Client,
        false,
        "cloudfile-cli config file path"
    ),
    define_env!(
        "CLOUDFILE_PROFILE",
        Client,
        String,
        Some("default"),
        None,
        None,
        R_NONE,
        Client,
        false,
        "cloudfile-cli profile name"
    ),
    define_env!(
        "CLOUDFILE_COLOR",
        Client,
        String,
        Some("auto"),
        None,
        None,
        R_NONE,
        Client,
        false,
        "cloudfile-cli color mode"
    ),
    // --- Nginx edge limits -------------------------------------------------
    define_env!(
        "CLOUDFILE_EDGE_TRUSTED_PROXIES",
        Edge,
        String,
        Some(""),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Comma-separated trusted proxy IPv4 addresses/CIDRs"
    ),
    define_env!(
        "CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable API category edge rate limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND",
        Edge,
        Int,
        Some("20"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "API category edge requests per second"
    ),
    define_env!(
        "CLOUDFILE_EDGE_API_RATE_LIMIT_BURST",
        Edge,
        Int,
        Some("40"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "API category edge burst"
    ),
    define_env!(
        "CLOUDFILE_EDGE_AUTH_RATE_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable auth category edge rate limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_AUTH_RATE_LIMIT_PER_SECOND",
        Edge,
        Int,
        Some("5"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "Auth category edge requests per second"
    ),
    define_env!(
        "CLOUDFILE_EDGE_AUTH_RATE_LIMIT_BURST",
        Edge,
        Int,
        Some("10"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "Auth category edge burst"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable download/share category edge rate limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_PER_SECOND",
        Edge,
        Int,
        Some("20"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "Download/share category edge requests per second"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_BURST",
        Edge,
        Int,
        Some("40"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "Download/share category edge burst"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_RATE_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable WebDAV category edge rate limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_RATE_LIMIT_PER_SECOND",
        Edge,
        Int,
        Some("20"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "WebDAV category edge requests per second"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_RATE_LIMIT_BURST",
        Edge,
        Int,
        Some("40"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "WebDAV category edge burst"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable download/share per-IP connection limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_PER_IP",
        Edge,
        Int,
        Some("8"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "Download/share connections per IP"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_CONN_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable WebDAV per-IP connection limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_CONN_LIMIT_PER_IP",
        Edge,
        Int,
        Some("16"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "WebDAV connections per IP"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable download/share response bandwidth limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_KBPS",
        Edge,
        Int,
        Some("4096"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "Download/share response bandwidth in KB/s"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_AFTER_KB",
        Edge,
        Int,
        Some("1024"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "Download/share bytes before bandwidth limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED",
        Edge,
        Bool,
        Some("false"),
        None,
        None,
        R_NONE,
        Edge,
        false,
        "Enable WebDAV response bandwidth limit"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_BANDWIDTH_KBPS",
        Edge,
        Int,
        Some("4096"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "WebDAV response bandwidth in KB/s"
    ),
    define_env!(
        "CLOUDFILE_EDGE_DAV_BANDWIDTH_AFTER_KB",
        Edge,
        Int,
        Some("1024"),
        Some(1),
        Some(1000000),
        R_NONE,
        Edge,
        false,
        "WebDAV bytes before bandwidth limit"
    ),
];

pub fn find_spec(name: &str) -> Option<&'static EnvSpec> {
    ENV_SPECS.iter().find(|spec| spec.name == name)
}
