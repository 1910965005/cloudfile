//! Command implementations.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use http::Method;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::JoinSet};
use uuid::Uuid;

use crate::{
    args::*,
    client::{ApiClient, expect_string},
    config::{ConfigFile, ConfigOverrides, DEFAULT_API_URL, read_token_from_stdin, resolve_config},
    error::{CliError, CliResult},
    output::Output,
    sync,
    target::{
        NodeKind, encode_path_segment, ensure_child_folder, find_child_folder, list_tree_entries,
        parse_uuid, query_string, resolve_default_space, resolve_dest_folder,
        resolve_folder_in_space, resolve_node_any, resolve_node_in_space, resolve_or_create_folder,
        resolve_space, resolve_typed_node, split_remote_target,
    },
    transfer::{UploadParams, collect_local_files, upload_file},
};

pub async fn dispatch(cli: Cli) -> CliResult<()> {
    let Cli { global, command } = cli;
    let output = Output::new(
        global.json,
        global.quiet,
        global.verbose,
        global.no_progress,
        global.detail,
    );
    let stdin_token = if global.token_stdin {
        Some(read_token_from_stdin()?)
    } else {
        None
    };

    match command {
        Command::Config { action } => {
            return handle_config(&global, &output, action, stdin_token).await;
        }
        Command::Completion { shell } => {
            print_completion(shell);
            return Ok(());
        }
        Command::Login {
            client_name,
            no_browser,
            make_default,
        } => {
            return crate::login::handle_login(
                &global,
                &output,
                stdin_token.as_deref(),
                client_name.as_deref(),
                no_browser,
                make_default,
            )
            .await;
        }
        Command::Logout => {
            return crate::login::handle_logout(&global, &output).await;
        }
        Command::Shell {
            no_highlight,
            no_history,
        } => {
            return Box::pin(crate::shell::run_shell(
                global,
                output,
                stdin_token.as_deref(),
                no_highlight,
                no_history,
            ))
            .await;
        }
        _ => {}
    }

    let overrides = ConfigOverrides {
        config: global.config.clone(),
        profile: global.profile.clone(),
        api_url: global.api_url.clone(),
        token: global.token.clone(),
        token_stdin: global.token_stdin,
        timeout_seconds: global.timeout,
        retries: global.retries,
    };
    let config = resolve_config(&overrides, stdin_token)?;
    let client = ApiClient::new(
        &config.api_url,
        &config.token,
        Duration::from_secs(config.timeout_seconds),
        config.retries,
        global.verbose,
    )?;
    let dry_run = global.dry_run;
    output.debug(format!(
        "profile={} api={} config={}",
        config.profile,
        config.api_url,
        config.config_path.display()
    ));

    match command {
        Command::Config { .. }
        | Command::Completion { .. }
        | Command::Login { .. }
        | Command::Logout
        | Command::Shell { .. } => unreachable!(),
        Command::Whoami => cmd_whoami(&client, &output).await,
        Command::Doctor => cmd_doctor(&client, &output).await,
        Command::Spaces => cmd_spaces(&client, &output).await,
        Command::Ls {
            target,
            path,
            folder,
        } => {
            cmd_ls(
                &client,
                &config,
                &output,
                target.as_deref(),
                path.as_deref(),
                folder,
            )
            .await
        }
        Command::Stat { target } => cmd_stat(&client, &config, &output, &target).await,
        Command::Mkdir {
            paths,
            parents,
            parent,
            space,
        } => {
            cmd_mkdir(
                &client,
                &config,
                &output,
                &paths,
                parents,
                parent,
                space.as_deref(),
                dry_run,
            )
            .await
        }
        Command::Rename { target, new_name } => {
            cmd_rename(&client, &config, &output, &target, &new_name, dry_run).await
        }
        Command::Move { target, dest } => {
            cmd_move(&client, &config, &output, &target, &dest, dry_run).await
        }
        Command::Copy {
            target,
            dest,
            name,
            conflict,
            wait,
        } => {
            cmd_copy(
                &client,
                &config,
                &output,
                &target,
                &dest,
                name.as_deref(),
                conflict,
                wait,
                dry_run,
            )
            .await
        }
        Command::CopyJob { job_id } => cmd_copy_job(&client, &output, job_id).await,
        Command::CopyCancel { job_id } => cmd_copy_cancel(&client, &output, job_id, dry_run).await,
        Command::Upload {
            files,
            to,
            space,
            parent,
            name,
            content_type,
            resume,
            target_file,
            mode,
            transfers,
        } => {
            cmd_upload(
                &client,
                &config,
                &output,
                &files,
                to.as_deref(),
                space.as_deref(),
                parent,
                name,
                content_type,
                resume,
                target_file.as_deref(),
                mode,
                transfers,
                dry_run,
            )
            .await
        }
        Command::Download {
            target,
            output: out_path,
            output_file,
            resume,
            transfers,
        } => {
            cmd_download(
                &client,
                &config,
                &output,
                &target,
                &out_path,
                output_file.as_deref(),
                resume,
                transfers,
                dry_run,
            )
            .await
        }
        Command::DownloadVersion {
            target,
            version,
            output: out_path,
            resume,
        } => {
            cmd_download_version(
                &client, &config, &output, &target, &version, &out_path, resume, dry_run,
            )
            .await
        }
        Command::Versions { target } => cmd_versions(&client, &config, &output, &target).await,
        Command::RestoreVersion { target, version } => {
            cmd_restore_version(&client, &config, &output, &target, &version, dry_run).await
        }
        Command::DeleteVersion { target, version } => {
            cmd_delete_version(&client, &config, &output, &target, &version, dry_run).await
        }
        Command::Trash { action } => cmd_trash(&client, &output, action, dry_run).await,
        Command::Remove { node_type, targets } => {
            cmd_remove(&client, &config, &output, node_type, &targets, dry_run).await
        }
        Command::Restore { node_type, id } => {
            cmd_restore_single(&client, &output, node_type, id, dry_run).await
        }
        Command::Share { action } => cmd_share(&client, &config, &output, action, dry_run).await,
        Command::Search {
            query,
            space,
            kind,
            owner,
            updated_after,
            updated_before,
            min_size,
            max_size,
            scope,
            tag_ids,
            favorite,
            has_comments,
            limit,
            offset,
        } => {
            cmd_search(
                &client,
                &config,
                &output,
                &query,
                SearchOptions {
                    space,
                    kind,
                    owner,
                    updated_after,
                    updated_before,
                    min_size,
                    max_size,
                    scope,
                    tag_ids,
                    favorite,
                    has_comments,
                    limit,
                    offset,
                },
            )
            .await
        }
        Command::Tags { action } => cmd_tags(&client, &config, &output, action).await,
        Command::Favorites { action } => cmd_favorites(&client, &config, &output, action).await,
        Command::Comments { action } => cmd_comments(&client, &config, &output, action).await,
        Command::Activity {
            limit,
            offset,
            action,
            space,
        } => cmd_activity(&client, &config, &output, limit, offset, action, space).await,
        Command::FileRequests { action } => {
            cmd_file_requests(&client, &config, &output, action, dry_run).await
        }
        Command::Directory { action } => cmd_directory(&client, &output, action).await,
        Command::Members { action } => cmd_members(&client, &output, action, dry_run).await,
        Command::Sync { action } => cmd_sync(&client, &config, &output, action, dry_run).await,
    }
}

// ---------------------------------------------------------------------------
// Config / completion / diagnostics
// ---------------------------------------------------------------------------

