#[derive(Debug, Clone)]
pub struct DavSettings {
    pub bind: String,
    pub max_upload_bytes: i64,
    pub default_lock_seconds: i64,
    pub max_lock_seconds: i64,
    pub propfind_max_resources: usize,
    pub copy_max_resources: usize,
    pub rate_limit_per_minute: u32,
}

impl Default for DavSettings {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:8081".to_owned(),
            max_upload_bytes: 5 * 1024 * 1024 * 1024,
            default_lock_seconds: 3600,
            max_lock_seconds: 86_400,
            propfind_max_resources: 5_000,
            copy_max_resources: 500,
            rate_limit_per_minute: 1200,
        }
    }
}

impl DavSettings {
    pub fn from_env() -> Self {
        let defaults = Self::default();
        let max_upload_bytes = env_i64("CLOUDFILE_DAV_MAX_UPLOAD_BYTES", defaults.max_upload_bytes)
            .clamp(1, 5 * 1024 * 1024 * 1024);
        let max_lock_seconds = env_i64("CLOUDFILE_DAV_LOCK_MAX_SECONDS", defaults.max_lock_seconds)
            .clamp(1, 7 * 86_400);
        let default_lock_seconds = env_i64(
            "CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS",
            defaults.default_lock_seconds,
        )
        .clamp(1, max_lock_seconds);
        let propfind_max_resources = env_i64(
            "CLOUDFILE_DAV_PROPFIND_MAX_RESOURCES",
            defaults.propfind_max_resources as i64,
        )
        .clamp(1, 100_000) as usize;
        let copy_max_resources = env_i64(
            "CLOUDFILE_DAV_COPY_MAX_RESOURCES",
            defaults.copy_max_resources as i64,
        )
        .clamp(1, 10_000) as usize;
        let rate_limit_per_minute = env_i64(
            "CLOUDFILE_DAV_RATE_LIMIT_PER_MINUTE",
            i64::from(defaults.rate_limit_per_minute),
        )
        .clamp(0, 1_000_000) as u32;
        Self {
            bind: std::env::var("CLOUDFILE_DAV_BIND")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(defaults.bind),
            max_upload_bytes,
            default_lock_seconds,
            max_lock_seconds,
            propfind_max_resources,
            copy_max_resources,
            rate_limit_per_minute,
        }
    }
}

fn env_i64(name: &str, default: i64) -> i64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(default)
}
