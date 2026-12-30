//! Server profile and profile-set models shared with the CLI shell.
//!
//! The JSON layout stays compatible with the existing CLI `config.json`
//! (`version: 1`, snake_case field names, active profile name). The CLI keeps
//! path resolution, `0600` permissions, atomic writes and command rendering.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
pub struct ServerProfile {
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
pub struct ProfileSet {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_profile_name")]
    pub default_profile: String,
    #[serde(default)]
    pub profiles: BTreeMap<String, ServerProfile>,
}

impl Default for ProfileSet {
    fn default() -> Self {
        Self {
            version: 1,
            default_profile: default_profile_name(),
            profiles: BTreeMap::new(),
        }
    }
}

impl ProfileSet {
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
    fn default_profile_resolution_and_masked_values() {
        let file = ProfileSet {
            version: 1,
            default_profile: "work".to_owned(),
            profiles: BTreeMap::from([(
                "work".to_owned(),
                ServerProfile {
                    api_url: Some("https://work.example.test/".to_owned()),
                    token: Some("cfat_secret_token_value".to_owned()),
                    default_space: Some("space-1".to_owned()),
                    ..ServerProfile::default()
                },
            )]),
        };
        assert_eq!(file.active_profile_name(None), "work");
        assert_eq!(file.active_profile_name(Some("other")), "other");
        let masked = file.masked_profile_value("work");
        assert_eq!(masked["tokenSet"], true);
        assert!(!masked.to_string().contains("cfat_secret_token_value"));
    }

    #[test]
    fn serializes_existing_config_file_shape() {
        let file = ProfileSet {
            version: 1,
            default_profile: "default".to_owned(),
            profiles: BTreeMap::from([(
                "default".to_owned(),
                ServerProfile {
                    api_url: Some("https://drive.example.test".to_owned()),
                    token: Some("cfat_example".to_owned()),
                    ..ServerProfile::default()
                },
            )]),
        };
        let value = serde_json::to_value(&file).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["default_profile"], "default");
        assert_eq!(
            value["profiles"]["default"]["api_url"],
            "https://drive.example.test"
        );
        let round_trip: ProfileSet = serde_json::from_value(value).unwrap();
        assert_eq!(round_trip.default_profile, "default");
        assert_eq!(
            round_trip.profiles["default"].token.as_deref(),
            Some("cfat_example")
        );
    }
}