fn print_completion(shell: CompletionShell) {
    // Minimal, dependency-free completion templates. They cover the stable
    // top-level subcommands; dynamic arguments (UUIDs/paths) are completed by
    // the shell from the filesystem.
    let commands = [
        "whoami",
        "doctor",
        "spaces",
        "config",
        "completion",
        "ls",
        "stat",
        "mkdir",
        "rename",
        "move",
        "copy",
        "copy-job",
        "copy-cancel",
        "upload",
        "download",
        "download-version",
        "versions",
        "restore-version",
        "delete-version",
        "trash",
        "remove",
        "restore",
        "share",
        "search",
        "tags",
        "favorites",
        "comments",
        "activity",
        "file-requests",
        "directory",
        "members",
        "sync",
    ];
    let globals = [
        "--api-url",
        "--token",
        "--token-stdin",
        "--profile",
        "--config",
        "--json",
        "--quiet",
        "--verbose",
        "--no-progress",
        "--dry-run",
        "--timeout",
        "--retries",
        "--help",
        "--version",
    ];
    match shell {
        CompletionShell::Bash => {
            println!("# bash completion for cloudfile-cli");
            println!("_cloudfile_cli() {{");
            println!("  local cur=\"${{COMP_WORDS[COMP_CWORD]}}\"");
            println!("  if [ \"$COMP_CWORD\" -eq 1 ]; then");
            println!(
                "    COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\") );",
                commands.join(" ")
            );
            println!("    return 0;");
            println!("  fi");
            println!(
                "  COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\") );",
                globals.join(" ")
            );
            println!("}}");
            println!("complete -F _cloudfile_cli cloudfile-cli");
        }
        CompletionShell::Zsh => {
            println!("#compdef cloudfile-cli");
            println!("_cloudfile_cli() {{");
            println!("  local -a commands globals");
            println!(
                "  commands=({});",
                commands
                    .iter()
                    .map(|c| format!("'{c}'"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            println!(
                "  globals=({});",
                globals
                    .iter()
                    .map(|g| format!("'{g}'"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            println!(
                "  if (( CURRENT == 2 )); then _describe 'command' commands; else _describe 'option' globals; fi"
            );
            println!("}}");
            println!("compdef _cloudfile_cli cloudfile-cli");
        }
        CompletionShell::Fish => {
            for command in commands {
                println!("complete -c cloudfile-cli -n '__fish_use_subcommand' -a '{command}'");
            }
            for global in globals {
                let name = global.trim_start_matches("--");
                println!("complete -c cloudfile-cli -l '{name}'");
            }
        }
        CompletionShell::Powershell => {
            println!(
                "Register-ArgumentCompleter -Native -CommandName 'cloudfile-cli' -ScriptBlock {{"
            );
            println!("  param($wordToComplete, $commandAst, $cursorPosition)");
            println!(
                "  $items = @({});",
                commands
                    .iter()
                    .map(|c| format!("'{c}'"))
                    .chain(globals.iter().map(|g| format!("'{g}'")))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            println!(
                "  $items | Where-Object {{ $_ -like \"$wordToComplete*\" }} | ForEach-Object {{ [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_) }}"
            );
            println!("}}");
        }
        CompletionShell::Elvish => {
            println!("set edit:completion:arg-completer[cloudfile-cli] = {{|@words|");
            println!("  put {}", commands.join(" "));
            println!("}}");
        }
    }
}

async fn handle_config(
    global: &GlobalOpts,
    output: &Output,
    action: ConfigAction,
    stdin_token: Option<String>,
) -> CliResult<()> {
    let explicit = global.config.as_deref();
    match action {
        ConfigAction::Path => {
            let path = crate::config::config_path(explicit);
            if output.json {
                output.print_json(&json!({ "configPath": path.display().to_string() }));
            } else {
                output.info(path.display().to_string());
            }
        }
        ConfigAction::List => {
            let (file, path) = ConfigFile::load(explicit)?;
            let mut value = file.masked_list_value();
            value["configPath"] = json!(path.display().to_string());
            if output.json {
                output.print_json(&value);
            } else if file.profiles.is_empty() {
                output.info("no profiles configured");
            } else if output.detail {
                let rows: Vec<Vec<String>> = file
                    .profiles
                    .keys()
                    .map(|profile| {
                        vec![
                            profile.clone(),
                            if file.default_profile == *profile {
                                "*".to_owned()
                            } else {
                                String::new()
                            },
                            file.profiles[profile]
                                .api_url
                                .clone()
                                .unwrap_or_else(|| DEFAULT_API_URL.to_owned()),
                            if file.profiles[profile]
                                .token
                                .as_deref()
                                .is_some_and(|token| !token.is_empty())
                            {
                                "token-set".to_owned()
                            } else {
                                "no-token".to_owned()
                            },
                        ]
                    })
                    .collect();
                output.table(&["PROFILE", "DEFAULT", "API_URL", "TOKEN"], &rows);
            } else {
                for profile in file.profiles.keys() {
                    let marker = if file.default_profile == *profile {
                        "*"
                    } else {
                        " "
                    };
                    let url = file.profiles[profile]
                        .api_url
                        .clone()
                        .unwrap_or_else(|| DEFAULT_API_URL.to_owned());
                    let token_state = if file.profiles[profile]
                        .token
                        .as_deref()
                        .is_some_and(|token| !token.is_empty())
                    {
                        "token-set"
                    } else {
                        "no-token"
                    };
                    output.line(format!("{marker} {profile}  {url}  {token_state}"));
                }
            }
        }
        ConfigAction::Get => {
            let (file, path) = ConfigFile::load(explicit)?;
            let profile = file.active_profile_name(global.profile.as_deref());
            let mut value = file.masked_profile_value(&profile);
            value["configPath"] = json!(path.display().to_string());
            if output.json {
                output.print_json(&value);
            } else {
                output.key_values(&[
                    ("profile", profile),
                    ("config", path.display().to_string()),
                    (
                        "apiUrl",
                        value["apiUrl"].as_str().unwrap_or_default().to_owned(),
                    ),
                    (
                        "token",
                        value["token"].as_str().unwrap_or("(not set)").to_owned(),
                    ),
                    (
                        "defaultSpace",
                        value["defaultSpace"]
                            .as_str()
                            .unwrap_or("(not set)")
                            .to_owned(),
                    ),
                    ("timeoutSeconds", value["timeoutSeconds"].to_string()),
                    ("retries", value["retries"].to_string()),
                ]);
            }
        }
        ConfigAction::Set {
            default_space,
            make_default,
        } => {
            if global.dry_run {
                let value = json!({
                    "dryRun": true,
                    "action": "config-set",
                    "profile": global.profile.as_deref().unwrap_or("default"),
                });
                output.emit_value(&value, Some("dry-run: config not modified".to_owned()));
                return Ok(());
            }
            let (mut file, path) = ConfigFile::load(explicit)?;
            let profile_name = file.active_profile_name(global.profile.as_deref());
            let profile = file.profiles.entry(profile_name.clone()).or_default();
            let mut changed = false;
            if let Some(api_url) = global
                .api_url
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                profile.api_url = Some(api_url.trim_end_matches('/').to_owned());
                changed = true;
            }
            let token_value = if global.token_stdin {
                stdin_token.clone()
            } else {
                global
                    .token
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
            };
            if let Some(token) = token_value {
                if global.token_stdin && token.is_empty() {
                    return Err(CliError::usage(
                        "--token-stdin was set but no token was provided on stdin",
                    ));
                }
                profile.token = Some(token);
                changed = true;
            }
            if let Some(space) = default_space {
                profile.default_space = Some(space);
                changed = true;
            }
            if let Some(timeout) = global.timeout {
                profile.timeout_seconds = Some(timeout.clamp(1, 86_400));
                changed = true;
            }
            if let Some(retries) = global.retries {
                profile.retries = Some(retries.min(20));
                changed = true;
            }
            if make_default {
                file.default_profile = profile_name.clone();
                changed = true;
            }
            if !changed {
                return Err(CliError::usage(
                    "nothing to update; pass --api-url, --token/--token-stdin, --default-space, --timeout, --retries or --make-default",
                ));
            }
            if file.profiles.values().all(|p| p.token.is_none()) && file.default_profile.is_empty()
            {
                file.default_profile = profile_name.clone();
            }
            file.save(explicit)?;
            let mut value = file.masked_profile_value(&profile_name);
            value["configPath"] = json!(path.display().to_string());
            if output.json {
                output.print_json(&value);
            } else {
                output.info(format!(
                    "profile '{profile_name}' saved to {}",
                    path.display()
                ));
            }
        }
        ConfigAction::Use { profile } => {
            let (mut file, path) = ConfigFile::load(explicit)?;
            if !file.profiles.contains_key(&profile) {
                return Err(CliError::not_found(format!(
                    "profile '{profile}' does not exist in {}",
                    path.display()
                )));
            }
            file.default_profile = profile.clone();
            file.save(explicit)?;
            if output.json {
                output.print_json(&json!({
                    "defaultProfile": profile,
                    "configPath": path.display().to_string(),
                }));
            } else {
                output.info(format!("default profile is now '{profile}'"));
            }
        }
        ConfigAction::Remove { profile } => {
            let (mut file, path) = ConfigFile::load(explicit)?;
            if !file.profiles.contains_key(&profile) {
                return Err(CliError::not_found(format!(
                    "profile '{profile}' does not exist in {}",
                    path.display()
                )));
            }
            if file.default_profile == profile && file.profiles.len() > 1 {
                return Err(CliError::usage(
                    "cannot remove the default profile while other profiles exist; run `config use <other>` first",
                ));
            }
            file.profiles.remove(&profile);
            if file.default_profile == profile
                && let Some(next) = file.profiles.keys().next()
            {
                file.default_profile = next.clone();
            }
            file.save(explicit)?;
            if output.json {
                output.print_json(&json!({
                    "removed": profile,
                    "configPath": path.display().to_string(),
                    "defaultProfile": file.default_profile,
                }));
            } else {
                output.info(format!("profile '{profile}' removed"));
            }
        }
    }
    Ok(())
}

async fn cmd_whoami(client: &ApiClient, output: &Output) -> CliResult<()> {
    let value = client.domains().auth_me().await?;
    if output.json {
        output.print_json(&value);
    } else {
        let user = value.get("user").unwrap_or(&Value::Null);
        let display_name = user
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or("-");
        let email = user.get("email").and_then(Value::as_str).unwrap_or("-");
        let method = value.get("method").and_then(Value::as_str).unwrap_or("-");
        let admin = user
            .get("isPlatformAdmin")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        output.key_values(&[
            ("displayName", display_name.to_owned()),
            ("email", email.to_owned()),
            ("method", method.to_owned()),
            ("platformAdmin", admin.to_string()),
        ]);
    }
    Ok(())
}

async fn cmd_doctor(client: &ApiClient, output: &Output) -> CliResult<()> {
    let mut checks = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut first_error: Option<CliError> = None;
    let endpoints: [(&str, &str); 5] = [
        ("system-info", "/api/v1/system/info"),
        ("auth-me", "/api/v1/auth/me"),
        ("capabilities", "/api/v1/system/capabilities"),
        ("spaces", "/api/v1/spaces"),
        ("healthz", "/healthz"),
    ];
    for (name, _path) in endpoints {
        let response = match name {
            "system-info" => client.domains().system_info().await,
            "auth-me" => client.domains().auth_me().await,
            "capabilities" => client.domains().system_capabilities().await,
            "spaces" => client.domains().list_spaces().await,
            _ => client.domains().healthz().await,
        }
        .map_err(CliError::from);
        match response {
            Ok(value) => {
                let detail = match name {
                    "system-info" => format!(
                        "{} {} (api {})",
                        value
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("cloudfile"),
                        value.get("version").and_then(Value::as_str).unwrap_or("?"),
                        value
                            .get("apiVersion")
                            .and_then(Value::as_str)
                            .unwrap_or("?")
                    ),
                    "auth-me" => {
                        if let Some(warning) = crate::config::token_expiry_warning(&value) {
                            warnings.push(warning);
                        }
                        let user = value.get("user").unwrap_or(&Value::Null);
                        let base = format!(
                            "{} ({})",
                            user.get("displayName")
                                .and_then(Value::as_str)
                                .unwrap_or("-"),
                            value.get("method").and_then(Value::as_str).unwrap_or("-")
                        );
                        match value.get("apiTokenExpiresAt").and_then(Value::as_str) {
                            Some(expires_at) => format!("{base}, token expires {expires_at}"),
                            None => base,
                        }
                    }
                    "spaces" => format!("{} space(s)", value.as_array().map(Vec::len).unwrap_or(0)),
                    "capabilities" => "ok".to_owned(),
                    _ => value
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("ok")
                        .to_owned(),
                };
                checks.push(json!({"name": name, "ok": true, "detail": detail}));
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(CliError::new(
                        error.exit_code,
                        format!("doctor check '{name}' failed: {error}"),
                    ));
                }
                checks.push(json!({"name": name, "ok": false, "detail": error.message}));
            }
        }
    }
    let result = json!({
        "ok": first_error.is_none(),
        "checks": checks,
        "warnings": warnings,
    });
    if output.json {
        output.print_json(&result);
    } else {
        let rows: Vec<Vec<String>> = checks
            .iter()
            .map(|check| {
                vec![
                    check["name"].as_str().unwrap_or_default().to_owned(),
                    if check["ok"].as_bool().unwrap_or(false) {
                        "ok".to_owned()
                    } else {
                        "failed".to_owned()
                    },
                    check["detail"].as_str().unwrap_or_default().to_owned(),
                ]
            })
            .collect();
        output.table(&["CHECK", "STATUS", "DETAIL"], &rows);
        for warning in &warnings {
            output.note(format!("warning: {warning}"));
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(())
}

async fn cmd_spaces(client: &ApiClient, output: &Output) -> CliResult<()> {
    let value = client.domains().list_spaces().await?;
    if output.json {
        output.print_json(&value);
    } else if output.detail {
        let mut rows = Vec::new();
        for space in value.as_array().into_iter().flatten() {
            rows.push(vec![
                expect_string(space, "id")?.to_owned(),
                space
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_owned(),
                space
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_owned(),
                expect_string(space, "name")?.to_owned(),
            ]);
        }
        output.table(&["ID", "KIND", "ROLE", "NAME"], &rows);
    } else {
        for space in value.as_array().into_iter().flatten() {
            let name = expect_string(space, "name")?;
            let kind = space.get("kind").and_then(Value::as_str).unwrap_or("-");
            output.line(format!("{name} ({kind})"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Metadata / directory operations
// ---------------------------------------------------------------------------

async fn resolve_ls_scope(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    target: Option<&str>,
    path: Option<&str>,
) -> CliResult<(Uuid, String)> {
    let default_ref = config.default_space.as_deref();
    let Some(target) = target.map(str::trim).filter(|value| !value.is_empty()) else {
        let space = resolve_default_space(client, default_ref, None).await?;
        return Ok((space.id, path.unwrap_or("").to_owned()));
    };
    if let Some(second) = path {
        let (space_ref, prefix) = split_remote_target(target);
        let space =
            resolve_default_space(client, default_ref, Some(space_ref.unwrap_or(target))).await?;
        let mut combined = prefix.trim_matches('/').to_owned();
        if !combined.is_empty() {
            combined.push('/');
        }
        combined.push_str(second.trim().trim_matches('/'));
        return Ok((space.id, combined));
    }
    let (space_ref, target_path) = split_remote_target(target);
    if let Some(space_ref) = space_ref {
        let space = resolve_default_space(client, default_ref, Some(space_ref)).await?;
        return Ok((space.id, target_path.to_owned()));
    }
    if Uuid::parse_str(target).is_ok() {
        let space = resolve_default_space(client, default_ref, Some(target)).await?;
        return Ok((space.id, String::new()));
    }
    let default_space = resolve_default_space(client, default_ref, None).await?;
    match resolve_node_in_space(client, default_space.id, target).await {
        Ok(_) => Ok((default_space.id, target.to_owned())),
        Err(error) if error.exit_code == crate::error::EXIT_NOT_FOUND => {
            if target.contains('/') || target.starts_with('.') || target.starts_with('~') {
                return Err(error);
            }
            match resolve_space(client, target).await {
                Ok(space) => Ok((space.id, String::new())),
                Err(_) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

async fn cmd_ls(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: Option<&str>,
    path: Option<&str>,
    folder: Option<Uuid>,
) -> CliResult<()> {
    if folder.is_some() && path.is_some_and(|value| !value.trim().is_empty()) {
        return Err(CliError::usage("use either a path or --folder, not both"));
    }
    let entries_value = if let Some(folder_id) = folder {
        client.domains().list_folder_entries(folder_id).await?
    } else {
        let (space_id, remote_path) = resolve_ls_scope(client, config, target, path).await?;
        let path = remote_path.trim();
        if path.is_empty() || path == "/" {
            client.domains().list_space_entries(space_id).await?
        } else {
            let node = resolve_node_in_space(client, space_id, path).await?;
            match node.kind {
                NodeKind::Folder => {
                    client
                        .get_json(&format!("/api/v1/folders/{}/entries", node.id))
                        .await?
                }
                NodeKind::File => Value::Array(vec![node.raw]),
            }
        }
    };
    let entries = entries_value
        .as_array()
        .ok_or_else(|| CliError::general("unexpected entries response"))?;
    let mut sorted: Vec<&Value> = entries.iter().collect();
    sorted.sort_by(|left, right| {
        let left_folder = left.get("kind").and_then(Value::as_str) == Some("folder");
        let right_folder = right.get("kind").and_then(Value::as_str) == Some("folder");
        right_folder.cmp(&left_folder).then_with(|| {
            let left_name = left.get("name").and_then(Value::as_str).unwrap_or("");
            let right_name = right.get("name").and_then(Value::as_str).unwrap_or("");
            left_name
                .to_lowercase()
                .cmp(&right_name.to_lowercase())
                .then_with(|| left_name.cmp(right_name))
        })
    });
    if output.json {
        output.print_json(&Value::Array(entries.clone()));
    } else if output.detail {
        let rows: Vec<Vec<String>> = sorted
            .iter()
            .map(|entry| {
                let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("-");
                let name = entry.get("name").and_then(Value::as_str).unwrap_or("-");
                let display_name = if kind == "folder" {
                    format!("{name}/")
                } else {
                    name.to_owned()
                };
                let size = entry
                    .get("sizeBytes")
                    .and_then(Value::as_i64)
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "-".to_owned());
                let updated = entry
                    .get("updatedAt")
                    .and_then(Value::as_str)
                    .map(|value| value.chars().take(19).collect::<String>().replace('T', " "))
                    .unwrap_or_else(|| "-".to_owned());
                vec![
                    kind.to_owned(),
                    size,
                    updated,
                    entry
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("-")
                        .to_owned(),
                    display_name,
                ]
            })
            .collect();
        output.table(&["TYPE", "SIZE", "UPDATED", "ID", "NAME"], &rows);
    } else {
        for entry in sorted {
            let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
            let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
            if kind == "folder" {
                output.line(format!("{name}/"));
            } else {
                output.line(name);
            }
        }
    }
    Ok(())
}

async fn cmd_stat(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
) -> CliResult<()> {
    let node = resolve_node_any(client, config, target).await?;
    let file_detail = if node.kind == NodeKind::File {
        Some(
            client
                .get_json(&format!("/api/v1/files/{}", node.id))
                .await?,
        )
    } else {
        None
    };
    let raw = file_detail.as_ref().unwrap_or(&node.raw);
    let child_count = if node.kind == NodeKind::Folder {
        client
            .get_json(&format!("/api/v1/folders/{}/entries", node.id))
            .await
            .ok()
            .and_then(|value| value.as_array().map(|items| items.len() as i64))
    } else {
        None
    };
    let version_count = raw.get("versionCount").and_then(Value::as_i64);
    if output.json {
        let mut value = raw.clone();
        if !value.is_object() {
            value = json!({});
        }
        value["kind"] = json!(node.kind.as_str());
        value["id"] = json!(node.id);
        value["spaceId"] = json!(node.space_id);
        value["parentId"] = json!(node.parent_id);
        value["name"] = json!(node.name);
        value["sizeBytes"] = json!(node.size_bytes);
        value["contentType"] = json!(node.content_type);
        value["updatedAt"] = json!(node.updated_at);
        if let Some(version_count) = version_count {
            value["versionCount"] = json!(version_count);
        }
        if let Some(child_count) = child_count {
            value["childCount"] = json!(child_count);
        }
        output.print_json(&value);
    } else {
        let mut pairs: Vec<(&str, String)> = vec![
            ("kind", node.kind.as_str().to_owned()),
            ("name", node.name.clone()),
            ("id", node.id.to_string()),
            ("spaceId", node.space_id.to_string()),
            (
                "parentId",
                node.parent_id.map(|id| id.to_string()).unwrap_or_default(),
            ),
        ];
        if let Some(size) = node.size_bytes {
            pairs.push(("sizeBytes", size.to_string()));
        }
        if let Some(content_type) = &node.content_type {
            pairs.push(("contentType", content_type.clone()));
        }
        if let Some(created_by) = raw.get("createdBy").and_then(Value::as_str) {
            pairs.push(("createdBy", created_by.to_owned()));
        }
        if let Some(created_at) = raw.get("createdAt").and_then(Value::as_str) {
            pairs.push(("createdAt", created_at.to_owned()));
        }
        if let Some(updated_at) = node.updated_at.clone() {
            pairs.push(("updatedAt", updated_at));
        }
        if let Some(version_count) = version_count {
            pairs.push(("versionCount", version_count.to_string()));
        }
        if let Some(child_count) = child_count {
            pairs.push(("childCount", child_count.to_string()));
        }
        if output.detail {
            if let Some(tenant_id) = raw.get("tenantId").and_then(Value::as_str) {
                pairs.push(("tenantId", tenant_id.to_owned()));
            }
            if let Some(blob_id) = raw.get("blobId").and_then(Value::as_str) {
                pairs.push(("blobId", blob_id.to_owned()));
            }
        }
        output.key_values(&pairs);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn cmd_mkdir(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    paths: &[String],
    _parents: bool,
    parent: Option<Uuid>,
    space_ref: Option<&str>,
    dry_run: bool,
) -> CliResult<()> {
    if paths.is_empty() {
        return Err(CliError::usage(
            "at least one folder path is required; usage: mkdir [-p] <path...>",
        ));
    }
    let default_ref = config.default_space.as_deref();
    let parent_folder = if let Some(parent_id) = parent {
        Some(
            client
                .get_json(&format!("/api/v1/folders/{parent_id}"))
                .await?,
        )
    } else {
        None
    };
    let parent_space = parent_folder
        .as_ref()
        .map(|folder| parse_uuid(expect_string(folder, "spaceId")?, "spaceId"))
        .transpose()?;
    let explicit_space = space_ref.map(str::trim).filter(|value| !value.is_empty());
    let mut dry_items = Vec::new();
    let mut results = Vec::new();

    for raw_path in paths {
        let (prefix, path_part) = split_remote_target(raw_path);
        let selected_space = match prefix {
            Some(prefix) => {
                if let Some(explicit) = explicit_space
                    && explicit != prefix
                {
                    return Err(CliError::usage(
                        "--space conflicts with the space prefix in the folder path",
                    ));
                }
                Some(prefix)
            }
            None => explicit_space,
        };
        let space = resolve_default_space(client, default_ref, selected_space).await?;
        if let Some(parent_space) = parent_space
            && parent_space != space.id
        {
            return Err(CliError::usage(
                "--parent-id folder is not in the requested space",
            ));
        }
        let trimmed = path_part.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Err(CliError::usage("folder path must not be empty"));
        }
        let segments: Vec<&str> = trimmed.split('/').collect();
        if segments.iter().any(|segment| {
            segment.is_empty() || *segment == "." || *segment == ".." || segment.contains('\\')
        }) {
            return Err(CliError::usage(format!("invalid folder path: {raw_path}")));
        }
        if dry_run {
            dry_items.push(json!({
                "spaceId": space.id,
                "path": trimmed,
                "parents": true,
            }));
            output.info(format!("dry-run: would create folder /{trimmed}"));
            continue;
        }
        let mut current = parent.clone();
        let mut final_folder = Value::Null;
        let mut final_id: Option<Uuid> = None;
        let mut created = false;
        for (index, segment) in segments.iter().enumerate() {
            let existing = find_child_folder(client, space.id, current, segment).await?;
            let folder_id = if let Some(existing) = existing {
                if index + 1 == segments.len() {
                    created = false;
                }
                existing
            } else {
                let body = json!({ "name": segment, "parentId": current });
                let folder = client
                    .post_json(&format!("/api/v1/spaces/{}/folders", space.id), &body)
                    .await?;
                let id = parse_uuid(expect_string(&folder, "id")?, "folder id")?;
                if index + 1 == segments.len() {
                    final_folder = folder;
                    created = true;
                }
                id
            };
            current = Some(folder_id);
            if index + 1 == segments.len() {
                final_id = Some(folder_id);
                if !created {
                    final_folder = client
                        .get_json(&format!("/api/v1/folders/{folder_id}"))
                        .await?;
                }
            }
        }
        let folder_id = final_id.expect("mkdir path has at least one segment");
        let name = expect_string(&final_folder, "name")?.to_owned();
        if created {
            output.info(format!("created folder {folder_id} {name}"));
        } else {
            output.info(format!("folder ready: {name} {folder_id}"));
        }
        results.push(final_folder);
    }

    if output.json {
        if dry_run {
            if dry_items.len() == 1 {
                output.print_json(&dry_items[0]);
            } else {
                output.print_json(&dry_items);
            }
        } else if results.len() == 1 {
            output.print_json(&results[0]);
        } else {
            output.print_json(&results);
        }
    }
    Ok(())
}

async fn cmd_rename(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
    new_name: &str,
    dry_run: bool,
) -> CliResult<()> {
    let node = resolve_node_any(client, config, target).await?;
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err(CliError::usage("new name must not be empty"));
    }
    if dry_run {
        let value = json!({
            "dryRun": true, "action": "rename", "kind": node.kind.as_str(),
            "nodeId": node.id, "name": new_name,
        });
        output.emit_value(
            &value,
            Some(format!("dry-run: would rename {} to {new_name}", node.id)),
        );
        return Ok(());
    }
    let path = match node.kind {
        NodeKind::File => format!("/api/v1/files/{}", node.id),
        NodeKind::Folder => format!("/api/v1/folders/{}", node.id),
    };
    let value = client
        .put_json_patch(&path, &json!({ "name": new_name }))
        .await?;
    if output.json {
        output.print_json(&value);
    } else {
        output.info(format!(
            "renamed {} {} to {new_name}",
            node.kind.as_str(),
            node.id
        ));
    }
    Ok(())
}

async fn cmd_move(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
    dest: &str,
    dry_run: bool,
) -> CliResult<()> {
    let node = resolve_node_any(client, config, target).await?;
    let destination = resolve_dest_folder(client, config, dest).await?;
    if destination.space_id != node.space_id {
        return Err(CliError::usage(
            "cross-space move is not supported by the API; use copy + remove instead",
        ));
    }
    if node.kind == NodeKind::Folder && destination.folder_id == Some(node.id) {
        return Err(CliError::usage("cannot move a folder into itself"));
    }
    if dry_run {
        let value = json!({
            "dryRun": true, "action": "move", "kind": node.kind.as_str(),
            "nodeId": node.id, "targetParentId": destination.folder_id,
        });
        output.emit_value(
            &value,
            Some(format!(
                "dry-run: would move {} to {:?}",
                node.id, destination.folder_id
            )),
        );
        return Ok(());
    }
    let path = match node.kind {
        NodeKind::File => format!("/api/v1/files/{}/move", node.id),
        NodeKind::Folder => format!("/api/v1/folders/{}/move", node.id),
    };
    let value = client
        .post_json(&path, &json!({ "parentId": destination.folder_id }))
        .await?;
    if output.json {
        output.print_json(&value);
    } else {
        output.info(format!(
            "moved {} {} to {:?}",
            node.kind.as_str(),
            node.id,
            destination.folder_id
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn cmd_copy(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
    dest: &str,
    name: Option<&str>,
    conflict: CopyConflictArg,
    wait: bool,
    dry_run: bool,
) -> CliResult<()> {
    let node = resolve_node_any(client, config, target).await?;
    let destination = resolve_dest_folder(client, config, dest).await?;
    let target_name = name.unwrap_or(&node.name);
    if dry_run {
        let value = json!({
            "dryRun": true, "action": "copy", "kind": node.kind.as_str(),
            "nodeId": node.id, "targetSpaceId": destination.space_id,
            "targetParentId": destination.folder_id, "name": target_name,
            "conflictPolicy": conflict.as_str(),
        });
        output.emit_value(
            &value,
            Some(format!(
                "dry-run: would copy {} {} as {target_name}",
                node.kind.as_str(),
                node.id
            )),
        );
        return Ok(());
    }
    match node.kind {
        NodeKind::File => {
            let value = client
                .post_json(
                    &format!("/api/v1/files/{}/copy", node.id),
                    &json!({
                        "targetSpaceId": destination.space_id,
                        "targetParentId": destination.folder_id,
                        "name": target_name,
                    }),
                )
                .await?;
            if output.json {
                output.print_json(&value);
            } else {
                output.info(format!(
                    "copied file {} -> {} ({})",
                    node.id,
                    value.get("id").and_then(Value::as_str).unwrap_or("?"),
                    target_name
                ));
            }
        }
        NodeKind::Folder => {
            let job = client
                .post_json(
                    &format!("/api/v1/folders/{}/copy", node.id),
                    &json!({
                        "targetSpaceId": destination.space_id,
                        "targetParentId": destination.folder_id,
                        "name": target_name,
                        "conflictPolicy": conflict.as_str(),
                    }),
                )
                .await?;
            let job_id = expect_string(&job, "id")?.to_owned();
            let mut final_job = job;
            if wait {
                final_job = wait_copy_job(client, output, &job_id).await?;
            }
            emit_job(output, &final_job, "copy job")?;
        }
    }
    Ok(())
}

async fn wait_copy_job(client: &ApiClient, output: &Output, job_id: &str) -> CliResult<Value> {
    let mut attempts = 0u32;
    loop {
        attempts += 1;
        if attempts > 1200 {
            return Err(CliError::network("timed out waiting for copy job"));
        }
        let job = client
            .get_json(&format!("/api/v1/copy-jobs/{job_id}"))
            .await?;
        let status = job.get("status").and_then(Value::as_str).unwrap_or("");
        if !matches!(status, "pending" | "running") {
            if status == "succeeded" {
                return Ok(job);
            }
            let error = job
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("no details");
            return Err(CliError::conflict(format!(
                "copy job {job_id} finished with status {status}: {error}"
            )));
        }
        output.progress(format!(
            "copy job {job_id}: {status} {}/{} files",
            job.get("copiedFiles").and_then(Value::as_i64).unwrap_or(0),
            job.get("totalFiles").and_then(Value::as_i64).unwrap_or(0)
        ));
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn emit_job(output: &Output, job: &Value, label: &str) -> CliResult<()> {
    if output.json {
        output.print_json(job);
    } else {
        output.info(format!(
            "{label} {}: {} ({}/{} files, {}/{} bytes)",
            expect_string(job, "id")?,
            expect_string(job, "status")?,
            job.get("copiedFiles").and_then(Value::as_i64).unwrap_or(0),
            job.get("totalFiles").and_then(Value::as_i64).unwrap_or(0),
            job.get("copiedBytes").and_then(Value::as_i64).unwrap_or(0),
            job.get("totalBytes").and_then(Value::as_i64).unwrap_or(0),
        ));
    }
    Ok(())
}

async fn cmd_copy_job(client: &ApiClient, output: &Output, job_id: Uuid) -> CliResult<()> {
    let job = client
        .get_json(&format!("/api/v1/copy-jobs/{job_id}"))
        .await?;
    emit_job(output, &job, "copy job")
}

async fn cmd_copy_cancel(
    client: &ApiClient,
    output: &Output,
    job_id: Uuid,
    dry_run: bool,
) -> CliResult<()> {
    if dry_run {
        let value = json!({"dryRun": true, "action": "copy-cancel", "jobId": job_id});
        output.emit_value(
            &value,
            Some(format!("dry-run: would cancel copy job {job_id}")),
        );
        return Ok(());
    }
    let job = client
        .post_empty(&format!("/api/v1/copy-jobs/{job_id}/cancel"))
        .await?;
    emit_job(output, &job, "copy job")
}

// ---------------------------------------------------------------------------
// Upload / download / versions
// ---------------------------------------------------------------------------

fn looks_like_local_path(value: &str) -> bool {
    let windows_drive = value.len() >= 3
        && value.as_bytes()[1] == b':'
        && (value.as_bytes()[2] == b'/' || value.as_bytes()[2] == b'\\');
    value.starts_with('/')
        || value.starts_with('\\')
        || value.starts_with("./")
        || value.starts_with("../")
        || value.starts_with("~/")
        || value.starts_with(".\\")
        || value.starts_with("..\\")
        || windows_drive
}

/// Split positional upload arguments into local paths and an optional trailing
/// remote destination. The trailing form is only used when an explicit
/// destination flag is absent and the last argument does not exist locally.
pub(crate) fn split_upload_positionals(
    positionals: &[String],
    explicit_destination: bool,
) -> CliResult<(Vec<String>, Option<String>)> {
    if positionals.is_empty() {
        return Ok((Vec::new(), None));
    }
    if explicit_destination || positionals.len() == 1 {
        return Ok((positionals.to_vec(), None));
    }
    let last = positionals.last().expect("positionals is non-empty");
    if Path::new(last).exists() || looks_like_local_path(last) {
        return Ok((positionals.to_vec(), None));
    }
    let local = &positionals[..positionals.len() - 1];
    if !local.iter().all(|value| Path::new(value).exists()) {
        return Ok((positionals.to_vec(), None));
    }
    // Avoid mistaking a missing local filename for a remote destination.
    if !last.contains(':')
        && !last.contains('/')
        && !last.contains('\\')
        && Path::new(last).extension().is_some()
    {
        return Ok((positionals.to_vec(), None));
    }
    Ok((local.to_vec(), Some(last.clone())))
}

fn parse_upload_destination(
    to: Option<&str>,
    space: Option<&str>,
) -> CliResult<(Option<String>, Option<String>)> {
    let space = space
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let Some(to) = to else {
        return Ok((space, None));
    };
    let trimmed = to.trim();
    if trimmed.is_empty() {
        return Err(CliError::usage("--to must not be empty"));
    }
    let (space_prefix, path) = split_remote_target(trimmed);
    if let Some(space_ref) = space_prefix {
        if let Some(explicit_space) = space.as_deref()
            && explicit_space != space_ref
        {
            return Err(CliError::usage(
                "--space conflicts with the space prefix in --to",
            ));
        }
        Ok((Some(space_ref.to_owned()), Some(path.to_owned())))
    } else {
        Ok((space, Some(trimmed.to_owned())))
    }
}

#[allow(clippy::too_many_arguments)]
async fn cmd_upload(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    local_args: &[String],
    to: Option<&str>,
    space_ref: Option<&str>,
    parent: Option<Uuid>,
    name: Option<String>,
    content_type: Option<String>,
    resume: Option<Uuid>,
    target_file: Option<&str>,
    mode: UploadModeArg,
    transfers: usize,
    dry_run: bool,
) -> CliResult<()> {
    let (local_strings, positional_dest) =
        split_upload_positionals(local_args, to.is_some() || parent.is_some())?;
    if local_strings.is_empty() {
        return Err(CliError::usage(
            "at least one local file or directory is required; usage: upload <local...> [--to <space>:<dir>] or upload <local...> <remote-dir>",
        ));
    }
    let files: Vec<PathBuf> = local_strings.into_iter().map(PathBuf::from).collect();
    for file in &files {
        std::fs::metadata(file).map_err(|error| {
            CliError::local_io(format!(
                "cannot read local path {}: {error}",
                file.display()
            ))
            .with_hint(
                "check the local path; pass the remote destination with --to <space>:<dir> or as the trailing argument",
            )
        })?;
    }
    let effective_to = to.or(positional_dest.as_deref());
    let (space_ref, dest) = parse_upload_destination(effective_to, space_ref)?;
    if parent.is_some() && dest.is_some() {
        return Err(CliError::usage(
            "use either --parent-id or --to/--dest, not both",
        ));
    }
    let space = resolve_default_space(client, config, space_ref.as_deref()).await?;
    if let Some(upload_id) = resume {
        if files.len() != 1 {
            return Err(CliError::usage("--resume supports exactly one local file"));
        }
        let local = &files[0];
        let meta = std::fs::metadata(local).map_err(|error| {
            CliError::local_io(format!("cannot read {}: {error}", local.display()))
        })?;
        if !meta.is_file() {
            return Err(CliError::usage("--resume requires a regular file"));
        }
        if dry_run {
            let value = json!({"dryRun": true, "action": "upload-resume", "uploadId": upload_id, "file": local.display().to_string()});
            output.emit_value(
                &value,
                Some(format!(
                    "dry-run: would resume upload {upload_id} with {}",
                    local.display()
                )),
            );
            return Ok(());
        }
        let params = UploadParams {
            space_id: space.id,
            parent_id: None,
            name: name.clone(),
            content_type,
            target_file_id: None,
            resume: Some(upload_id),
            mode,
            transfers,
        };
        let result = upload_file(client, output, local, &params).await?;
        emit_upload_results(output, &[result])?;
        return Ok(());
    }

    let base_folder_id = if let Some(parent_id) = parent {
        let folder = client
            .get_json(&format!("/api/v1/folders/{parent_id}"))
            .await?;
        if parse_uuid(expect_string(&folder, "spaceId")?, "spaceId")? != space.id {
            return Err(CliError::usage(
                "--parent folder is not in the requested space",
            ));
        }
        Some(parent_id)
    } else if let Some(dest) = dest.as_deref() {
        let target = if dry_run {
            resolve_folder_in_space(client, space.id, dest).await?
        } else {
            resolve_or_create_folder(client, space.id, dest, true).await?
        };
        target.folder_id
    } else {
        None
    };

    let target_file_id = if let Some(target) = target_file {
        if files.len() != 1 {
            return Err(CliError::usage(
                "--target-file requires exactly one local file",
            ));
        }
        let meta = std::fs::metadata(&files[0]).map_err(|error| {
            CliError::local_io(format!("cannot read {}: {error}", files[0].display()))
        })?;
        if !meta.is_file() {
            return Err(CliError::usage(
                "--target-file cannot be combined with a directory",
            ));
        }
        let node = resolve_typed_node(client, config, target, NodeTypeArg::File).await?;
        Some(node.id)
    } else {
        None
    };

    if name.is_some() && (files.len() > 1 || files.iter().any(|path| path.is_dir())) {
        return Err(CliError::usage(
            "--name is only valid for a single file upload",
        ));
    }

    type UploadSpec = (PathBuf, Option<String>, Option<Uuid>, Option<Uuid>);
    let mut dry_plan: Vec<(String, String)> = Vec::new();
    let mut specs: Vec<UploadSpec> = Vec::new();
    for local in &files {
        let meta = std::fs::metadata(local).map_err(|error| {
            CliError::local_io(format!("cannot read {}: {error}", local.display()))
        })?;
        if meta.is_file() {
            let file_name = name.clone().or_else(|| {
                local
                    .file_name()
                    .and_then(|value| value.to_str())
                    .map(str::to_owned)
            });
            if dry_run {
                let remote = match dest.as_deref() {
                    Some(dest) => format!(
                        "{}/{}",
                        dest.trim_matches('/'),
                        file_name.clone().unwrap_or_else(|| "?".to_owned())
                    ),
                    None => file_name.clone().unwrap_or_else(|| "?".to_owned()),
                };
                dry_plan.push((
                    local.display().to_string(),
                    remote.trim_start_matches('/').to_owned(),
                ));
            } else {
                specs.push((local.clone(), file_name, base_folder_id, target_file_id));
            }
        } else if meta.is_dir() {
            if target_file_id.is_some() {
                return Err(CliError::usage("--target-file cannot upload a directory"));
            }
            let root_name = local
                .file_name()
                .and_then(|value| value.to_str())
                .ok_or_else(|| {
                    CliError::usage(format!("invalid directory name: {}", local.display()))
                })?
                .to_owned();
            let members = collect_local_files(local)?;
            if dry_run {
                for (_, relative) in members {
                    let remote = format!("{root_name}/{relative}");
                    let remote = match dest.as_deref() {
                        Some(dest) => format!("{}/{}", dest.trim_matches('/'), remote),
                        None => remote,
                    };
                    dry_plan.push((
                        "(dir file)".to_owned(),
                        remote.trim_start_matches('/').to_owned(),
                    ));
                }
                continue;
            }
            let root_id = ensure_child_folder(client, space.id, base_folder_id, &root_name).await?;
            for (local_file, relative) in members {
                let parent_rel = relative
                    .rsplit_once('/')
                    .map(|(parent, _)| parent.to_owned())
                    .unwrap_or_default();
                let mut current = root_id;
                if !parent_rel.is_empty() {
                    for segment in parent_rel.split('/') {
                        current =
                            ensure_child_folder(client, space.id, Some(current), segment).await?;
                    }
                }
                let file_name = local_file
                    .file_name()
                    .and_then(|value| value.to_str())
                    .map(str::to_owned);
                specs.push((local_file, file_name, Some(current), None));
            }
        } else {
            return Err(CliError::usage(format!(
                "{} is neither a regular file nor a directory",
                local.display()
            )));
        }
    }

    if dry_run {
        let value = json!({
            "dryRun": true,
            "action": "upload",
            "spaceId": space.id,
            "mode": format!("{mode:?}").to_lowercase(),
            "items": dry_plan.iter().map(|(local, remote)| json!({"local": local, "remote": remote})).collect::<Vec<_>>(),
        });
        if output.json {
            output.print_json(&value);
        } else {
            for (_, remote) in &dry_plan {
                output.line(format!("upload {remote}"));
            }
        }
        return Ok(());
    }

    if specs.is_empty() {
        return Ok(());
    }
    let spec_count = specs.len();
    let semaphore = Arc::new(Semaphore::new(transfers.clamp(1, 16)));
    let mut tasks = JoinSet::new();
    for (local, file_name, parent_id, target_file_id) in specs {
        let permit = semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| CliError::general("upload semaphore closed"))?;
        let client = client.clone();
        let output = *output;
        let content_type = content_type.clone();
        tasks.spawn(async move {
            let _permit = permit;
            let params = UploadParams {
                space_id: space.id,
                parent_id,
                name: file_name,
                content_type,
                target_file_id,
                resume: None,
                mode,
                transfers: if spec_count == 1 {
                    transfers.clamp(1, 16)
                } else {
                    1
                },
            };
            upload_file(&client, &output, &local, &params).await
        });
    }
    let mut results = Vec::new();
    let mut first_error: Option<CliError> = None;
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(Ok(result)) => results.push(result),
            Ok(Err(error)) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
                tasks.abort_all();
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(CliError::general(format!("upload worker failed: {error}")));
                }
                tasks.abort_all();
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    emit_upload_results(output, &results)
}

fn emit_upload_results(
    output: &Output,
    results: &[crate::transfer::UploadResult],
) -> CliResult<()> {
    if output.json {
        let values: Vec<Value> = results
            .iter()
            .map(|result| {
                json!({
                    "file": result.file,
                    "fileId": result.file_id,
                    "name": result.name,
                    "sizeBytes": result.size_bytes,
                    "uploadId": result.upload_id,
                    "mode": result.mode,
                    "strategy": result.strategy,
                    "resumed": result.resumed,
                })
            })
            .collect();
        output.print_json(&Value::Array(values));
    } else if output.detail {
        let rows: Vec<Vec<String>> = results
            .iter()
            .map(|result| {
                vec![
                    result.name.clone(),
                    result.file_id.to_string(),
                    result.size_bytes.to_string(),
                    result.mode.clone(),
                    result.strategy.clone(),
                    result.resumed.to_string(),
                ]
            })
            .collect();
        output.table(
            &["NAME", "FILE_ID", "SIZE", "MODE", "STRATEGY", "RESUMED"],
            &rows,
        );
    } else {
        for result in results {
            output.line(format!("uploaded {}", result.name));
        }
    }
    Ok(())
}

fn safe_local_join(base: &Path, relative: &str) -> CliResult<PathBuf> {
    let mut path = base.to_path_buf();
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." || segment.contains('\\') {
            return Err(CliError::verify(format!("unsafe remote path: {relative}")));
        }
        path.push(segment);
    }
    Ok(path)
}

struct DownloadPlan {
    destination: PathBuf,
    directories: Vec<PathBuf>,
}

fn local_names_equal(left: &str, right: &str) -> bool {
    if cfg!(windows) {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

fn download_output_ends_with_directory_marker(path: &Path) -> bool {
    let raw = path.as_os_str().to_string_lossy();
    raw == "."
        || raw == ".."
        || raw.ends_with('/')
        || raw.ends_with('\\')
        || raw.ends_with("/.")
        || raw.ends_with("\\.")
}

fn normalize_local_directory_input(path: &Path) -> PathBuf {
    let raw = path.as_os_str().to_string_lossy();
    let mut value = raw.as_ref();
    while value.len() > 1 && (value.ends_with("/.") || value.ends_with("\\.")) {
        value = &value[..value.len() - 2];
    }
    let trimmed = value.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed.ends_with(':') {
        return path.to_path_buf();
    }
    PathBuf::from(trimmed)
}

fn download_plan(
    out_path: &Path,
    output_file: Option<&Path>,
    source_name: &str,
    source_is_folder: bool,
) -> CliResult<DownloadPlan> {
    if let Some(exact_file) = output_file {
        if source_is_folder {
            return Err(CliError::usage(
                "--output-file is only valid for single-file downloads",
            ));
        }
        if exact_file.is_dir() {
            return Err(CliError::usage(
                "--output-file must be a file path, not an existing directory",
            ));
        }
        let directories = exact_file
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| vec![parent.to_path_buf()])
            .unwrap_or_default();
        return Ok(DownloadPlan {
            destination: exact_file.to_path_buf(),
            directories,
        });
    }
    let force_directory = download_output_ends_with_directory_marker(out_path) || out_path.is_dir();
    let clean_out = normalize_local_directory_input(out_path);
    let final_name = clean_out.file_name().and_then(|value| value.to_str());
    let exact_same_name =
        !force_directory && final_name.is_some_and(|name| local_names_equal(name, source_name));
    if exact_same_name {
        let directories = if source_is_folder {
            vec![clean_out.clone()]
        } else {
            clean_out
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| vec![parent.to_path_buf()])
                .unwrap_or_default()
        };
        return Ok(DownloadPlan {
            destination: clean_out,
            directories,
        });
    }
    let destination = clean_out.join(source_name);
    let mut directories = Vec::new();
    if !clean_out.as_os_str().is_empty() && clean_out != Path::new(".") {
        directories.push(clean_out);
    }
    if source_is_folder {
        directories.push(destination.clone());
    }
    Ok(DownloadPlan {
        destination,
        directories,
    })
}

async fn ensure_local_directory(
    path: &Path,
    created: &mut Vec<String>,
    output: &Output,
) -> CliResult<()> {
    if path.as_os_str().is_empty() || path == Path::new(".") {
        return Ok(());
    }
    if path.exists() {
        if path.is_dir() {
            return Ok(());
        }
        return Err(CliError::local_io(format!(
            "local path exists and is not a directory: {}",
            path.display()
        )));
    }
    tokio::fs::create_dir_all(path).await?;
    let display = path.display().to_string();
    created.push(display.clone());
    output.info(format!("created local directory {display}"));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn cmd_download(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
    out_path: &Path,
    output_file: Option<&Path>,
    resume: bool,
    transfers: usize,
    dry_run: bool,
) -> CliResult<()> {
    let node = resolve_node_any(client, config, target).await?;
    match node.kind {
        NodeKind::File => {
            let plan = download_plan(out_path, output_file, &node.name, false)?;
            let destination = plan.destination;
            if dry_run {
                let planned_directories: Vec<String> = plan
                    .directories
                    .iter()
                    .filter(|path| !path.exists())
                    .map(|path| path.display().to_string())
                    .collect();
                let value = json!({
                    "dryRun": true,
                    "action": "download",
                    "fileId": node.id,
                    "output": destination.display().to_string(),
                    "sizeBytes": node.size_bytes,
                    "createDirectories": planned_directories,
                });
                output.emit_value(
                    &value,
                    Some(format!(
                        "dry-run: would download {} to {}",
                        node.id,
                        destination.display()
                    )),
                );
                return Ok(());
            }
            let mut created_directories = Vec::new();
            for directory in &plan.directories {
                ensure_local_directory(directory, &mut created_directories, output).await?;
            }
            let outcome = client
                .download_to_path(
                    &format!("/api/v1/files/{}/content", node.id),
                    &destination,
                    resume,
                    node.size_bytes.map(|size| size.max(0) as u64),
                    &node.name,
                )
                .await?;
            let value = json!({
                "fileId": node.id,
                "name": node.name,
                "output": destination.display().to_string(),
                "writtenBytes": outcome.written_bytes,
                "totalBytes": outcome.total_bytes,
                "resumedFrom": outcome.resumed_from,
                "createdDirectories": created_directories,
            });
            if output.json {
                output.print_json(&value);
            } else if output.detail {
                output.info(format!(
                    "downloaded {} ({} bytes{}) -> {}",
                    node.name,
                    outcome.total_bytes,
                    if outcome.resumed_from > 0 {
                        format!(", resumed from {}", outcome.resumed_from)
                    } else {
                        String::new()
                    },
                    destination.display()
                ));
            } else {
                output.info(format!(
                    "downloaded {} -> {}",
                    node.name,
                    destination.display()
                ));
            }
            Ok(())
        }
        NodeKind::Folder => {
            let tree = list_tree_entries(client, node.space_id, Some(node.id)).await?;
            let plan = download_plan(out_path, output_file, &node.name, true)?;
            let folder_root = plan.destination;
            if dry_run {
                let files: Vec<Value> = tree
                    .iter()
                    .filter(|item| item.get("kind").and_then(Value::as_str) == Some("file"))
                    .map(|item| {
                        json!({
                            "path": item.get("path"),
                            "output": safe_local_join(&folder_root, item.get("path").and_then(Value::as_str).unwrap_or_default()).map(|path| path.display().to_string()).unwrap_or_default(),
                        })
                    })
                    .collect();
                let planned_directories: Vec<String> = plan
                    .directories
                    .iter()
                    .filter(|path| !path.exists())
                    .map(|path| path.display().to_string())
                    .collect();
                let value = json!({"dryRun": true, "action": "download-folder", "folderId": node.id, "folderName": node.name, "output": folder_root.display().to_string(), "files": files, "createDirectories": planned_directories});
                output.emit_value(
                    &value,
                    Some(format!(
                        "dry-run: would download folder '{}' to {}",
                        node.name,
                        folder_root.display()
                    )),
                );
                return Ok(());
            }
            let mut created_directories = Vec::new();
            for directory in &plan.directories {
                ensure_local_directory(directory, &mut created_directories, output).await?;
            }
            let mut file_tasks = Vec::new();
            for item in &tree {
                let rel = item
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CliError::general("tree item missing path"))?;
                let entry = item
                    .get("entry")
                    .ok_or_else(|| CliError::general("tree item missing entry"))?;
                let destination = safe_local_join(&folder_root, rel)?;
                if item.get("kind").and_then(Value::as_str) == Some("folder") {
                    tokio::fs::create_dir_all(&destination).await?;
                    continue;
                }
                if let Some(parent) = destination.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                let file_id = parse_uuid(expect_string(entry, "id")?, "file id")?;
                let expected = entry
                    .get("sizeBytes")
                    .and_then(Value::as_i64)
                    .map(|size| size.max(0) as u64);
                file_tasks.push((rel.to_owned(), file_id, destination, expected));
            }
            let semaphore = Arc::new(Semaphore::new(transfers.clamp(1, 16)));
            let mut tasks = JoinSet::new();
            for (rel, file_id, destination, expected) in file_tasks {
                let permit = semaphore
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|_| CliError::general("download semaphore closed"))?;
                let client = client.clone();
                tasks.spawn(async move {
                    let _permit = permit;
                    let outcome = client
                        .download_to_path(
                            &format!("/api/v1/files/{file_id}/content"),
                            &destination,
                            resume,
                            expected,
                            &rel,
                        )
                        .await?;
                    Ok::<Value, CliError>(json!({
                        "path": rel,
                        "fileId": file_id,
                        "output": destination.display().to_string(),
                        "writtenBytes": outcome.written_bytes,
                        "totalBytes": outcome.total_bytes,
                    }))
                });
            }
            let mut downloaded = Vec::new();
            let mut first_error: Option<CliError> = None;
            while let Some(result) = tasks.join_next().await {
                match result {
                    Ok(Ok(value)) => downloaded.push(value),
                    Ok(Err(error)) => {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                        tasks.abort_all();
                    }
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(CliError::general(format!(
                                "download worker failed: {error}"
                            )));
                        }
                        tasks.abort_all();
                    }
                }
            }
            if let Some(error) = first_error {
                return Err(error);
            }
            downloaded.sort_by(|a, b| {
                a.get("path")
                    .and_then(Value::as_str)
                    .cmp(&b.get("path").and_then(Value::as_str))
            });
            let value = json!({
                "folderId": node.id,
                "folderName": node.name,
                "output": folder_root.display().to_string(),
                "downloaded": downloaded,
                "downloadedCount": downloaded.len(),
                "empty": downloaded.is_empty(),
                "createdDirectories": created_directories,
            });
            if output.json {
                output.print_json(&value);
            } else if downloaded.is_empty() {
                output.info(format!(
                    "folder '{}' is empty; created {}",
                    node.name,
                    folder_root.display()
                ));
            } else if output.detail {
                output.info(format!(
                    "downloaded {} file(s) from '{}' -> {}",
                    downloaded.len(),
                    node.name,
                    folder_root.display()
                ));
                let rows: Vec<Vec<String>> = downloaded
                    .iter()
                    .map(|item| {
                        vec![
                            item.get("path")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("fileId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("totalBytes")
                                .map(Value::to_string)
                                .unwrap_or_default(),
                            item.get("output")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(&["PATH", "FILE_ID", "BYTES", "OUTPUT"], &rows);
            } else {
                output.info(format!(
                    "downloaded {} file(s) from '{}' -> {}",
                    downloaded.len(),
                    node.name,
                    folder_root.display()
                ));
            }
            Ok(())
        }
    }
}

async fn resolve_version_id(client: &ApiClient, file_id: Uuid, version: &str) -> CliResult<Uuid> {
    if let Ok(id) = Uuid::parse_str(version.trim()) {
        return Ok(id);
    }
    let number: i32 = version.trim().parse().map_err(|_| {
        CliError::usage(format!(
            "version must be a version UUID or number: {version}"
        ))
    })?;
    let versions = client
        .get_json(&format!(
            "/api/v1/files/{file_id}/versions?limit=200&offset=0"
        ))
        .await?;
    versions
        .as_array()
        .into_iter()
        .flatten()
        .find(|version| version.get("versionNo").and_then(Value::as_i64) == Some(i64::from(number)))
        .and_then(|version| version.get("id").and_then(Value::as_str))
        .ok_or_else(|| CliError::not_found(format!("version {number} not found")))
        .and_then(|id| parse_uuid(id, "version id").map_err(CliError::from))
}

#[allow(clippy::too_many_arguments)]
async fn cmd_download_version(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
    version: &str,
    out_path: &Path,
    resume: bool,
    dry_run: bool,
) -> CliResult<()> {
    let node = resolve_typed_node(client, config, target, NodeTypeArg::File).await?;
    let version_id = resolve_version_id(client, node.id, version).await?;
    let version_value = client
        .get_json(&format!(
            "/api/v1/files/{}/versions/{}",
            node.id, version_id
        ))
        .await?;
    let expected = version_value
        .get("sizeBytes")
        .and_then(Value::as_i64)
        .map(|size| size.max(0) as u64);
    if dry_run {
        let value = json!({"dryRun": true, "action": "download-version", "fileId": node.id, "versionId": version_id, "output": out_path.display().to_string()});
        output.emit_value(
            &value,
            Some(format!(
                "dry-run: would download version {version_id} of {} to {}",
                node.id,
                out_path.display()
            )),
        );
        return Ok(());
    }
    let destination = if out_path.is_dir() {
        out_path.join(format!("{}-{}.{}", node.name, version_id, "bin"))
    } else {
        out_path.to_path_buf()
    };
    let outcome = client
        .download_to_path(
            &format!("/api/v1/files/{}/versions/{}/download", node.id, version_id),
            &destination,
            resume,
            expected,
            &node.name,
        )
        .await?;
    let value = json!({
        "fileId": node.id,
        "versionId": version_id,
        "output": destination.display().to_string(),
        "writtenBytes": outcome.written_bytes,
        "totalBytes": outcome.total_bytes,
    });
    if output.json {
        output.print_json(&value);
    } else if output.detail {
        output.info(format!(
            "downloaded {} version {} ({} bytes) -> {}",
            node.name,
            version,
            outcome.total_bytes,
            destination.display()
        ));
    } else {
        output.info(format!(
            "downloaded {} (version {}) -> {}",
            node.name,
            version,
            destination.display()
        ));
    }
    Ok(())
}

async fn cmd_versions(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
) -> CliResult<()> {
    let node = resolve_typed_node(client, config, target, NodeTypeArg::File).await?;
    let versions = client
        .get_json(&format!(
            "/api/v1/files/{}/versions?limit=200&offset=0",
            node.id
        ))
        .await?;
    if output.json {
        output.print_json(&versions);
    } else if output.detail {
        let rows: Vec<Vec<String>> = versions
            .as_array()
            .into_iter()
            .flatten()
            .map(|version| {
                let flags = version_flags(version);
                vec![
                    version
                        .get("versionNo")
                        .map(Value::to_string)
                        .unwrap_or_default(),
                    flags,
                    version
                        .get("sizeBytes")
                        .map(Value::to_string)
                        .unwrap_or_default(),
                    version
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    version
                        .get("createdAt")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    version
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                ]
            })
            .collect();
        output.table(
            &["VERSION", "FLAGS", "SIZE", "SOURCE", "CREATED", "ID"],
            &rows,
        );
    } else {
        for version in versions.as_array().into_iter().flatten() {
            let number = version
                .get("versionNo")
                .map(Value::to_string)
                .unwrap_or_else(|| "-".to_owned());
            let flags = version_flags(version);
            let flags = if flags.is_empty() {
                "-".to_owned()
            } else {
                flags.replace(',', ", ")
            };
            let size = version
                .get("sizeBytes")
                .map(Value::to_string)
                .unwrap_or_else(|| "-".to_owned());
            let created = version
                .get("createdAt")
                .and_then(Value::as_str)
                .unwrap_or("");
            output.line(format!("{number:>4}  {flags:<18}  {size:>10}  {created}"));
        }
    }
    Ok(())
}

fn version_flags(version: &Value) -> String {
    let mut flags = Vec::new();
    if version
        .get("isCurrent")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        flags.push("current");
    }
    if version
        .get("isPinned")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        flags.push("pinned");
    }
    flags.join(",")
}

async fn cmd_restore_version(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
    version: &str,
    dry_run: bool,
) -> CliResult<()> {
    let node = resolve_typed_node(client, config, target, NodeTypeArg::File).await?;
    let version_id = resolve_version_id(client, node.id, version).await?;
    if dry_run {
        let value = json!({"dryRun": true, "action": "restore-version", "fileId": node.id, "versionId": version_id});
        output.emit_value(
            &value,
            Some(format!(
                "dry-run: would restore version {version_id} of {}",
                node.id
            )),
        );
        return Ok(());
    }
    let value = client
        .post_empty(&format!(
            "/api/v1/files/{}/versions/{}/restore",
            node.id, version_id
        ))
        .await?;
    if output.json {
        output.print_json(&value);
    } else {
        output.info(format!(
            "restored version {version_id} as a new current version of {}",
            node.id
        ));
    }
    Ok(())
}

async fn cmd_delete_version(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    target: &str,
    version: &str,
    dry_run: bool,
) -> CliResult<()> {
    let node = resolve_typed_node(client, config, target, NodeTypeArg::File).await?;
    let version_id = resolve_version_id(client, node.id, version).await?;
    if dry_run {
        let value = json!({"dryRun": true, "action": "delete-version", "fileId": node.id, "versionId": version_id});
        output.emit_value(
            &value,
            Some(format!(
                "dry-run: would delete version {version_id} of {}",
                node.id
            )),
        );
        return Ok(());
    }
    client
        .delete_json(&format!(
            "/api/v1/files/{}/versions/{}",
            node.id, version_id
        ))
        .await?;
    output.emit_value(
        &json!({"deleted": true, "fileId": node.id, "versionId": version_id}),
        Some(format!("deleted version {version_id}")),
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Trash / remove / restore
// ---------------------------------------------------------------------------

async fn wait_trash_batch(client: &ApiClient, output: &Output, batch_id: &str) -> CliResult<Value> {
    let mut attempts = 0u32;
    loop {
        attempts += 1;
        if attempts > 1200 {
            return Err(CliError::network("timed out waiting for trash batch"));
        }
        let batch = client
            .get_json(&format!("/api/v1/trash/batches/{batch_id}"))
            .await?;
        let status = batch.get("status").and_then(Value::as_str).unwrap_or("");
        if !matches!(status, "pending" | "running") {
            if status == "succeeded" {
                return Ok(batch);
            }
            let failed = batch.get("failed").and_then(Value::as_i64).unwrap_or(0);
            let error = batch.get("error").and_then(Value::as_str).unwrap_or("");
            return Err(CliError::conflict(format!(
                "trash batch {batch_id} finished with status {status} ({failed} failed) {error}"
            )));
        }
        output.progress(format!(
            "trash batch {batch_id}: {status} {}/{}",
            batch.get("processed").and_then(Value::as_i64).unwrap_or(0),
            batch.get("total").and_then(Value::as_i64).unwrap_or(0)
        ));
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn emit_batch(output: &Output, batch: &Value, label: &str) -> CliResult<()> {
    if output.json {
        output.print_json(batch);
    } else {
        output.info(format!(
            "{label} {}: {} ({}/{} processed, {} failed, {} bytes released)",
            expect_string(batch, "id")?,
            expect_string(batch, "status")?,
            batch.get("processed").and_then(Value::as_i64).unwrap_or(0),
            batch.get("total").and_then(Value::as_i64).unwrap_or(0),
            batch.get("failed").and_then(Value::as_i64).unwrap_or(0),
            batch
                .get("releasedBytes")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        ));
    }
    Ok(())
}

async fn cmd_trash(
    client: &ApiClient,
    output: &Output,
    action: Option<TrashAction>,
    dry_run: bool,
) -> CliResult<()> {
    let action = action.unwrap_or(TrashAction::List);
    match action {
        TrashAction::List => {
            let value = client.get_json("/api/v1/trash").await?;
            if output.json {
                output.print_json(&value);
            } else if output.detail {
                let rows: Vec<Vec<String>> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|item| {
                        vec![
                            item.get("kind")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("nodeId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("spaceId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("sizeBytes")
                                .map(Value::to_string)
                                .unwrap_or_default(),
                            item.get("deletedAt")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("purgeAfter")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(
                    &[
                        "TYPE",
                        "ID",
                        "NAME",
                        "SPACE",
                        "SIZE",
                        "DELETED",
                        "PURGE_AFTER",
                    ],
                    &rows,
                );
            } else {
                for item in value.as_array().into_iter().flatten() {
                    output.line(format!(
                        "{} {} {}",
                        item.get("kind").and_then(Value::as_str).unwrap_or(""),
                        item.get("nodeId").and_then(Value::as_str).unwrap_or(""),
                        item.get("name").and_then(Value::as_str).unwrap_or(""),
                    ));
                }
            }
        }
        TrashAction::Purge {
            node_type,
            ids,
            wait,
        } => {
            if ids.is_empty() {
                return Err(CliError::usage(
                    "trash purge requires at least one entry id",
                ));
            }
            if dry_run {
                let value = json!({"dryRun": true, "action": "trash-purge", "kind": node_type.as_str(), "ids": ids});
                output.emit_value(
                    &value,
                    Some(format!(
                        "dry-run: would purge {} {} item(s)",
                        ids.len(),
                        node_type.as_str()
                    )),
                );
                return Ok(());
            }
            let body = json!({
                "entries": ids.iter().map(|id| json!({"kind": node_type.as_str(), "nodeId": id})).collect::<Vec<_>>()
            });
            let batch = client.post_json("/api/v1/trash/purge", &body).await?;
            let batch = if wait {
                let id = expect_string(&batch, "id")?.to_owned();
                wait_trash_batch(client, output, &id).await?
            } else {
                batch
            };
            emit_batch(output, &batch, "trash purge")?;
        }
        TrashAction::Restore {
            node_type,
            ids,
            wait,
        } => {
            if ids.is_empty() {
                return Err(CliError::usage(
                    "trash restore requires at least one entry id",
                ));
            }
            if dry_run {
                let value = json!({"dryRun": true, "action": "trash-restore", "kind": node_type.as_str(), "ids": ids});
                output.emit_value(
                    &value,
                    Some(format!(
                        "dry-run: would restore {} {} item(s)",
                        ids.len(),
                        node_type.as_str()
                    )),
                );
                return Ok(());
            }
            let body = json!({
                "entries": ids.iter().map(|id| json!({"kind": node_type.as_str(), "nodeId": id})).collect::<Vec<_>>()
            });
            let batch = client.post_json("/api/v1/trash/restore", &body).await?;
            let batch = if wait {
                let id = expect_string(&batch, "id")?.to_owned();
                wait_trash_batch(client, output, &id).await?
            } else {
                batch
            };
            emit_batch(output, &batch, "trash restore")?;
        }
        TrashAction::Clear { wait } => {
            if dry_run {
                let value = json!({"dryRun": true, "action": "trash-clear"});
                output.emit_value(
                    &value,
                    Some("dry-run: would clear the recycle bin".to_owned()),
                );
                return Ok(());
            }
            let batch = client.delete_json("/api/v1/trash").await?;
            let batch = if wait {
                let id = expect_string(&batch, "id")?.to_owned();
                wait_trash_batch(client, output, &id).await?
            } else {
                batch
            };
            emit_batch(output, &batch, "trash clear")?;
        }
        TrashAction::Batch { batch_id } => {
            let batch = client
                .get_json(&format!("/api/v1/trash/batches/{batch_id}"))
                .await?;
            emit_batch(output, &batch, "trash batch")?;
        }
    }
    Ok(())
}

async fn cmd_remove(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    node_type: NodeTypeArg,
    targets: &[String],
    dry_run: bool,
) -> CliResult<()> {
    if targets.is_empty() {
        return Err(CliError::usage("remove requires at least one target"));
    }
    let mut resolved = Vec::new();
    for target in targets {
        let node = resolve_typed_node(client, config, target, node_type).await?;
        resolved.push(node);
    }
    if dry_run {
        let value = json!({
            "dryRun": true,
            "action": "remove",
            "kind": node_type.as_str(),
            "targets": resolved.iter().map(|node| json!({"id": node.id, "name": node.name})).collect::<Vec<_>>(),
        });
        output.emit_value(
            &value,
            Some(format!(
                "dry-run: would move {} item(s) to recycle bin",
                resolved.len()
            )),
        );
        return Ok(());
    }
    let mut results = Vec::new();
    let mut first_error: Option<CliError> = None;
    for node in resolved {
        let path = match node_type {
            NodeTypeArg::File => format!("/api/v1/files/{}", node.id),
            NodeTypeArg::Folder => format!("/api/v1/folders/{}", node.id),
        };
        match client.delete_json(&path).await {
            Ok(_) => results.push(json!({"id": node.id, "name": node.name, "status": "trashed"})),
            Err(error) => {
                results.push(json!({"id": node.id, "name": node.name, "status": "failed", "error": error.message}));
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    if output.json {
        output.print_json(&Value::Array(results.clone()));
    } else {
        for result in &results {
            output.info(format!(
                "{} {} {}",
                result["status"].as_str().unwrap_or(""),
                node_type.as_str(),
                result["name"].as_str().unwrap_or("")
            ));
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(())
}

async fn cmd_restore_single(
    client: &ApiClient,
    output: &Output,
    node_type: NodeTypeArg,
    id: Uuid,
    dry_run: bool,
) -> CliResult<()> {
    if dry_run {
        let value =
            json!({"dryRun": true, "action": "restore", "kind": node_type.as_str(), "nodeId": id});
        output.emit_value(
            &value,
            Some(format!(
                "dry-run: would restore {} {id}",
                node_type.as_str()
            )),
        );
        return Ok(());
    }
    let value = client
        .post_empty(&format!("/api/v1/trash/{id}/restore"))
        .await?;
    if output.json {
        output.print_json(&value);
    } else {
        output.info(format!("restored {} {id}", node_type.as_str()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Shares / search / activity / file requests / directory / members
// ---------------------------------------------------------------------------

async fn cmd_share(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    action: ShareAction,
    dry_run: bool,
) -> CliResult<()> {
    match action {
        ShareAction::Create {
            node_type,
            target,
            expires,
            password,
            max_views,
            max_downloads,
            pinned_version,
        } => {
            let node = resolve_typed_node(client, config, &target, node_type).await?;
            let pinned_version_id = match pinned_version {
                Some(version) => {
                    if node_type != NodeTypeArg::File {
                        return Err(CliError::usage(
                            "--pinned-version is only valid for file shares",
                        ));
                    }
                    Some(resolve_version_id(client, node.id, &version).await?)
                }
                None => None,
            };
            if dry_run {
                let value = json!({
                    "dryRun": true, "action": "share-create", "kind": node_type.as_str(),
                    "nodeId": node.id, "expiresAt": expires, "passwordProtected": password.is_some(),
                    "maxViews": max_views, "maxDownloads": max_downloads,
                    "pinnedVersionId": pinned_version_id,
                });
                output.emit_value(
                    &value,
                    Some(format!(
                        "dry-run: would create share link for {} {}",
                        node_type.as_str(),
                        node.id
                    )),
                );
                return Ok(());
            }
            let body = json!({
                "expiresAt": expires,
                "password": password,
                "maxViews": max_views,
                "maxDownloads": max_downloads,
                "pinnedVersionId": pinned_version_id,
            });
            let created = client
                .post_json(&format!("/api/v1/nodes/{}/share-links", node.id), &body)
                .await?;
            let token = expect_string(&created, "token")?.to_owned();
            if output.json {
                output.print_json(&created);
            } else {
                output.info(format!("share token (shown once): {token}"));
                output.info(format!("public page: /s/{token}"));
                output.info(format!(
                    "download: {}/api/v1/public/shares/{token}/download",
                    client.base_url()
                ));
                if let Some(link) = created.get("link") {
                    if link
                        .get("passwordProtected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        output.note("this share is password protected");
                    }
                    if let Some(pinned) = link.get("pinnedVersionId").and_then(Value::as_str) {
                        output.info(format!("pinned version: {pinned}"));
                    }
                }
            }
        }
        ShareAction::List { node_type, target } => {
            let node = resolve_typed_node(client, config, &target, node_type).await?;
            let links = client
                .get_json(&format!("/api/v1/nodes/{}/share-links", node.id))
                .await?;
            if output.json {
                output.print_json(&links);
            } else if output.detail {
                let rows: Vec<Vec<String>> = links
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|link| {
                        vec![
                            link.get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            link.get("tokenPrefix")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            if link
                                .get("passwordProtected")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                            {
                                "password".to_owned()
                            } else {
                                "no-password".to_owned()
                            },
                            format!(
                                "{}/{}",
                                link.get("viewCount").and_then(Value::as_i64).unwrap_or(0),
                                link.get("maxViews")
                                    .map(Value::to_string)
                                    .unwrap_or_else(|| "∞".to_owned())
                            ),
                            format!(
                                "{}/{}",
                                link.get("downloadCount")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0),
                                link.get("maxDownloads")
                                    .map(Value::to_string)
                                    .unwrap_or_else(|| "∞".to_owned())
                            ),
                            link.get("expiresAt")
                                .and_then(Value::as_str)
                                .unwrap_or("never")
                                .to_owned(),
                            link.get("lastAccessedAt")
                                .and_then(Value::as_str)
                                .unwrap_or("never")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(
                    &[
                        "ID",
                        "PREFIX",
                        "PROTECTION",
                        "VIEWS",
                        "DOWNLOADS",
                        "EXPIRES",
                        "LAST_ACCESSED",
                    ],
                    &rows,
                );
            } else {
                for link in links.as_array().into_iter().flatten() {
                    output.line(format!(
                        "{} {} views {}/{} downloads {}/{} expires {}",
                        link.get("id").and_then(Value::as_str).unwrap_or(""),
                        link.get("tokenPrefix")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                        link.get("viewCount").and_then(Value::as_i64).unwrap_or(0),
                        link.get("maxViews")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "∞".to_owned()),
                        link.get("downloadCount")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                        link.get("maxDownloads")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "∞".to_owned()),
                        link.get("expiresAt")
                            .and_then(Value::as_str)
                            .unwrap_or("never"),
                    ));
                }
            }
        }
        ShareAction::Revoke { link_id } => {
            if dry_run {
                let value = json!({"dryRun": true, "action": "share-revoke", "linkId": link_id});
                output.emit_value(
                    &value,
                    Some(format!("dry-run: would revoke share link {link_id}")),
                );
                return Ok(());
            }
            client
                .delete_json(&format!("/api/v1/share-links/{link_id}"))
                .await?;
            output.emit_value(
                &json!({"revoked": true, "id": link_id}),
                Some(format!("revoked share link {link_id}")),
            );
        }
        ShareAction::Stats { limit, offset } => {
            let path = format!(
                "/api/v1/shares/public-links{}",
                query_string(&[
                    ("limit", limit.unwrap_or(50).to_string()),
                    ("offset", offset.unwrap_or(0).to_string()),
                ])
            );
            let links = client.get_json(&path).await?;
            if output.json {
                output.print_json(&links);
            } else if output.detail {
                let rows: Vec<Vec<String>> = links
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|link| {
                        vec![
                            link.get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            link.get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            link.get("tokenPrefix")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            if link
                                .get("passwordProtected")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                            {
                                "password".to_owned()
                            } else {
                                "no-password".to_owned()
                            },
                            format!(
                                "{}/{}",
                                link.get("viewCount").and_then(Value::as_i64).unwrap_or(0),
                                link.get("maxViews")
                                    .map(Value::to_string)
                                    .unwrap_or_else(|| "∞".to_owned())
                            ),
                            format!(
                                "{}/{}",
                                link.get("downloadCount")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0),
                                link.get("maxDownloads")
                                    .map(Value::to_string)
                                    .unwrap_or_else(|| "∞".to_owned())
                            ),
                            link.get("pinnedVersionNo")
                                .map(Value::to_string)
                                .unwrap_or_default(),
                            link.get("lastAccessedAt")
                                .and_then(Value::as_str)
                                .unwrap_or("never")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(
                    &[
                        "ID",
                        "NAME",
                        "PREFIX",
                        "PROTECTION",
                        "VIEWS",
                        "DOWNLOADS",
                        "PINNED",
                        "LAST_ACCESSED",
                    ],
                    &rows,
                );
            } else {
                for link in links.as_array().into_iter().flatten() {
                    output.line(format!(
                        "{} {} views {}/{} downloads {}/{}",
                        link.get("id").and_then(Value::as_str).unwrap_or(""),
                        link.get("name").and_then(Value::as_str).unwrap_or(""),
                        link.get("viewCount").and_then(Value::as_i64).unwrap_or(0),
                        link.get("maxViews")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "∞".to_owned()),
                        link.get("downloadCount")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                        link.get("maxDownloads")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "∞".to_owned()),
                    ));
                }
            }
        }
        ShareAction::Unlock { token, password } => {
            let value = client
                .post_json(
                    &format!(
                        "/api/v1/public/shares/{}/unlock",
                        encode_path_segment(&token)
                    ),
                    &json!({ "password": password }),
                )
                .await?;
            if output.json {
                output.print_json(&value);
            } else {
                output.key_values(&[
                    (
                        "accessToken",
                        value
                            .get("accessToken")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                    ),
                    (
                        "expiresAt",
                        value
                            .get("expiresAt")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                    ),
                ]);
            }
        }
    }
    Ok(())
}

struct SearchOptions {
    space: Option<String>,
    kind: Option<String>,
    owner: Option<Uuid>,
    updated_after: Option<String>,
    updated_before: Option<String>,
    min_size: Option<i64>,
    max_size: Option<i64>,
    scope: Option<String>,
    tag_ids: Option<String>,
    favorite: Option<bool>,
    has_comments: Option<bool>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn cmd_search(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    query: &str,
    options: SearchOptions,
) -> CliResult<()> {
    let space_id = match options.space.as_deref() {
        Some(space) => Some(resolve_default_space(client, config, Some(space)).await?.id),
        None => None,
    };
    let mut params = vec![("q", query.to_owned())];
    let mut push_opt = |key: &'static str, value: Option<String>| {
        if let Some(value) = value {
            params.push((key, value));
        }
    };
    push_opt("spaceId", space_id.map(|id| id.to_string()));
    push_opt("kind", options.kind);
    push_opt("ownerId", options.owner.map(|id| id.to_string()));
    push_opt("updatedAfter", options.updated_after);
    push_opt("updatedBefore", options.updated_before);
    push_opt("minSize", options.min_size.map(|v| v.to_string()));
    push_opt("maxSize", options.max_size.map(|v| v.to_string()));
    push_opt("scope", options.scope);
    push_opt("tagIds", options.tag_ids);
    push_opt("favorite", options.favorite.map(|v| v.to_string()));
    push_opt("hasComments", options.has_comments.map(|v| v.to_string()));
    push_opt("limit", options.limit.map(|v| v.to_string()));
    push_opt("offset", options.offset.map(|v| v.to_string()));
    let value = client
        .get_json(&format!("/api/v1/search{}", query_string(&params)))
        .await?;
    if output.json {
        output.print_json(&value);
    } else if output.detail {
        let rows: Vec<Vec<String>> = value
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|item| {
                vec![
                    item.get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    item.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    item.get("sizeBytes")
                        .map(Value::to_string)
                        .unwrap_or_default(),
                    item.get("updatedAt")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    item.get("spaceId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    item.get("parentId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    item.get("nodeId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    joined_strings(item, "matchedFields", ","),
                    joined_tag_names(item, "tags", ","),
                    bool_label(item, "favorite"),
                    item.get("commentCount")
                        .map(Value::to_string)
                        .unwrap_or_default(),
                    single_line(
                        item.get("commentSnippet")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                        80,
                    ),
                ]
            })
            .collect();
        emit_table_or_empty(
            output,
            &[
                "TYPE", "NAME", "SIZE", "UPDATED", "SPACE", "PARENT", "ID", "MATCHED", "TAGS",
                "FAVORITE", "COMMENTS", "SNIPPET",
            ],
            &rows,
            "no matching results",
        );
    } else {
        let mut printed = false;
        for item in value
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            printed = true;
            output.line(format!(
                "{} {}",
                item.get("kind").and_then(Value::as_str).unwrap_or(""),
                item.get("name").and_then(Value::as_str).unwrap_or(""),
            ));
        }
        if !printed {
            output.line("no matching results");
        }
    }
    Ok(())
}

async fn cmd_tags(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    action: TagsAction,
) -> CliResult<()> {
    match action {
        TagsAction::ListSpace { space } => {
            let space_id = resolve_default_space(client, config, Some(&space))
                .await?
                .id;
            let value = client
                .get_json(&format!("/api/v1/spaces/{space_id}/tags"))
                .await?;
            emit_tag_list(output, &value, output.detail);
        }
        TagsAction::CreateSpace { space, name, color } => {
            let space_id = resolve_default_space(client, config, Some(&space))
                .await?
                .id;
            let value = client
                .post_json(
                    &format!("/api/v1/spaces/{space_id}/tags"),
                    &json!({ "name": name, "color": color }),
                )
                .await?;
            emit_created_tag(output, &value);
        }
        TagsAction::ListPersonal => {
            let value = client.get_json("/api/v1/tags/personal").await?;
            emit_tag_list(output, &value, output.detail);
        }
        TagsAction::CreatePersonal { name, color } => {
            let value = client
                .post_json(
                    "/api/v1/tags/personal",
                    &json!({ "name": name, "color": color }),
                )
                .await?;
            emit_created_tag(output, &value);
        }
        TagsAction::Update {
            tag_id,
            name,
            color,
        } => {
            let mut body = serde_json::Map::new();
            if let Some(name) = name {
                body.insert("name".to_owned(), Value::String(name));
            }
            if let Some(color) = color {
                body.insert("color".to_owned(), Value::String(color));
            }
            let value = client
                .send_json(
                    Method::PATCH,
                    &format!("/api/v1/tags/{tag_id}"),
                    Some(&Value::Object(body)),
                )
                .await?;
            emit_created_tag(output, &value);
        }
        TagsAction::Delete { tag_id } => {
            client
                .delete_json(&format!("/api/v1/tags/{tag_id}"))
                .await?;
            output.emit_value(
                &json!({ "deleted": true, "tagId": tag_id }),
                Some(format!("deleted tag {tag_id}")),
            );
        }
        TagsAction::GetNode { target } => {
            let node = resolve_node_any(client, config, &target).await?;
            let value = client
                .get_json(&format!("/api/v1/nodes/{}/tags", node.id))
                .await?;
            emit_node_tags(output, &value, output.detail);
        }
        TagsAction::SetNode {
            target,
            space_tags,
            personal_tags,
        } => {
            if space_tags.is_none() && personal_tags.is_none() {
                return Err(CliError::usage(
                    "tags set-node requires --space-tags and/or --personal-tags",
                ));
            }
            let node = resolve_node_any(client, config, &target).await?;
            let mut body = serde_json::Map::new();
            if let Some(ids) = space_tags {
                body.insert(
                    "spaceTagIds".to_owned(),
                    json!(ids.iter().map(|id| id.to_string()).collect::<Vec<_>>()),
                );
            }
            if let Some(ids) = personal_tags {
                body.insert(
                    "personalTagIds".to_owned(),
                    json!(ids.iter().map(|id| id.to_string()).collect::<Vec<_>>()),
                );
            }
            let value = client
                .put_json(
                    &format!("/api/v1/nodes/{}/tags", node.id),
                    &Value::Object(body),
                )
                .await?;
            emit_node_tags(output, &value, output.detail);
        }
    }
    Ok(())
}

fn single_line(value: &str, max_chars: usize) -> String {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        return normalized;
    }
    let mut truncated: String = normalized
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    truncated.push('…');
    truncated
}

fn joined_strings(value: &Value, key: &str, separator: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(separator)
}

fn joined_tag_names(value: &Value, key: &str, separator: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|tag| tag.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join(separator)
}

fn bool_label(value: &Value, key: &str) -> String {
    match value.get(key).and_then(Value::as_bool) {
        Some(true) => "yes".to_owned(),
        Some(false) => "no".to_owned(),
        None => String::new(),
    }
}

fn emit_table_or_empty(
    output: &Output,
    headers: &[&str],
    rows: &[Vec<String>],
    empty_message: &str,
) {
    if rows.is_empty() {
        output.line(empty_message);
    } else {
        output.table(headers, rows);
    }
}

fn emit_tag_list(output: &Output, value: &Value, detail: bool) {
    if output.json {
        output.print_json(value);
        return;
    }
    let rows: Vec<Vec<String>> = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|tag| {
            let mut row = vec![
                tag.get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                tag.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                tag.get("color")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
            ];
            if detail {
                let scope = if tag.get("spaceId").and_then(Value::as_str).is_some() {
                    "space"
                } else {
                    "personal"
                };
                row.push(scope.to_owned());
                row.push(
                    tag.get("spaceId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                );
                row.push(
                    tag.get("ownerUserId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                );
            }
            row
        })
        .collect();
    if detail {
        emit_table_or_empty(
            output,
            &["ID", "NAME", "COLOR", "SCOPE", "SPACE", "OWNER"],
            &rows,
            "no tags",
        );
    } else {
        emit_table_or_empty(output, &["ID", "NAME", "COLOR"], &rows, "no tags");
    }
}

fn emit_created_tag(output: &Output, value: &Value) {
    if output.json {
        output.print_json(value);
        return;
    }
    output.line(format!(
        "{} {}",
        value.get("id").and_then(Value::as_str).unwrap_or(""),
        value.get("name").and_then(Value::as_str).unwrap_or("")
    ));
}

fn emit_node_tags(output: &Output, value: &Value, detail: bool) {
    if output.json {
        output.print_json(value);
        return;
    }
    if detail {
        let rows: Vec<Vec<String>> = ["space", "personal"]
            .iter()
            .flat_map(|group| {
                value
                    .get(*group)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(move |tag| {
                        vec![
                            (*group).to_owned(),
                            tag.get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            tag.get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ]
                    })
            })
            .collect();
        emit_table_or_empty(output, &["GROUP", "NAME", "ID"], &rows, "(no tags)");
        return;
    }
    let names: Vec<&str> = ["space", "personal"]
        .iter()
        .flat_map(|group| {
            value
                .get(*group)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|tag| tag.get("name").and_then(Value::as_str))
        })
        .collect();
    output.line(if names.is_empty() {
        "(no tags)".to_owned()
    } else {
        names
            .iter()
            .map(|name| format!("#{name}"))
            .collect::<Vec<_>>()
            .join(" ")
    });
}

async fn cmd_favorites(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    action: FavoritesAction,
) -> CliResult<()> {
    match action {
        FavoritesAction::List { limit, offset } => {
            let params = vec![
                ("limit", limit.unwrap_or(100).to_string()),
                ("offset", offset.unwrap_or(0).to_string()),
            ];
            let value = client
                .get_json(&format!("/api/v1/favorites{}", query_string(&params)))
                .await?;
            if output.json {
                output.print_json(&value);
            } else {
                let rows: Vec<Vec<String>> = value
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|item| {
                        let mut row = vec![
                            item.get("kind")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("spaceName")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ];
                        if output.detail {
                            row.push(
                                item.get("favoritedAt")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned(),
                            );
                            row.push(
                                item.get("updatedAt")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned(),
                            );
                        }
                        row.push(
                            item.get("nodeId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        );
                        row
                    })
                    .collect();
                if output.detail {
                    emit_table_or_empty(
                        output,
                        &["KIND", "NAME", "SPACE", "FAVORITED", "UPDATED", "ID"],
                        &rows,
                        "no favorites",
                    );
                } else {
                    emit_table_or_empty(
                        output,
                        &["KIND", "NAME", "SPACE", "ID"],
                        &rows,
                        "no favorites",
                    );
                }
            }
        }
        FavoritesAction::Add { target } => {
            let node = resolve_node_any(client, config, &target).await?;
            client
                .send_json(
                    Method::PUT,
                    &format!("/api/v1/nodes/{}/favorite", node.id),
                    None,
                )
                .await?;
            output.emit_value(
                &json!({ "favorite": true, "nodeId": node.id }),
                Some(format!("favorited {}", node.id)),
            );
        }
        FavoritesAction::Remove { target } => {
            let node = resolve_node_any(client, config, &target).await?;
            client
                .delete_json(&format!("/api/v1/nodes/{}/favorite", node.id))
                .await?;
            output.emit_value(
                &json!({ "favorite": false, "nodeId": node.id }),
                Some(format!("unfavorited {}", node.id)),
            );
        }
    }
    Ok(())
}

async fn cmd_comments(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    action: CommentsAction,
) -> CliResult<()> {
    match action {
        CommentsAction::List {
            target,
            limit,
            offset,
        } => {
            let node = resolve_node_any(client, config, &target).await?;
            let params = vec![
                ("limit", limit.unwrap_or(100).to_string()),
                ("offset", offset.unwrap_or(0).to_string()),
            ];
            let value = client
                .get_json(&format!(
                    "/api/v1/nodes/{}/comments{}",
                    node.id,
                    query_string(&params)
                ))
                .await?;
            if output.json {
                output.print_json(&value);
            } else {
                let rows: Vec<Vec<String>> = value
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|comment| {
                        let mut row = vec![
                            comment
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            comment
                                .get("authorName")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            comment
                                .get("createdAt")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ];
                        if output.detail {
                            row.push(
                                comment
                                    .get("editedAt")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned(),
                            );
                            row.push(single_line(
                                comment.get("body").and_then(Value::as_str).unwrap_or(""),
                                240,
                            ));
                        } else {
                            row.push(single_line(
                                comment.get("body").and_then(Value::as_str).unwrap_or(""),
                                80,
                            ));
                        }
                        row
                    })
                    .collect();
                if output.detail {
                    emit_table_or_empty(
                        output,
                        &["ID", "AUTHOR", "CREATED", "EDITED", "BODY"],
                        &rows,
                        "no comments",
                    );
                } else {
                    emit_table_or_empty(
                        output,
                        &["ID", "AUTHOR", "CREATED", "BODY"],
                        &rows,
                        "no comments",
                    );
                }
            }
        }
        CommentsAction::Create { target, body } => {
            let node = resolve_node_any(client, config, &target).await?;
            let value = client
                .post_json(
                    &format!("/api/v1/nodes/{}/comments", node.id),
                    &json!({ "body": body }),
                )
                .await?;
            emit_comment(output, &value);
        }
        CommentsAction::Edit { comment_id, body } => {
            let value = client
                .send_json(
                    Method::PATCH,
                    &format!("/api/v1/comments/{comment_id}"),
                    Some(&json!({ "body": body })),
                )
                .await?;
            emit_comment(output, &value);
        }
        CommentsAction::Delete { comment_id } => {
            client
                .delete_json(&format!("/api/v1/comments/{comment_id}"))
                .await?;
            output.emit_value(
                &json!({ "deleted": true, "commentId": comment_id }),
                Some(format!("deleted comment {comment_id}")),
            );
        }
    }
    Ok(())
}

fn emit_comment(output: &Output, value: &Value) {
    if output.json {
        output.print_json(value);
        return;
    }
    output.line(format!(
        "{} {}: {}",
        value.get("id").and_then(Value::as_str).unwrap_or(""),
        value
            .get("authorName")
            .and_then(Value::as_str)
            .unwrap_or(""),
        single_line(value.get("body").and_then(Value::as_str).unwrap_or(""), 120)
    ));
}

async fn cmd_activity(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    limit: Option<i64>,
    offset: Option<i64>,
    action: Option<String>,
    space: Option<String>,
) -> CliResult<()> {
    let space_id = match space.as_deref() {
        Some(space) => Some(resolve_default_space(client, config, Some(space)).await?.id),
        None => None,
    };
    let mut params = vec![
        ("limit", limit.unwrap_or(100).to_string()),
        ("offset", offset.unwrap_or(0).to_string()),
    ];
    if let Some(action) = action {
        params.push(("action", action));
    }
    if let Some(space_id) = space_id {
        params.push(("spaceId", space_id.to_string()));
    }
    let value = client
        .get_json(&format!("/api/v1/activity{}", query_string(&params)))
        .await?;
    if output.json {
        output.print_json(&value);
    } else if output.detail {
        let rows: Vec<Vec<String>> = value
            .as_array()
            .into_iter()
            .flatten()
            .map(|event| {
                vec![
                    event
                        .get("createdAt")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    event
                        .get("action")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    event
                        .get("actorName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    event
                        .get("targetType")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    event
                        .get("targetId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                ]
            })
            .collect();
        output.table(
            &["TIME", "ACTION", "ACTOR", "TARGET_TYPE", "TARGET_ID"],
            &rows,
        );
    } else {
        for event in value.as_array().into_iter().flatten() {
            output.line(format!(
                "{} {} {}",
                event.get("createdAt").and_then(Value::as_str).unwrap_or(""),
                event.get("action").and_then(Value::as_str).unwrap_or(""),
                event.get("actorName").and_then(Value::as_str).unwrap_or(""),
            ));
        }
    }
    Ok(())
}

async fn cmd_file_requests(
    client: &ApiClient,
    _config: &crate::config::ResolvedConfig,
    output: &Output,
    action: FileRequestsAction,
    dry_run: bool,
) -> CliResult<()> {
    match action {
        FileRequestsAction::List { space } => {
            let space = resolve_space(client, &space).await?;
            let value = client
                .get_json(&format!("/api/v1/spaces/{}/file-requests", space.id))
                .await?;
            if output.json {
                output.print_json(&value);
            } else if output.detail {
                let rows: Vec<Vec<String>> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|item| {
                        vec![
                            item.get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("title")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            item.get("tokenPrefix")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            format!(
                                "{}/{}",
                                item.get("uploadedFiles")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0),
                                item.get("maxFiles").and_then(Value::as_i64).unwrap_or(0)
                            ),
                            format!(
                                "{}/{}",
                                item.get("uploadedBytes")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0),
                                item.get("maxTotalBytes")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0)
                            ),
                            item.get("expiresAt")
                                .and_then(Value::as_str)
                                .unwrap_or("never")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(
                    &["ID", "TITLE", "PREFIX", "FILES", "BYTES", "EXPIRES"],
                    &rows,
                );
            } else {
                for item in value.as_array().into_iter().flatten() {
                    output.line(format!(
                        "{} {} {}/{}",
                        item.get("id").and_then(Value::as_str).unwrap_or(""),
                        item.get("title").and_then(Value::as_str).unwrap_or(""),
                        item.get("uploadedFiles")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                        item.get("maxFiles").and_then(Value::as_i64).unwrap_or(0),
                    ));
                }
            }
        }
        FileRequestsAction::Create {
            space,
            folder,
            title,
            description,
            expires,
            max_files,
            max_total_bytes,
            max_file_bytes,
            allowed_content_types,
        } => {
            let space = resolve_space(client, &space).await?;
            if dry_run {
                let value = json!({"dryRun": true, "action": "file-request-create", "spaceId": space.id, "folderId": folder, "title": title});
                output.emit_value(
                    &value,
                    Some(format!("dry-run: would create file request '{title}'")),
                );
                return Ok(());
            }
            let body = json!({
                "folderId": folder,
                "title": title,
                "description": description,
                "expiresAt": expires,
                "maxFiles": max_files,
                "maxTotalBytes": max_total_bytes,
                "maxFileBytes": max_file_bytes,
                "allowedContentTypes": allowed_content_types,
            });
            let created = client
                .post_json(&format!("/api/v1/spaces/{}/file-requests", space.id), &body)
                .await?;
            if output.json {
                output.print_json(&created);
            } else {
                let request_id = created
                    .get("request")
                    .and_then(|request| request.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                output.info(format!("file request created: {request_id}"));
                output.info(format!(
                    "public path: {}",
                    created.get("path").and_then(Value::as_str).unwrap_or("")
                ));
                output.info(format!(
                    "token (shown once): {}",
                    created.get("token").and_then(Value::as_str).unwrap_or("")
                ));
            }
        }
        FileRequestsAction::Get { request_id } => {
            let value = client
                .get_json(&format!("/api/v1/file-requests/{request_id}"))
                .await?;
            if output.json {
                output.print_json(&value);
            } else {
                output.info(format!(
                    "file request {request_id}: {} ({})",
                    value.get("title").and_then(Value::as_str).unwrap_or(""),
                    value
                        .get("tokenPrefix")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                ));
            }
        }
        FileRequestsAction::Revoke { request_id } => {
            if dry_run {
                let value = json!({"dryRun": true, "action": "file-request-revoke", "requestId": request_id});
                output.emit_value(
                    &value,
                    Some(format!("dry-run: would revoke file request {request_id}")),
                );
                return Ok(());
            }
            client
                .delete_json(&format!("/api/v1/file-requests/{request_id}"))
                .await?;
            output.emit_value(
                &json!({"revoked": true, "requestId": request_id}),
                Some(format!("revoked file request {request_id}")),
            );
        }
    }
    Ok(())
}

async fn cmd_directory(
    client: &ApiClient,
    output: &Output,
    action: DirectoryAction,
) -> CliResult<()> {
    match action {
        DirectoryAction::Users { q, limit } => {
            let path = format!(
                "/api/v1/directory/users{}",
                query_string(&[
                    ("q", q.unwrap_or_default()),
                    ("limit", limit.unwrap_or(20).to_string()),
                ])
            );
            let value = client.get_json(&path).await?;
            if output.json {
                output.print_json(&value);
            } else if output.detail {
                let rows: Vec<Vec<String>> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|user| {
                        vec![
                            user.get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            user.get("displayName")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            user.get("email")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(&["ID", "NAME", "EMAIL"], &rows);
            } else {
                for user in value.as_array().into_iter().flatten() {
                    let name = user
                        .get("displayName")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let email = user.get("email").and_then(Value::as_str).unwrap_or("");
                    if email.is_empty() {
                        output.line(name);
                    } else {
                        output.line(format!("{name} <{email}>"));
                    }
                }
            }
        }
        DirectoryAction::Teams { q, limit } => {
            let path = format!(
                "/api/v1/directory/teams{}",
                query_string(&[
                    ("q", q.unwrap_or_default()),
                    ("limit", limit.unwrap_or(20).to_string()),
                ])
            );
            let value = client.get_json(&path).await?;
            if output.json {
                output.print_json(&value);
            } else if output.detail {
                let rows: Vec<Vec<String>> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|team| {
                        vec![
                            team.get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            team.get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            team.get("role")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(&["ID", "NAME", "ROLE"], &rows);
            } else {
                for team in value.as_array().into_iter().flatten() {
                    output.line(format!(
                        "{} ({})",
                        team.get("name").and_then(Value::as_str).unwrap_or(""),
                        team.get("role").and_then(Value::as_str).unwrap_or("")
                    ));
                }
            }
        }
    }
    Ok(())
}

async fn cmd_members(
    client: &ApiClient,
    output: &Output,
    action: MembersAction,
    dry_run: bool,
) -> CliResult<()> {
    match action {
        MembersAction::List { space } => {
            let space = resolve_space(client, &space).await?;
            let value = client
                .get_json(&format!("/api/v1/spaces/{}/members", space.id))
                .await?;
            if output.json {
                output.print_json(&value);
            } else if output.detail {
                let rows: Vec<Vec<String>> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|member| {
                        vec![
                            member
                                .get("userId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            member
                                .get("displayName")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            member
                                .get("email")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            member
                                .get("role")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                        ]
                    })
                    .collect();
                output.table(&["USER_ID", "NAME", "EMAIL", "ROLE"], &rows);
            } else {
                for member in value.as_array().into_iter().flatten() {
                    output.line(format!(
                        "{} ({})",
                        member
                            .get("displayName")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                        member.get("role").and_then(Value::as_str).unwrap_or("")
                    ));
                }
            }
        }
        MembersAction::Set {
            space,
            user_id,
            role,
        } => {
            let space = resolve_space(client, &space).await?;
            if dry_run {
                let value = json!({"dryRun": true, "action": "member-set", "spaceId": space.id, "userId": user_id, "role": role});
                output.emit_value(
                    &value,
                    Some(format!(
                        "dry-run: would set member {user_id} role to {role}"
                    )),
                );
                return Ok(());
            }
            client
                .put_json(
                    &format!("/api/v1/spaces/{}/members/{user_id}", space.id),
                    &json!({ "role": role }),
                )
                .await?;
            output.emit_value(
                &json!({"spaceId": space.id, "userId": user_id, "role": role}),
                Some(format!("member {user_id} role set to {role}")),
            );
        }
        MembersAction::Remove { space, user_id } => {
            let space = resolve_space(client, &space).await?;
            if dry_run {
                let value = json!({"dryRun": true, "action": "member-remove", "spaceId": space.id, "userId": user_id});
                output.emit_value(
                    &value,
                    Some(format!("dry-run: would remove member {user_id}")),
                );
                return Ok(());
            }
            client
                .delete_json(&format!("/api/v1/spaces/{}/members/{user_id}", space.id))
                .await?;
            output.emit_value(
                &json!({"spaceId": space.id, "userId": user_id, "removed": true}),
                Some(format!("removed member {user_id}")),
            );
        }
    }
    Ok(())
}

async fn cmd_sync(
    client: &ApiClient,
    config: &crate::config::ResolvedConfig,
    output: &Output,
    action: SyncAction,
    dry_run: bool,
) -> CliResult<()> {
    match action {
        SyncAction::Snapshot {
            space,
            limit,
            page_token,
        } => {
            let space = resolve_space(client, &space).await?;
            let value = sync::raw_snapshot(client, space.id, limit, page_token.as_deref()).await?;
            output.print_json(&value);
        }
        SyncAction::Changes {
            space,
            cursor,
            limit,
        } => {
            let space = resolve_space(client, &space).await?;
            let value = sync::raw_changes(client, space.id, cursor.as_deref(), limit).await?;
            output.print_json(&value);
        }
        SyncAction::Pull {
            space,
            local_dir,
            state,
            delete,
            reset,
        } => {
            let value = sync::pull(
                client,
                output,
                config,
                &space,
                &local_dir,
                state.as_deref(),
                delete,
                dry_run,
                reset,
            )
            .await?;
            emit_sync_summary(output, &value, "pull");
        }
        SyncAction::Push {
            space,
            local_dir,
            dest,
            state,
            conflict,
            delete,
            transfers,
        } => {
            let value = sync::push(
                client,
                output,
                config,
                &space,
                &local_dir,
                dest.as_deref(),
                state.as_deref(),
                conflict,
                delete,
                transfers,
                dry_run,
            )
            .await?;
            emit_sync_summary(output, &value, "push");
        }
        SyncAction::Status {
            space,
            local_dir,
            state,
        } => {
            let space = resolve_space(client, &space).await?;
            let value = sync::status(space.id, &local_dir, state.as_deref()).await?;
            if output.json {
                output.print_json(&value);
            } else {
                output.key_values(&[
                    ("spaceId", space.id.to_string()),
                    (
                        "stateFile",
                        value["stateFile"].as_str().unwrap_or("").to_owned(),
                    ),
                    (
                        "remoteRoot",
                        value["remoteRootPath"].as_str().unwrap_or("/").to_owned(),
                    ),
                    ("cursor", value["cursor"].as_str().unwrap_or("").to_owned()),
                    (
                        "lastSyncAt",
                        value["lastSyncAt"].as_str().unwrap_or("").to_owned(),
                    ),
                    ("trackedNodes", value["trackedNodes"].to_string()),
                    ("trackedLocalFiles", value["trackedLocalFiles"].to_string()),
                ]);
            }
        }
        SyncAction::Watch {
            space,
            local_dir,
            state,
            interval,
            once,
            delete,
        } => {
            if dry_run {
                return Err(CliError::usage("--dry-run is not supported for sync watch"));
            }
            let value = sync::watch(
                client,
                output,
                config,
                &space,
                &local_dir,
                state.as_deref(),
                interval,
                once,
                delete,
            )
            .await?;
            if output.json {
                output.print_json(&value);
            }
        }
    }
    Ok(())
}

fn emit_sync_summary(output: &Output, value: &Value, kind: &str) {
    if output.json {
        output.print_json(value);
        return;
    }
    if kind == "pull" {
        output.info(format!(
            "sync pull{}: downloaded {}, skipped {}, deleted {}",
            if value
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                " (dry-run)"
            } else {
                ""
            },
            value
                .get("downloadedCount")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            value
                .get("skippedFiles")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            value
                .get("deletedCount")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        ));
    } else {
        output.info(format!(
            "sync push{}: uploaded {}, updated {}, skipped {}, conflicts {}, deleted {}",
            if value
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                " (dry-run)"
            } else {
                ""
            },
            value
                .get("uploaded")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0),
            value
                .get("updated")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0),
            value
                .get("skippedUnchanged")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0)
                + value
                    .get("skippedRemoteNewer")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0),
            value
                .get("skippedConflicts")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0),
            value
                .get("deleted")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0)
        ));
    }
}

// helper for PATCH requests (ApiClient::send_json is public)
trait PatchExt {
    async fn put_json_patch(&self, path: &str, body: &Value) -> CliResult<Value>;
}

impl PatchExt for ApiClient {
    async fn put_json_patch(&self, path: &str, body: &Value) -> CliResult<Value> {
        let response = self
            .request(
                Method::PATCH,
                path,
                &[("Content-Type".to_owned(), "application/json".to_owned())],
                Some(Bytes::from(serde_json::to_vec(body)?)),
                true,
                true,
            )
            .await?;
        Ok(response.into_json()?)
    }
}
