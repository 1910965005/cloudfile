//! Profile-based configuration file and credential resolution.
//!
//! Precedence for credentials/URL: explicit CLI flags / `--token-stdin` >
//! environment variables (`CLOUDFILE_API_TOKEN`, `CLOUDFILE_API_URL`) >
//! selected profile > built-in defaults.

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{CliError, CliResult};

pub const DEFAULT_API_URL: &str = "http://127.0.0.1:8080";
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 300;
pub const DEFAULT_RETRIES: u32 = 3;

fn default_version() -> u32 {
    1
}

fn default_profile_name() -> String {
    "default".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Profile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_space: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_profile_name")]
    pub default_profile: String,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
}

impl Default for ConfigFile {
    fn default() -> Self {
        Self {
            version: 1,
            default_profile: default_profile_name(),
            profiles: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedConfig {
    pub api_url: String,
    pub token: String,
    pub profile: String,
    pub default_space: Option<String>,
    pub timeout_seconds: u64,
    pub retries: u32,
    pub config_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct ConfigOverrides {
    pub config: Option<PathBuf>,
    pub profile: Option<String>,
    pub api_url: Option<String>,
    pub token: Option<String>,
    pub token_stdin: bool,
    pub timeout_seconds: Option<u64>,
    pub retries: Option<u32>,
}

impl ConfigFile {
    pub fn load(explicit: Option<&Path>) -> CliResult<(Self, PathBuf)> {
        let path = config_path(explicit);
        if !path.exists() {
            return Ok((Self::default(), path));
        }
        let text = fs::read_to_string(&path).map_err(|error| {
            CliError::local_io(format!(
                "failed to read config file {}: {error}",
                path.display()
            ))
        })?;
        let config: Self = serde_json::from_str(&text).map_err(|error| {
            CliError::usage(format!("invalid config file {}: {error}", path.display()))
        })?;
        Ok((config, path))
    }

    pub fn save(&self, explicit: Option<&Path>) -> CliResult<PathBuf> {
        let path = config_path(explicit);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|error| {
                CliError::local_io(format!(
                    "failed to create config directory {}: {error}",
                    parent.display()
                ))
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }
        let text = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        fs::write(&tmp, text.as_bytes()).map_err(|error| {
            CliError::local_io(format!(
                "failed to write config file {}: {error}",
                tmp.display()
            ))
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|error| {
                CliError::local_io(format!("failed to protect config file: {error}"))
            })?;
        }
        fs::rename(&tmp, &path).map_err(|error| {
            let _ = fs::remove_file(&tmp);
            CliError::local_io(format!(
                "failed to replace config file {}: {error}",
                path.display()
            ))
        })?;
        Ok(path)
    }

    pub fn active_profile_name(&self, override_profile: Option<&str>) -> String {
        override_profile
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if self.default_profile.trim().is_empty() {
                    "default".to_owned()
                } else {
                    self.default_profile.clone()
                }
            })
    }

    pub fn masked_profile_value(&self, profile_name: &str) -> Value {
        let profile = self.profiles.get(profile_name);
        json!({
            "profile": profile_name,
            "isDefault": self.default_profile == profile_name,
            "apiUrl": profile.and_then(|p| p.api_url.clone()).unwrap_or_else(|| DEFAULT_API_URL.to_owned()),
            "token": profile.and_then(|p| p.token.as_deref()).map(mask_token),
            "tokenSet": profile.and_then(|p| p.token.as_deref()).is_some_and(|t| !t.is_empty()),
            "defaultSpace": profile.and_then(|p| p.default_space.clone()),
            "timeoutSeconds": profile.and_then(|p| p.timeout_seconds).unwrap_or(DEFAULT_TIMEOUT_SECONDS),
            "retries": profile.and_then(|p| p.retries).unwrap_or(DEFAULT_RETRIES),
        })
    }

    pub fn masked_list_value(&self) -> Value {
        let profiles: Vec<Value> = self
            .profiles
            .keys()
            .map(|name| {
                json!({
                    "name": name,
                    "isDefault": self.default_profile == *name,
                    "apiUrl": self.profiles[name].api_url.clone().unwrap_or_else(|| DEFAULT_API_URL.to_owned()),
                    "tokenSet": self.profiles[name].token.as_deref().is_some_and(|t| !t.is_empty()),
                })
            })
            .collect();
        json!({
            "configPath": Value::Null,
            "defaultProfile": self.default_profile,
            "profiles": profiles,
        })
    }
}

/// Return a warning when `/api/v1/auth/me` reports an API token that expires
/// within seven days (or already expired). Browser sessions have no expiry.
pub fn token_expiry_warning(auth_me: &Value) -> Option<String> {
    let raw = auth_me.get("apiTokenExpiresAt").and_then(Value::as_str)?;
    let expires_at = chrono::DateTime::parse_from_rfc3339(raw)
        .ok()?
        .with_timezone(&chrono::Utc);
    let remaining = expires_at - chrono::Utc::now();
    if remaining.num_seconds() <= 0 {
        return Some("API token has expired; run `cloudfile-cli login` again".to_owned());
    }
    if remaining <= chrono::Duration::days(7) {
        let days = remaining.num_days();
        let hours = remaining.num_hours().max(0);
        let when = if days > 0 {
            format!("{days} day(s)")
        } else {
            format!("{hours} hour(s)")
        };
        return Some(format!(
            "API token expires in {when} (at {raw}); run `cloudfile-cli login` to renew"
        ));
    }
    None
}

pub fn mask_token(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() <= 8 {
        return "***".to_owned();
    }
    let prefix: String = chars.iter().take(4).collect();
    let suffix: String = chars
        .iter()
        .rev()
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{prefix}…{suffix} (len {})", chars.len())
}

pub fn config_path(explicit: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    if let Ok(path) = env::var("CLOUDFILE_CONFIG")
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }
    default_config_path()
}

fn default_config_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = env::var("APPDATA")
            && !appdata.trim().is_empty()
        {
            return PathBuf::from(appdata).join("cloudfile").join("config.json");
        }
    }
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("cloudfile").join("config.json");
    }
    if let Ok(home) = env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("cloudfile")
            .join("config.json");
    }
    if let Ok(profile) = env::var("USERPROFILE")
        && !profile.trim().is_empty()
    {
        return PathBuf::from(profile)
            .join(".config")
            .join("cloudfile")
            .join("config.json");
    }
    PathBuf::from(".cloudfile").join("config.json")
}

