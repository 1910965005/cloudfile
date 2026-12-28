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
    pub fn from_config(config: &cloudfile::config::DavConfig) -> Self {
        Self {
            bind: config.bind.clone(),
            max_upload_bytes: config.max_upload_bytes,
            default_lock_seconds: config.default_lock_seconds,
            max_lock_seconds: config.max_lock_seconds,
            propfind_max_resources: config.propfind_max_resources,
            copy_max_resources: config.copy_max_resources,
            rate_limit_per_minute: config.rate_limit_per_minute,
        }
    }
}
