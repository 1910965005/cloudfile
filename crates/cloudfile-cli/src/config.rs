//! Profile-based configuration file and credential resolution.
//!
//! Reusable profile models live in `cloudfile-sdk`; this module owns the CLI's
//! file path resolution, 0600 permissions, atomic writes and command output.
//! Precedence for credentials/URL: explicit CLI flags / `--token-stdin` >
//! environment variables (`CLOUDFILE_API_TOKEN`, `CLOUDFILE_API_URL`) >
//! selected profile > built-in defaults.

use std::{
    env, fs,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use cloudfile_client::sdk::{
    auth::{AuthResolver, CredentialStore, DefaultAuthResolver, TokenCandidates},
    error::{ErrorKind, KernelError},
};

use crate::error::{
    CliError, CliResult, EXIT_AUTH, EXIT_CONFLICT, EXIT_GENERAL, EXIT_LOCAL_IO, EXIT_NETWORK,
    EXIT_NOT_FOUND, EXIT_SERVER, EXIT_USAGE, EXIT_VERIFY,
};

pub use cloudfile_client::sdk::config::{
    DEFAULT_API_URL, DEFAULT_RETRIES, DEFAULT_TIMEOUT_SECONDS, ProfileSet, ServerProfile,
    mask_token, token_expiry_warning,
};
pub type Profile = ServerProfile;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConfigFile(pub ProfileSet);

impl Deref for ConfigFile {
    type Target = ProfileSet;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for ConfigFile {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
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

#[derive(Debug, Clone, Default)]
pub struct FileCredentialStore {
    explicit_config: Option<PathBuf>,
}

fn kernel_error(error: CliError) -> KernelError {
    let kind = match error.exit_code {
        EXIT_USAGE => ErrorKind::Usage,
        EXIT_AUTH => ErrorKind::Authentication,
        EXIT_NOT_FOUND => ErrorKind::NotFound,
        EXIT_CONFLICT => ErrorKind::Conflict,
        EXIT_NETWORK => ErrorKind::Network,
        EXIT_LOCAL_IO => ErrorKind::LocalIo,
        EXIT_SERVER => ErrorKind::Server,
        EXIT_VERIFY => ErrorKind::Validation,
        EXIT_GENERAL => ErrorKind::General,
        _ => ErrorKind::General,
    };
    let mut converted = KernelError::new(kind, error.message);
    converted.code = error.code;
    converted.hint = error.hint;
    converted
}

impl FileCredentialStore {
    pub fn new(explicit_config: Option<PathBuf>) -> Self {
        Self { explicit_config }
    }

    pub fn save_login_profile(
        &self,
        profile_name: &str,
        base_url: &str,
        token: &str,
        make_default: bool,
    ) -> CliResult<PathBuf> {
        let (mut file, _) = ConfigFile::load(self.explicit_config.as_deref())?;
        let was_empty = file.profiles.is_empty();
        let default_missing = !file.profiles.contains_key(&file.default_profile);
        let profile = file.profiles.entry(profile_name.to_owned()).or_default();
        profile.api_url = Some(base_url.to_owned());
        profile.token = Some(token.to_owned());
        if make_default || was_empty || default_missing {
            file.default_profile = profile_name.to_owned();
        }
        file.save(self.explicit_config.as_deref())
    }
}

impl CredentialStore for FileCredentialStore {
    fn get_token(&self, profile: &str) -> Result<Option<String>, KernelError> {
        let (file, _) = ConfigFile::load(self.explicit_config.as_deref()).map_err(kernel_error)?;
        Ok(file
            .profiles
            .get(profile)
            .and_then(|stored| stored.token.clone()))
    }

    fn set_token(&mut self, profile: &str, token: &str) -> Result<(), KernelError> {
        let (mut file, _) =
            ConfigFile::load(self.explicit_config.as_deref()).map_err(kernel_error)?;
        file.profiles.entry(profile.to_owned()).or_default().token = Some(token.to_owned());
        file.save(self.explicit_config.as_deref())
            .map_err(kernel_error)?;
        Ok(())
    }

    fn clear_token(&mut self, profile: &str) -> Result<(), KernelError> {
        let (mut file, _) =
            ConfigFile::load(self.explicit_config.as_deref()).map_err(kernel_error)?;
        if let Some(stored) = file.profiles.get_mut(profile) {
            stored.token = None;
        }
        file.save(self.explicit_config.as_deref())
            .map_err(kernel_error)?;
        Ok(())
    }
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

    let store = FileCredentialStore::new(overrides.config.clone());
    let stored_token = store.get_token(&profile_name).map_err(CliError::from)?;
    let stdin_candidate = if overrides.token_stdin {
        Some(stdin_token.as_deref().unwrap_or(""))
    } else {
        None
    };
    let candidates = TokenCandidates {
        stdin: stdin_candidate,
        explicit: overrides.token.as_deref(),
        env: None,
        profile: stored_token.as_deref(),
    };
    let token = DefaultAuthResolver
        .resolve_token(&candidates)
        .map_err(CliError::from)?;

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
    use cloudfile_client::sdk::auth::CredentialStore;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn default_profile_resolution_and_path_override() {
        let file = ConfigFile(ProfileSet {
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
        });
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

    #[test]
    fn file_credential_store_reads_writes_and_clears_tokens() {
        let path = std::env::temp_dir().join(format!(
            "cloudfile-credential-store-test-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let mut store = FileCredentialStore::new(Some(path.clone()));
        assert_eq!(store.get_token("default").unwrap(), None);
        store.set_token("default", "cfat_test_token").unwrap();
        assert_eq!(
            store.get_token("default").unwrap().as_deref(),
            Some("cfat_test_token")
        );
        store.clear_token("default").unwrap();
        assert_eq!(store.get_token("default").unwrap(), None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn is_json_compatible_and_preserves_token_warning_helpers() {
        let warning = token_expiry_warning(&json!({
            "apiTokenExpiresAt": "2020-01-01T00:00:00Z"
        }))
        .expect("expired token warns");
        assert!(warning.contains("expired"));
        assert_eq!(mask_token("short"), "***");
        let file = ConfigFile::default();
        assert_eq!(file.version, 1);
        assert_eq!(file.default_profile, "default");
        let value = serde_json::to_value(&file).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["default_profile"], "default");
    }
}
