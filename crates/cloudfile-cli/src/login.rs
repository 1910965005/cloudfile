//! `cloudfile-cli login` / `logout`: browser device flow and direct token
//! login. Tokens are verified before saving and never printed to stdout.

use std::time::Duration;

use cloudfile_client::{
    sdk::{
        auth::{CredentialStore, poll_device_authorization, start_device_authorization},
        error::ErrorKind,
    },
    services::AuthIdentity,
};
use serde_json::json;

use crate::{
    args::GlobalOpts,
    client::ApiClient,
    config::{ConfigFile, DEFAULT_API_URL, FileCredentialStore},
    error::{CliError, CliResult},
    output::Output,
};

pub const CLI_SCOPES: [&str; 2] = ["spaces:read", "spaces:write"];

fn normalize_api_url(raw: &str) -> CliResult<String> {
    let trimmed = raw.trim().trim_end_matches('/').to_owned();
    let parsed = url::Url::parse(&trimmed)
        .map_err(|_| CliError::usage(format!("invalid API URL: {raw}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CliError::usage("API URL must use http:// or https://"));
    }
    Ok(trimmed)
}

fn login_profile_name(file: &ConfigFile, global: &GlobalOpts) -> String {
    file.active_profile_name(global.profile.as_deref())
}

fn login_api_url(file: &ConfigFile, profile_name: &str, global: &GlobalOpts) -> CliResult<String> {
    let raw = global
        .api_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            file.profiles
                .get(profile_name)
                .and_then(|profile| profile.api_url.clone())
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| DEFAULT_API_URL.to_owned());
    normalize_api_url(&raw)
}

async fn verify_identity(
    base_url: &str,
    token: &str,
    global: &GlobalOpts,
) -> CliResult<AuthIdentity> {
    let timeout = Duration::from_secs(global.timeout.unwrap_or(30).clamp(1, 86_400));
    let retries = global.retries.unwrap_or(2).min(20);
    let client = ApiClient::new(base_url, token, timeout, retries, global.verbose)?;
    client
        .domains()
        .verify_identity()
        .await
        .map_err(|error| {
            if error.kind == ErrorKind::Authentication {
                error.with_hint("the API token was rejected; check or recreate the token")
            } else {
                error
            }
        })
        .map_err(CliError::from)
}

fn login_result(
    profile_name: &str,
    base_url: &str,
    identity: &AuthIdentity,
    output: &Output,
    label: &str,
) {
    let value = json!({
        "profile": profile_name,
        "apiUrl": base_url,
        "user": {
            "displayName": identity.display_name,
            "email": identity.email,
        },
        "method": identity.method,
        "apiScopes": identity.scopes,
        "apiTokenExpiresAt": identity.token_expires_at,
    });
    if output.json {
        output.print_json(&value);
    } else {
        let target = match &identity.email {
            Some(email) => format!("{} <{}>", identity.display_name, email),
            None => identity.display_name.clone(),
        };
        output.info(format!(
            "{label} {base_url} as {target} (profile: {profile_name})"
        ));
        if let Some(expires_at) = &identity.token_expires_at {
            eprintln!("token expires at {expires_at}");
        }
    }
}

fn default_client_name() -> String {
    let host = std::env::var("HOSTNAME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::env::var("COMPUTERNAME")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| "unknown-host".to_owned());
    let host = host.trim();
    let host: String = host.chars().take(80).collect();
    format!("cloudfile-cli ({host})")
}

fn open_browser(url: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    #[cfg(target_os = "windows")]
    let (program, args) = ("cmd", vec!["/C", "start", "", url]);
    #[cfg(target_os = "macos")]
    let (program, args) = ("open", vec![url]);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let (program, args) = {
        if std::env::var("TERMUX_VERSION").is_ok()
            || std::env::var("PREFIX").is_ok_and(|v| v.contains("com.termux"))
        {
            ("termux-open-url", vec![url])
        } else {
            ("xdg-open", vec![url])
        }
    };
    use std::process::{Command, Stdio};
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

async fn device_login(
    base_url: &str,
    global: &GlobalOpts,
    client_name: Option<&str>,
    no_browser: bool,
) -> CliResult<(String, AuthIdentity)> {
    let timeout = Duration::from_secs(global.timeout.unwrap_or(30).clamp(1, 86_400));
    let client = cloudfile_client::sdk::transport::ApiClient::new_public(
        base_url,
        timeout,
        0,
        global.verbose,
    )?;
    let client_name = client_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(default_client_name);
    let authorization = start_device_authorization(&client, &client_name, &CLI_SCOPES).await?;

    eprintln!("Open this URL in your browser to authorize this device:");
    eprintln!("  {}", authorization.verification_uri_complete);
    eprintln!("  code: {}", authorization.user_code);
    if !no_browser && open_browser(&authorization.verification_uri_complete) {
        eprintln!("Browser opened. Waiting for authorization...");
    } else {
        eprintln!("Waiting for authorization...");
    }

    let token = poll_device_authorization(&client, &authorization, None).await?;
    let identity = verify_identity(base_url, &token, global).await?;
    eprintln!("Authorization approved.");
    Ok((token, identity))
}

pub async fn handle_login(
    global: &GlobalOpts,
    output: &Output,
    stdin_token: Option<&str>,
    client_name: Option<&str>,
    no_browser: bool,
    make_default: bool,
) -> CliResult<()> {
    let (file, _) = ConfigFile::load(global.config.as_deref())?;
    let profile_name = login_profile_name(&file, global);
    let base_url = login_api_url(&file, &profile_name, global)?;

    let direct_token = if global.token_stdin {
        let token = stdin_token.unwrap_or_default().trim();
        if token.is_empty() {
            return Err(CliError::usage(
                "--token-stdin was set but no token was provided on stdin",
            ));
        }
        Some(token.to_owned())
    } else {
        global
            .token
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };

    let (token, identity, label) = if let Some(token) = direct_token {
        let identity = verify_identity(&base_url, &token, global).await?;
        (token, identity, "Logged in to")
    } else {
        let (token, identity) = device_login(&base_url, global, client_name, no_browser).await?;
        (token, identity, "Logged in to")
    };
    let path = FileCredentialStore::new(global.config.clone()).save_login_profile(
        &profile_name,
        &base_url,
        &token,
        make_default,
    )?;
    login_result(&profile_name, &base_url, &identity, output, label);
    output.debug(format!("saved credentials to {}", path.display()));
    Ok(())
}

pub async fn handle_logout(global: &GlobalOpts, output: &Output) -> CliResult<()> {
    let (file, path) = ConfigFile::load(global.config.as_deref())?;
    let profile_name = file.active_profile_name(global.profile.as_deref());
    let existed = file.profiles.contains_key(&profile_name);
    let mut store = FileCredentialStore::new(global.config.clone());
    store.clear_token(&profile_name).map_err(CliError::from)?;
    if output.json {
        output.print_json(&json!({
            "profile": profile_name,
            "loggedOut": true,
            "profileExisted": existed,
            "configPath": path.display().to_string(),
        }));
    } else {
        output.info(format!("Logged out of profile {profile_name}"));
    }
    Ok(())
}