/// Resolve effective API settings for a command.
pub fn resolve_config(
    overrides: &ConfigOverrides,
    stdin_token: Option<String>,
) -> CliResult<ResolvedConfig> {
    let (file, path) = ConfigFile::load(overrides.config.as_deref())?;
    let profile_name = file.active_profile_name(overrides.profile.as_deref());
    let profile = file.profiles.get(&profile_name);

    let token = if overrides.token_stdin {
        let value = stdin_token.unwrap_or_default();
        if value.trim().is_empty() {
            return Err(CliError::usage(
                "--token-stdin was set but no token was provided on stdin",
            ));
        }
        value.trim().to_owned()
    } else if let Some(token) = overrides
        .token
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        token.to_owned()
    } else if let Some(token) = profile
        .and_then(|profile| profile.token.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        token.to_owned()
    } else {
        return Err(CliError::usage(
            "API token is required: pass --token, set CLOUDFILE_API_TOKEN, use --token-stdin, or configure a profile with `cloudfile-cli config set`",
        ));
    };

    let api_url = overrides
        .api_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| profile.and_then(|p| p.api_url.clone()))
        .unwrap_or_else(|| DEFAULT_API_URL.to_owned())
        .trim_end_matches('/')
        .to_owned();

    let timeout_seconds = overrides
        .timeout_seconds
        .or_else(|| profile.and_then(|p| p.timeout_seconds))
        .unwrap_or(DEFAULT_TIMEOUT_SECONDS)
        .clamp(1, 86_400);
    let retries = overrides
        .retries
        .or_else(|| profile.and_then(|p| p.retries))
        .unwrap_or(DEFAULT_RETRIES)
        .min(20);

    Ok(ResolvedConfig {
        api_url,
        token,
        profile: profile_name,
        default_space: profile.and_then(|p| p.default_space.clone()),
        timeout_seconds,
        retries,
        config_path: path,
    })
}

/// Resolve API URL/profile without requiring a token (used by `doctor`/config helpers).
pub fn load_profile_settings(
    overrides: &ConfigOverrides,
) -> CliResult<(ConfigFile, String, Profile, PathBuf)> {
    let (file, path) = ConfigFile::load(overrides.config.as_deref())?;
    let profile_name = file.active_profile_name(overrides.profile.as_deref());
    let profile = file
        .profiles
        .get(&profile_name)
        .cloned()
        .unwrap_or_default();
    Ok((file, profile_name, profile, path))
}

/// Read a token from stdin (single line, trailing newline/CR trimmed).
pub fn read_token_from_stdin() -> CliResult<String> {
    use std::io::{BufRead, Write};
    let _ = Write::flush(&mut std::io::stderr());
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|error| CliError::local_io(format!("failed to read token from stdin: {error}")))?;
    Ok(line.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_expiry_warning_distinguishes_soon_and_far_future() {
        let soon = chrono::Utc::now() + chrono::Duration::days(3);
        let far = chrono::Utc::now() + chrono::Duration::days(30);
        let warning = token_expiry_warning(&json!({
            "apiTokenExpiresAt": soon.to_rfc3339()
        }))
        .expect("near expiry warns");
        assert!(warning.contains("expires in"));
        assert!(
            token_expiry_warning(&json!({
                "apiTokenExpiresAt": far.to_rfc3339()
            }))
            .is_none()
        );
        assert!(
            token_expiry_warning(&json!({
                "apiTokenExpiresAt": "2020-01-01T00:00:00Z"
            }))
            .expect("expired warns")
            .contains("expired")
        );
        assert!(token_expiry_warning(&json!({"method": "local_admin"})).is_none());
    }

    #[test]
    fn masks_tokens_without_exposing_plaintext() {
        assert_eq!(mask_token("short"), "***");
        let masked = mask_token("cfat_1234567890abcdef");
        assert!(masked.starts_with("cfat"));
        assert!(masked.ends_with("(len 21)"));
        assert!(!masked.contains("1234567890"));
    }

    #[test]
    fn default_profile_resolution_and_path_override() {
        let file = ConfigFile {
            version: 1,
            default_profile: "work".to_owned(),
            profiles: BTreeMap::from([(
                "work".to_owned(),
                Profile {
                    api_url: Some("https://work.example.test/".to_owned()),
                    token: Some("cfat_secret_token_value".to_owned()),
                    default_space: Some("space-1".to_owned()),
                    ..Profile::default()
                },
            )]),
        };
        assert_eq!(file.active_profile_name(None), "work");
        assert_eq!(file.active_profile_name(Some("other")), "other");
        let masked = file.masked_profile_value("work");
        assert_eq!(masked["tokenSet"], true);
        assert!(!masked.to_string().contains("cfat_secret_token_value"));
        assert_eq!(
            config_path(Some(Path::new("/tmp/custom.json"))),
            PathBuf::from("/tmp/custom.json")
        );
    }
}
