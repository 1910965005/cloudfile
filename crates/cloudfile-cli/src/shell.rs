//! Interactive cloudfile shell (CLI-6 / CLI-7).
//!
//! The shell intentionally reuses the ordinary clap command dispatcher for
//! non-builtin commands so default output stays identical to non-shell CLI
//! invocations. Only input highlighting and TTY error rendering are interactive.

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
    fs,
    io::{IsTerminal, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use clap::{CommandFactory, Parser};
use nu_ansi_term::{Color, Style};
use reedline::{
    ColumnarMenu, Completer, CompletionResult, DefaultHinter, Emacs, FileBackedHistory,
    Highlighter, History, HistoryItem, HistoryItemId, MenuBuilder, Prompt, PromptEditMode,
    PromptHistorySearch, Reedline, ReedlineEvent, ReedlineMenu, SearchDirection, SearchQuery,
    Signal, Span, StyledText, Suggestion, ValidationResult, Validator, default_emacs_keybindings,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    args::{Cli, GlobalOpts},
    client::ApiClient,
    color::{ColorChoice, stderr_enabled},
    commands,
    config::{ConfigFile, ConfigOverrides, ResolvedConfig, resolve_config},
    error::{CliError, CliResult, format_error},
    output::Output,
    target::{NodeKind, resolve_folder_in_space, resolve_node_in_space, resolve_space},
};

const BUILTINS: &[&str] = &[
    "cd", "pwd", "use", "clear", "history", "help", "exit", "quit", "ll", "profile",
];

const GLOBAL_VALUE_FLAGS: &[&str] = &[
    "--profile",
    "--api-url",
    "--token",
    "--config",
    "--timeout",
    "--retries",
    "--color",
];

#[derive(Debug, Clone)]
struct SpaceChoice {
    id: Uuid,
    name: String,
    kind: String,
}

#[derive(Debug, Clone)]
struct ShellLocation {
    space_id: Uuid,
    space_name: String,
    path: String,
}

enum Flow {
    Continue,
    Exit,
}

pub async fn run_shell(
    global: GlobalOpts,
    output: Output,
    stdin_token: Option<&str>,
    no_highlight: bool,
    no_history: bool,
) -> CliResult<()> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(CliError::usage(
            "interactive shell requires a terminal (TTY); use ordinary subcommands for scripts",
        ));
    }
    let mut session = ShellSession::load(global, output, stdin_token).await?;
    let color = stderr_enabled(session.global.effective_color());
    session.color = color;

    let completion_data = Arc::new(build_completion_data());
    let profiles = Arc::new(Mutex::new(session.profile_names.clone()));
    let spaces = Arc::new(Mutex::new(session.space_names.clone()));
    let commands_for_highlighter = completion_data
        .commands
        .get("")
        .map(|info| info.subcommands.iter().cloned().collect())
        .unwrap_or_default();

    let completer = ShellCompleter {
        data: Arc::clone(&completion_data),
        profiles: Arc::clone(&profiles),
        spaces: Arc::clone(&spaces),
    };
    let highlighter = ShellHighlighter {
        commands: commands_for_highlighter,
        builtins: BUILTINS.iter().map(|name| (*name).to_owned()).collect(),
        enabled: !no_highlight,
    };
    let validator = ShellValidator;
    let hinter = DefaultHinter::default().with_style(Style::new().fg(Color::LightGray));

    let mut keybindings = default_emacs_keybindings();
    keybindings.add_binding(
        reedline::KeyModifiers::NONE,
        reedline::KeyCode::Tab,
        ReedlineEvent::UntilFound(vec![
            ReedlineEvent::Menu("completion_menu".into()),
            ReedlineEvent::MenuNext,
        ]),
    );
    keybindings.add_binding(
        reedline::KeyModifiers::SHIFT,
        reedline::KeyCode::BackTab,
        ReedlineEvent::MenuPrevious,
    );
    let edit_mode = Emacs::new(keybindings);

    let history = ShellHistory::new(!no_history, &session.global)?;
    let mut editor = Reedline::create()
        .with_completer(Box::new(completer))
        .with_highlighter(Box::new(highlighter))
        .with_hinter(Box::new(hinter))
        .with_validator(Box::new(validator))
        .with_edit_mode(Box::new(edit_mode))
        .with_history(Box::new(history))
        .with_history_exclusion_prefix(Some(" ".to_owned()))
        .with_menu(ReedlineMenu::EngineCompleter(Box::new(
            ColumnarMenu::default().with_name("completion_menu"),
        )))
        .with_ansi_colors(color)
        .with_quick_completions(true)
        .with_partial_completions(true);

    session.profiles_shared = Some(Arc::clone(&profiles));
    session.spaces_shared = Some(Arc::clone(&spaces));

    session.print_welcome();
    loop {
        session.refresh_prompt();
        let prompt = ShellPrompt {
            left: session.prompt_left(),
        };
        match editor.read_line(&prompt) {
            Ok(Signal::Success(line)) => match session.execute_line(&line, &mut editor).await {
                Flow::Continue => continue,
                Flow::Exit => break,
            },
            Ok(Signal::CtrlC(_)) => continue,
            Ok(Signal::CtrlD) => break,
            Ok(Signal::HostCommand(_)) | Ok(Signal::ExternalBreak(_)) => continue,
            Ok(_) => continue,
            Err(error) => {
                return Err(CliError::local_io(format!(
                    "interactive shell I/O error: {error}"
                )));
            }
        }
    }
    let _ = editor.sync_history();
    println!("bye");
    Ok(())
}

struct ShellSession {
    global: GlobalOpts,
    output: Output,
    color: bool,
    profile: String,
    default_profile: String,
    api_url: String,
    username: String,
    spaces: Vec<SpaceChoice>,
    current: ShellLocation,
    previous: ShellLocation,
    profile_names: Vec<String>,
    space_names: Vec<String>,
    session_token: String,
    inject_token: bool,
    profiles_shared: Option<Arc<Mutex<Vec<String>>>>,
    spaces_shared: Option<Arc<Mutex<Vec<String>>>>,
}

fn overrides_from(global: &GlobalOpts) -> ConfigOverrides {
    ConfigOverrides {
        config: global.config.clone(),
        profile: global.profile.clone(),
        api_url: global.api_url.clone(),
        token: global.token.clone(),
        token_stdin: global.token_stdin,
        timeout_seconds: global.timeout,
        retries: global.retries,
    }
}

fn load_config_and_client(
    global: &GlobalOpts,
    stdin_token: Option<&str>,
) -> CliResult<(ResolvedConfig, ApiClient, ConfigFile)> {
    let overrides = overrides_from(global);
    let stdin_owned = if global.token_stdin {
        Some(stdin_token.unwrap_or_default().to_owned())
    } else {
        None
    };
    let config = resolve_config(&overrides, stdin_owned)?;
    let client = ApiClient::new(
        &config.api_url,
        &config.token,
        Duration::from_secs(config.timeout_seconds),
        config.retries,
        global.verbose,
    )?;
    let (file, _) = ConfigFile::load(global.config.as_deref())?;
    Ok((config, client, file))
}

impl ShellSession {
    async fn load(
        global: GlobalOpts,
        output: Output,
        stdin_token: Option<&str>,
    ) -> CliResult<Self> {
        let mut global = global;
        let inject_token = global.token_stdin;
        if inject_token {
            global.token_stdin = false;
        }
        let (config, client, file) = load_config_and_client(&global, stdin_token)?;
        let me = client.get_json("/api/v1/auth/me").await?;
        if let Some(warning) = crate::config::token_expiry_warning(&me) {
            eprintln!("warning: {warning}");
        }
        let spaces_value = client.get_json("/api/v1/spaces").await?;
        let spaces = parse_spaces(&spaces_value)?;
        if spaces.is_empty() {
            return Err(CliError::not_found(
                "no spaces are available for this account",
            ));
        }
        let username = me
            .get("user")
            .and_then(|user| user.get("displayName"))
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| {
                std::env::var("USER")
                    .or_else(|_| std::env::var("USERNAME"))
                    .ok()
                    .filter(|value| !value.trim().is_empty())
            })
            .unwrap_or_else(|| "user".to_owned());
        let current_space = choose_initial_space(&spaces, config.default_space.as_deref());
        let current = ShellLocation {
            space_id: current_space.id,
            space_name: current_space.name.clone(),
            path: "/".to_owned(),
        };
        let profile_names: Vec<String> = file.profiles.keys().cloned().collect();
        let space_names: Vec<String> = spaces.iter().map(|space| space.name.clone()).collect();
        let mut global = global;
        let profile = config.profile.clone();
        if global.profile.is_none() {
            global.profile = Some(profile.clone());
        }
        Ok(Self {
            global,
            output,
            color: false,
            profile,
            default_profile: file.default_profile.clone(),
            api_url: config.api_url,
            username,
            spaces,
            current: current.clone(),
            previous: current,
            profile_names,
            space_names,
            session_token: config.token,
            inject_token,
            profiles_shared: None,
            spaces_shared: None,
        })
    }

    fn print_welcome(&self) {
        println!(
            "cloudfile shell — {} @ {} ({})",
            self.username, self.api_url, self.profile
        );
        println!("Type `help` for commands, `exit` or Ctrl-D to leave.");
    }

    fn prompt_left(&self) -> String {
        let profile_prefix = if self.profile != self.default_profile {
            format!("{}/", self.profile)
        } else {
            String::new()
        };
        format!(
            "{}@{}{}:{}",
            self.username, profile_prefix, self.current.space_name, self.current.path
        )
    }

    fn refresh_prompt(&mut self) {
        // Reserved for future prompt state; the prompt is recomputed for each read.
    }

    fn effective_global(&self) -> GlobalOpts {
        let mut global = self.global.clone();
        global.token_stdin = false;
        if self.inject_token {
            global.token = Some(self.session_token.clone());
        }
        global
    }

    fn resolve_client(&self) -> CliResult<(ResolvedConfig, ApiClient)> {
        let global = self.effective_global();
        let (config, client, _) = load_config_and_client(&global, None)?;
        Ok((config, client))
    }

    fn update_shared_lists(&self) {
        if let Some(shared) = &self.profiles_shared
            && let Ok(mut guard) = shared.lock()
        {
            *guard = self.profile_names.clone();
        }
        if let Some(shared) = &self.spaces_shared
            && let Ok(mut guard) = shared.lock()
        {
            *guard = self.space_names.clone();
        }
    }

    async fn reload_from_profile(&mut self, profile: Option<&str>) -> CliResult<()> {
        let mut global = self.global.clone();
        global.token_stdin = false;
        if self.inject_token {
            global.token = Some(self.session_token.clone());
        }
        global.profile = match profile {
            Some(name) => Some(name.to_owned()),
            None => self.global.profile.clone(),
        };
        let (config, client, file) = load_config_and_client(&global, None)?;
        let me = client.get_json("/api/v1/auth/me").await?;
        if let Some(warning) = crate::config::token_expiry_warning(&me) {
            eprintln!("warning: {warning}");
        }
        let spaces_value = client.get_json("/api/v1/spaces").await?;
        let spaces = parse_spaces(&spaces_value)?;
        if spaces.is_empty() {
            return Err(CliError::not_found(
                "no spaces are available for this account",
            ));
        }
        let username = me
            .get("user")
            .and_then(|user| user.get("displayName"))
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| self.username.clone());
        let current_space = choose_initial_space(&spaces, config.default_space.as_deref());
        self.global.profile = Some(config.profile.clone());
        self.profile = config.profile.clone();
        self.default_profile = file.default_profile.clone();
        self.api_url = config.api_url.clone();
        self.username = username;
        self.spaces = spaces;
        self.space_names = self.spaces.iter().map(|space| space.name.clone()).collect();
        self.profile_names = file.profiles.keys().cloned().collect();
        self.current = ShellLocation {
            space_id: current_space.id,
            space_name: current_space.name.clone(),
            path: "/".to_owned(),
        };
        self.previous = self.current.clone();
        self.session_token = config.token;
        self.update_shared_lists();
        Ok(())
    }

    async fn refresh_after_identity_change(&mut self) {
        let profile = self.profile.clone();
        if let Err(error) = self.reload_from_profile(Some(&profile)).await {
            eprintln!("{}", format_error(&error, self.color));
        }
    }

    async fn execute_line(&mut self, line: &str, editor: &mut Reedline) -> Flow {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Flow::Continue;
        }
        let tokens = match lex_line(line) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}", format_error(&CliError::usage(error), self.color));
                return Flow::Continue;
            }
        };
        if tokens.is_empty() {
            return Flow::Continue;
        }
        let first = tokens[0].value.as_str();
        match first {
            "exit" | "quit" => return Flow::Exit,
            "clear" => {
                print!("\x1b[2J\x1b[1;1H");
                let _ = std::io::stdout().flush();
                return Flow::Continue;
            }
            "history" => {
                self.handle_history(&tokens, editor);
                return Flow::Continue;
            }
            "pwd" => {
                println!("{}:{}", self.current.space_name, self.current.path);
                return Flow::Continue;
            }
            "help" => {
                self.handle_help(&tokens);
                return Flow::Continue;
            }
            "profile" => {
                if let Err(error) = self.handle_profile(&tokens).await {
                    eprintln!("{}", format_error(&error, self.color));
                }
                return Flow::Continue;
            }
            "cd" => {
                if let Err(error) = self.handle_cd(&tokens).await {
                    eprintln!("{}", format_error(&error, self.color));
                }
                return Flow::Continue;
            }
            "use" => {
                if let Err(error) = self.handle_use(&tokens).await {
                    eprintln!("{}", format_error(&error, self.color));
                }
                return Flow::Continue;
            }
            "ll" => {
                if let Err(error) = self.handle_ll(&tokens).await {
                    eprintln!("{}", format_error(&error, self.color));
                }
                return Flow::Continue;
            }
            _ => {}
        }
        self.run_external(&tokens).await
    }

    async fn run_external(&mut self, tokens: &[ShellToken]) -> Flow {
        let command_name = tokens
            .first()
            .map(|token| token.value.clone())
            .unwrap_or_default();
        if command_name == "shell" {
            eprintln!(
                "{}",
                format_error(
                    &CliError::usage("already inside cloudfile shell"),
                    self.color
                )
            );
            return Flow::Continue;
        }
        let rewritten = match self.rewrite_command(tokens) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}", format_error(&error, self.color));
                return Flow::Continue;
            }
        };
        let mut argv = vec!["cloudfile-cli".to_owned()];
        argv.extend(rewritten);
        let parsed = match Cli::try_parse_from(&argv) {
            Ok(cli) => cli,
            Err(error) => {
                let rendered = if self.color {
                    error.render().ansi().to_string()
                } else {
                    error.render().to_string()
                };
                eprintln!("{}", rendered.trim_end());
                return Flow::Continue;
            }
        };
        if parsed.global.token_stdin {
            eprintln!(
                "{}",
                format_error(
                    &CliError::usage(
                        "--token-stdin is only supported outside the interactive shell"
                    ),
                    self.color
                )
            );
            return Flow::Continue;
        }
        let mut cli = parsed;
        let mut global = self.merge_global(&cli.global, &command_name);
        global.token_stdin = false;
        cli.global = global;
        let mut dispatch = Box::pin(commands::dispatch(cli));
        let result = tokio::select! {
            result = &mut dispatch => result,
            _ = tokio::signal::ctrl_c() => {
                eprintln!("cancelled");
                return Flow::Continue;
            }
        };
        match result {
            Ok(()) => {
                if command_name == "login" || command_name == "config" {
                    self.refresh_after_identity_change().await;
                }
            }
            Err(error) => eprintln!("{}", format_error(&error, self.color)),
        }
        Flow::Continue
    }

    fn merge_global(&self, parsed: &GlobalOpts, command_name: &str) -> GlobalOpts {
        let base = self.effective_global();
        let mut merged = parsed.clone();
        merged.api_url = parsed.api_url.clone().or(base.api_url.clone());
        merged.config = parsed.config.clone().or(base.config.clone());
        merged.profile = parsed.profile.clone().or(base.profile.clone());
        merged.token = if command_name == "login" {
            parsed.token.clone()
        } else {
            parsed.token.clone().or(base.token.clone())
        };
        merged.token_stdin = parsed.token_stdin && command_name == "login";
        merged.json = parsed.json || base.json;
        merged.quiet = parsed.quiet || base.quiet;
        merged.verbose = parsed.verbose || base.verbose;
        merged.no_progress = parsed.no_progress || base.no_progress;
        merged.dry_run = parsed.dry_run || base.dry_run;
        merged.timeout = parsed.timeout.or(base.timeout);
        merged.retries = parsed.retries.or(base.retries);
        merged.color = if parsed.color == ColorChoice::Auto {
            base.color
        } else {
            parsed.color
        };
        merged.no_color = parsed.no_color || base.no_color;
        merged
    }

    fn rewrite_command(&self, tokens: &[ShellToken]) -> CliResult<Vec<String>> {
        let values: Vec<String> = tokens.iter().map(|token| token.value.clone()).collect();
        if values.is_empty() {
            return Ok(values);
        }
        let name = values[0].as_str();
        let args = &values[1..];
        let space = self.current.space_id.to_string();
        let current_path = self.current.path.clone();
        match name {
            "ls" => {
                let (positionals, flags) = split_args(args, &["--folder"]);
                let path_arg = positionals.first().map(String::as_str);
                let (space_ref, path) = match path_arg {
                    Some(raw) => split_shell_target(raw, &self.current)?,
                    None => (space, current_path),
                };
                let mut out = vec!["ls".to_owned(), space_ref];
                if !path.is_empty() {
                    out.push(path);
                }
                out.extend(flags);
                Ok(out)
            }
            "mkdir" => {
                let (positionals, flags) = split_args(args, &["--parent"]);
                let path = positionals
                    .first()
                    .ok_or_else(|| CliError::usage("usage: mkdir [-p] <path>"))?;
                if positionals.len() > 1 {
                    return Err(CliError::usage("mkdir expects exactly one remote path"));
                }
                let (space_ref, absolute) = split_shell_target(path, &self.current)?;
                let mut out = vec!["mkdir".to_owned(), space_ref, absolute];
                out.extend(flags);
                Ok(out)
            }
            "stat" => self.rewrite_single_target("stat", args, &[]),
            "rename" => {
                let (positionals, flags) = split_args(args, &[]);
                if positionals.len() != 2 {
                    return Err(CliError::usage("usage: rename <target> <new-name>"));
                }
                let mut out = vec![
                    "rename".to_owned(),
                    rewrite_target(&positionals[0], &self.current)?,
                    positionals[1].clone(),
                ];
                out.extend(flags);
                Ok(out)
            }
            "move" => self.rewrite_two_targets("move", args, &[]),
            "copy" => self.rewrite_two_targets("copy", args, &["--name", "--conflict"]),
            "upload" => self.rewrite_upload(args),
            "download" => {
                let (positionals, flags) = split_args(args, &["--transfers"]);
                if positionals.len() != 2 {
                    return Err(CliError::usage("usage: download <remote> <local-path>"));
                }
                let mut out = vec![
                    "download".to_owned(),
                    rewrite_target(&positionals[0], &self.current)?,
                    positionals[1].clone(),
                ];
                out.extend(flags);
                Ok(out)
            }
            "download-version" => {
                let (positionals, flags) = split_args(args, &[]);
                if positionals.len() != 3 {
                    return Err(CliError::usage(
                        "usage: download-version <remote> <version> <local-path>",
                    ));
                }
                let mut out = vec![
                    "download-version".to_owned(),
                    rewrite_target(&positionals[0], &self.current)?,
                    positionals[1].clone(),
                    positionals[2].clone(),
                ];
                out.extend(flags);
                Ok(out)
            }
            "versions" => self.rewrite_single_target("versions", args, &[]),
            "restore-version" => self.rewrite_target_and_version("restore-version", args),
            "delete-version" => self.rewrite_target_and_version("delete-version", args),
            "remove" => {
                let (positionals, flags) = split_args(args, &[]);
                if positionals.len() != 2 {
                    return Err(CliError::usage("usage: remove <file|folder> <target>"));
                }
                let mut out = vec![
                    "remove".to_owned(),
                    positionals[0].clone(),
                    rewrite_target(&positionals[1], &self.current)?,
                ];
                out.extend(flags);
                Ok(out)
            }
            "share" => self.rewrite_share(args),
            _ => Ok(values),
        }
    }

    fn rewrite_single_target(
        &self,
        command: &str,
        args: &[String],
        value_flags: &[&str],
    ) -> CliResult<Vec<String>> {
        let (positionals, flags) = split_args(args, value_flags);
        if positionals.len() != 1 {
            return Err(CliError::usage(format!("{command} expects one target")));
        }
        let mut out = vec![
            command.to_owned(),
            rewrite_target(&positionals[0], &self.current)?,
        ];
        out.extend(flags);
        Ok(out)
    }

    fn rewrite_two_targets(
        &self,
        command: &str,
        args: &[String],
        value_flags: &[&str],
    ) -> CliResult<Vec<String>> {
        let (positionals, flags) = split_args(args, value_flags);
        if positionals.len() != 2 {
            return Err(CliError::usage(format!(
                "usage: {command} <target> <destination>"
            )));
        }
        let mut out = vec![
            command.to_owned(),
            rewrite_target(&positionals[0], &self.current)?,
            rewrite_target(&positionals[1], &self.current)?,
        ];
        out.extend(flags);
        Ok(out)
    }

    fn rewrite_target_and_version(&self, command: &str, args: &[String]) -> CliResult<Vec<String>> {
        let (positionals, flags) = split_args(args, &[]);
        if positionals.len() != 2 {
            return Err(CliError::usage(format!(
                "usage: {command} <target> <version>"
            )));
        }
        let mut out = vec![
            command.to_owned(),
            rewrite_target(&positionals[0], &self.current)?,
            positionals[1].clone(),
        ];
        out.extend(flags);
        Ok(out)
    }

    fn rewrite_share(&self, args: &[String]) -> CliResult<Vec<String>> {
        if args.is_empty() {
            return Ok(vec!["share".to_owned()]);
        }
        let action = args[0].as_str();
        if matches!(action, "create" | "list") {
            let rest = &args[1..];
            let value_flags = if action == "create" {
                vec![
                    "--expires",
                    "--password",
                    "--max-views",
                    "--max-downloads",
                    "--pinned-version",
                ]
            } else {
                vec![]
            };
            let (positionals, flags) = split_args(rest, &value_flags);
            if positionals.len() != 2 {
                return Err(CliError::usage(format!(
                    "usage: share {action} <file|folder> <target>"
                )));
            }
            let mut out = vec![
                "share".to_owned(),
                action.to_owned(),
                positionals[0].clone(),
                rewrite_target(&positionals[1], &self.current)?,
            ];
            out.extend(flags);
            Ok(out)
        } else {
            Ok(args.to_vec())
        }
    }

    fn rewrite_upload(&self, args: &[String]) -> CliResult<Vec<String>> {
        let value_flags = [
            "--dest",
            "--name",
            "--content-type",
            "--resume",
            "--target-file",
            "--parent",
            "--mode",
            "--transfers",
            "--profile",
            "--api-url",
            "--token",
            "--config",
            "--timeout",
            "--retries",
            "--color",
        ];
        let mut out = vec!["upload".to_owned(), self.current.space_id.to_string()];
        let mut dest_seen = false;
        let mut i = 0;
        while i < args.len() {
            let token = &args[i];
            if token == "--dest" || token.starts_with("--dest=") {
                let raw = if let Some(value) = token.strip_prefix("--dest=") {
                    value.to_owned()
                } else {
                    i += 1;
                    args.get(i)
                        .cloned()
                        .ok_or_else(|| CliError::usage("--dest requires a remote path"))?
                };
                out.push("--dest".to_owned());
                out.push(normalize_destination(&raw, &self.current)?);
                dest_seen = true;
                i += 1;
                continue;
            }
            if token == "--target-file" || token.starts_with("--target-file=") {
                let raw = if let Some(value) = token.strip_prefix("--target-file=") {
                    value.to_owned()
                } else {
                    i += 1;
                    args.get(i)
                        .cloned()
                        .ok_or_else(|| CliError::usage("--target-file requires a target"))?
                };
                out.push("--target-file".to_owned());
                out.push(rewrite_target(&raw, &self.current)?);
                i += 1;
                continue;
            }
            if token.starts_with('-') {
                out.push(token.clone());
                let takes_value = value_flags.contains(&token.as_str()) || token == "--parents";
                if takes_value && !token.contains('=') {
                    if let Some(value) = args.get(i + 1) {
                        out.push(value.clone());
                        i += 2;
                        continue;
                    }
                }
                i += 1;
                continue;
            }
            // Local file or directory path: keep filesystem semantics.
            out.push(token.clone());
            i += 1;
        }
        if !dest_seen {
            out.push("--dest".to_owned());
            out.push(self.current.path.clone());
        }
        Ok(out)
    }

    async fn handle_cd(&mut self, tokens: &[ShellToken]) -> CliResult<()> {
        let arg = tokens.get(1).map(|token| token.value.as_str());
        if tokens.len() > 2 {
            return Err(CliError::usage("usage: cd [path|-]"));
        }
        if arg == Some("-") {
            std::mem::swap(&mut self.current, &mut self.previous);
            return Ok(());
        }
        if arg.is_none() || arg == Some("/") {
            let next = ShellLocation {
                space_id: self.current.space_id,
                space_name: self.current.space_name.clone(),
                path: "/".to_owned(),
            };
            self.previous = self.current.clone();
            self.current = next;
            return Ok(());
        }
        let raw = arg.unwrap_or("/");
        let (config, client) = self.resolve_client()?;
        let _ = config;
        let (space_id, space_name, path) = if let Some((space_ref, sub_path)) = explicit_space(raw)
        {
            let space = resolve_space(&client, space_ref).await?;
            let normalized = normalize_remote_path("/", sub_path)?;
            (space.id, space.name, normalized)
        } else {
            let normalized = normalize_remote_path(&self.current.path, raw)?;
            (
                self.current.space_id,
                self.current.space_name.clone(),
                normalized,
            )
        };
        resolve_folder_in_space(&client, space_id, &path).await?;
        self.previous = self.current.clone();
        self.current = ShellLocation {
            space_id,
            space_name,
            path,
        };
        Ok(())
    }

    async fn handle_use(&mut self, tokens: &[ShellToken]) -> CliResult<()> {
        if tokens.len() != 2 {
            return Err(CliError::usage("usage: use <space-name|space-id>"));
        }
        let (_, client) = self.resolve_client()?;
        let space = resolve_space(&client, &tokens[1].value).await?;
        self.previous = self.current.clone();
        self.current = ShellLocation {
            space_id: space.id,
            space_name: space.name,
            path: "/".to_owned(),
        };
        Ok(())
    }

    async fn handle_profile(&mut self, tokens: &[ShellToken]) -> CliResult<()> {
        if tokens.len() == 1 {
            println!("{}", self.profile);
            return Ok(());
        }
        if tokens.len() != 2 {
            return Err(CliError::usage("usage: profile [profile-name]"));
        }
        let name = tokens[1].value.as_str();
        let previous_global = self.global.clone();
        let previous_profile = self.profile.clone();
        if let Err(error) = self.reload_from_profile(Some(name)).await {
            self.global = previous_global;
            self.profile = previous_profile;
            return Err(error.with_hint(format!(
                "available profiles: {}",
                self.profile_names.join(", ")
            )));
        }
        println!("Switched to profile {}", self.profile);
        Ok(())
    }

    fn handle_history(&mut self, tokens: &[ShellToken], editor: &mut Reedline) {
        if tokens.get(1).is_some_and(|token| token.value == "clear") {
            let _ = editor.history_mut().clear();
            let _ = editor.sync_history();
            println!("History cleared");
            return;
        }
        let items = editor
            .history()
            .search(SearchQuery {
                direction: SearchDirection::Backward,
                limit: Some(50),
                ..SearchQuery::everything(SearchDirection::Backward, None)
            })
            .unwrap_or_default();
        if items.is_empty() {
            println!("No history");
            return;
        }
        for (index, item) in items.iter().rev().enumerate() {
            println!("{:>4}  {}", index + 1, item.command_line);
        }
    }

    fn handle_help(&self, tokens: &[ShellToken]) {
        if let Some(command) = tokens.get(1) {
            let name = command.value.as_str();
            if BUILTINS.contains(&name) {
                match name {
                    "cd" => println!("cd [path|-]  change the current remote directory"),
                    "pwd" => println!("pwd  print current space and path"),
                    "use" => println!("use <space>  switch current space"),
                    "profile" => println!("profile [name]  show or switch profile"),
                    "history" => println!("history [clear]  list or clear command history"),
                    "help" => println!("help [command]  show help"),
                    "ll" => println!("ll [path]  list current directory as a table"),
                    "clear" => println!("clear  clear the terminal"),
                    "exit" | "quit" => println!("{name}  exit the interactive shell"),
                    _ => {}
                }
                return;
            }
            let mut command = Cli::command();
            if let Some(sub) = command.find_subcommand_mut(name) {
                let _ = sub.print_long_help();
                println!();
                return;
            }
            println!("Unknown command: {name}");
            return;
        }
        println!("Built-in commands:");
        println!("  cd [path|-]  pwd  use <space>  profile [name]  ll [path]");
        println!("  history [clear]  clear  help [command]  exit | quit");
        println!("Cloudfile commands:");
        let mut command = Cli::command();
        let _ = command.print_help();
        println!();
    }

    async fn handle_ll(&self, tokens: &[ShellToken]) -> CliResult<()> {
        let mut json_output = false;
        let mut target: Option<String> = None;
        for token in tokens.iter().skip(1) {
            if token.value == "--json" {
                json_output = true;
            } else if token.value.starts_with('-') {
                return Err(CliError::usage("usage: ll [--json] [path]"));
            } else if target.is_none() {
                target = Some(token.value.clone());
            } else {
                return Err(CliError::usage("usage: ll [--json] [path]"));
            }
        }
        let (space_ref, path) = match target.as_deref() {
            Some(raw) => split_shell_target(raw, &self.current)?,
            None => (self.current.space_id.to_string(), self.current.path.clone()),
        };
        let (_, client) = self.resolve_client()?;
        let space = resolve_space(&client, &space_ref).await?;
        let entries = if path == "/" {
            client
                .get_json(&format!("/api/v1/spaces/{}/entries", space.id))
                .await?
        } else {
            let node = resolve_node_in_space(&client, space.id, &path).await?;
            match node.kind {
                NodeKind::Folder => {
                    client
                        .get_json(&format!("/api/v1/folders/{}/entries", node.id))
                        .await?
                }
                NodeKind::File => Value::Array(vec![node.raw]),
            }
        };
        let entries = entries
            .as_array()
            .ok_or_else(|| CliError::general("unexpected entries response"))?;
        if json_output {
            self.output.print_json(&Value::Array(entries.clone()));
            return Ok(());
        }
        let rows: Vec<[String; 4]> = entries
            .iter()
            .map(|entry| {
                let kind = entry
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_owned();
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
                let name = entry
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_owned();
                [kind, size, updated, name]
            })
            .collect();
        let mut widths = ["TYPE".len(), "SIZE".len(), "UPDATED".len()];
        for row in &rows {
            for (index, width) in widths.iter_mut().enumerate() {
                *width = (*width).max(row[index].chars().count());
            }
        }
        println!(
            "{:<type_w$}  {:>size_w$}  {:<upd_w$}  NAME",
            "TYPE",
            "SIZE",
            "UPDATED",
            type_w = widths[0],
            size_w = widths[1],
            upd_w = widths[2]
        );
        for row in rows {
            println!(
                "{:<type_w$}  {:>size_w$}  {:<upd_w$}  {}",
                row[0],
                row[1],
                row[2],
                row[3],
                type_w = widths[0],
                size_w = widths[1],
                upd_w = widths[2]
            );
        }
        Ok(())
    }
}

fn parse_spaces(value: &Value) -> CliResult<Vec<SpaceChoice>> {
    let list = value
        .as_array()
        .ok_or_else(|| CliError::general("unexpected spaces response"))?;
    let mut spaces = Vec::with_capacity(list.len());
    for space in list {
        let id = space
            .get("id")
            .and_then(Value::as_str)
            .and_then(|raw| Uuid::parse_str(raw).ok())
            .ok_or_else(|| CliError::general("spaces response is missing id"))?;
        let name = space
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("space")
            .to_owned();
        let kind = space
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("personal")
            .to_owned();
        spaces.push(SpaceChoice { id, name, kind });
    }
    Ok(spaces)
}

fn choose_initial_space(spaces: &[SpaceChoice], default_space: Option<&str>) -> SpaceChoice {
    if let Some(reference) = default_space
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if let Ok(id) = Uuid::parse_str(reference)
            && let Some(space) = spaces.iter().find(|space| space.id == id)
        {
            return space.clone();
        }
        if let Some(space) = spaces.iter().find(|space| space.name == reference) {
            return space.clone();
        }
    }
    spaces
        .iter()
        .find(|space| space.kind == "personal")
        .or_else(|| spaces.first())
        .cloned()
        .expect("spaces is non-empty")
}

/// Split an explicit `space:/path` target. Returns `(space_ref, path)`.
fn explicit_space(raw: &str) -> Option<(&str, &str)> {
    let (left, right) = raw.split_once(':')?;
    if left.is_empty() || left.contains('/') || left.contains('\\') {
        return None;
    }
    Some((left, right))
}

fn normalize_remote_path(base: &str, raw: &str) -> CliResult<String> {
    let mut segments: Vec<&str> = if raw.starts_with('/') {
        Vec::new()
    } else {
        base.split('/').filter(|part| !part.is_empty()).collect()
    };
    for segment in raw.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => {
                if other.contains('\\') || other.contains('\0') {
                    return Err(CliError::usage(format!("invalid remote path: {raw}")));
                }
                segments.push(other);
            }
        }
    }
    if segments.is_empty() {
        Ok("/".to_owned())
    } else {
        Ok(format!("/{}", segments.join("/")))
    }
}

fn rewrite_target(raw: &str, current: &ShellLocation) -> CliResult<String> {
    let raw = raw.trim();
    if Uuid::parse_str(raw).is_ok() {
        return Ok(raw.to_owned());
    }
    if let Some((space_ref, path)) = explicit_space(raw) {
        let normalized = normalize_remote_path("/", path)?;
        return Ok(format!("{space_ref}:{normalized}"));
    }
    let normalized = normalize_remote_path(&current.path, raw)?;
    Ok(format!("{}:{}", current.space_id, normalized))
}

fn split_shell_target(raw: &str, current: &ShellLocation) -> CliResult<(String, String)> {
    if Uuid::parse_str(raw).is_ok() {
        return Ok((current.space_id.to_string(), raw.to_owned()));
    }
    if let Some((space_ref, path)) = explicit_space(raw) {
        return Ok((space_ref.to_owned(), normalize_remote_path("/", path)?));
    }
    Ok((
        current.space_id.to_string(),
        normalize_remote_path(&current.path, raw)?,
    ))
}

fn normalize_destination(raw: &str, current: &ShellLocation) -> CliResult<String> {
    if let Some((space_ref, path)) = explicit_space(raw) {
        if space_ref != current.space_id.to_string() && space_ref != current.space_name {
            return Err(CliError::usage(
                "upload --dest must be inside the current space; use another space explicitly or `use` first",
            ));
        }
        return normalize_remote_path("/", path);
    }
    normalize_remote_path(&current.path, raw)
}

fn split_args(args: &[String], extra_value_flags: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut positionals = Vec::new();
    let mut flags = Vec::new();
    let mut i = 0;
    let mut after_double_dash = false;
    while i < args.len() {
        let token = &args[i];
        if after_double_dash {
            positionals.push(token.clone());
            i += 1;
            continue;
        }
        if token == "--" {
            flags.push(token.clone());
            after_double_dash = true;
            i += 1;
            continue;
        }
        if token.starts_with('-') && token != "-" {
            flags.push(token.clone());
            let takes_value = (GLOBAL_VALUE_FLAGS.contains(&token.as_str())
                || extra_value_flags.contains(&token.as_str()))
                && !token.contains('=');
            if takes_value && let Some(value) = args.get(i + 1) {
                flags.push(value.clone());
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        positionals.push(token.clone());
        i += 1;
    }
    (positionals, flags)
}

#[derive(Debug, Clone)]
struct ShellToken {
    value: String,
    start: usize,
    end: usize,
    quoted: bool,
}

/// Lightweight POSIX-like lexer: whitespace splitting, single/double quotes
/// and backslash escapes. No pipes, globbing, expansion or local execution.
fn lex_line(line: &str) -> Result<Vec<ShellToken>, String> {
    let mut chars = line.char_indices().peekable();
    let mut tokens = Vec::new();
    while let Some(&(index, ch)) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        let start = index;
        let mut value = String::new();
        let mut quoted = false;
        let mut ended = false;
        while !ended {
            match chars.peek().copied() {
                None => ended = true,
                Some((_, c)) if c.is_whitespace() => ended = true,
                Some((_, '\'')) => {
                    quoted = true;
                    chars.next();
                    let mut closed = false;
                    for (_, c) in chars.by_ref() {
                        if c == '\'' {
                            closed = true;
                            break;
                        }
                        value.push(c);
                    }
                    if !closed {
                        return Err("unterminated single quote".to_owned());
                    }
                }
                Some((_, '"')) => {
                    quoted = true;
                    chars.next();
                    let mut closed = false;
                    while let Some((_, c)) = chars.next() {
                        match c {
                            '"' => {
                                closed = true;
                                break;
                            }
                            '\\' => match chars.next() {
                                Some((_, escaped)) if matches!(escaped, '"' | '\\' | '$' | '`') => {
                                    value.push(escaped);
                                }
                                Some((_, escaped)) => {
                                    value.push('\\');
                                    value.push(escaped);
                                }
                                None => return Err("unterminated double quote".to_owned()),
                            },
                            other => value.push(other),
                        }
                    }
                    if !closed {
                        return Err("unterminated double quote".to_owned());
                    }
                }
                Some((_, '\\')) => {
                    chars.next();
                    match chars.next() {
                        Some((_, escaped)) => value.push(escaped),
                        None => return Err("unterminated escape".to_owned()),
                    }
                }
                Some((_, c)) => {
                    chars.next();
                    value.push(c);
                }
            }
        }
        let end = chars.peek().map(|(index, _)| *index).unwrap_or(line.len());
        tokens.push(ShellToken {
            value,
            start,
            end,
            quoted,
        });
    }
    Ok(tokens)
}

fn should_record_history(line: &str) -> bool {
    if line.trim().is_empty() || line.starts_with(' ') {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    if lower.contains("--token")
        || lower.contains("--password")
        || lower.contains("password=")
        || lower.contains("cfat_")
        || lower.contains("cf_")
    {
        return false;
    }
    true
}

struct ShellHistory {
    inner: FileBackedHistory,
    enabled: bool,
}

impl ShellHistory {
    fn new(enabled: bool, global: &GlobalOpts) -> CliResult<Self> {
        let history_capacity = 2000;
        if !enabled {
            let inner = FileBackedHistory::new(history_capacity).map_err(|error| {
                CliError::local_io(format!("failed to create history: {error}"))
            })?;
            return Ok(Self {
                inner,
                enabled: false,
            });
        }
        let config_path = crate::config::config_path(global.config.as_deref());
        let parent = config_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".cloudfile"));
        fs::create_dir_all(&parent).map_err(|error| {
            CliError::local_io(format!(
                "failed to create history directory {}: {error}",
                parent.display()
            ))
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&parent, fs::Permissions::from_mode(0o700));
        }
        let history_path = parent.join("history");
        if !history_path.exists() {
            fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&history_path)
                .map_err(|error| {
                    CliError::local_io(format!(
                        "failed to create history file {}: {error}",
                        history_path.display()
                    ))
                })?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&history_path, fs::Permissions::from_mode(0o600));
        }
        let inner = FileBackedHistory::with_file(history_capacity, history_path)
            .map_err(|error| CliError::local_io(format!("failed to open history: {error}")))?;
        Ok(Self {
            inner,
            enabled: true,
        })
    }
}

impl History for ShellHistory {
    fn save(&mut self, h: HistoryItem) -> reedline::Result<HistoryItem> {
        if !self.enabled || !should_record_history(&h.command_line) {
            return Ok(h);
        }
        if let Ok(Some(last)) = self
            .inner
            .search(SearchQuery {
                limit: Some(1),
                ..SearchQuery::everything(SearchDirection::Backward, None)
            })
            .map(|items| items.into_iter().next())
            && last.command_line == h.command_line
        {
            return Ok(h);
        }
        self.inner.save(h)
    }

    fn load(&self, id: HistoryItemId) -> reedline::Result<HistoryItem> {
        self.inner.load(id)
    }

    fn count(&self, query: SearchQuery) -> reedline::Result<i64> {
        self.inner.count(query)
    }

    fn search(&self, query: SearchQuery) -> reedline::Result<Vec<HistoryItem>> {
        if !self.enabled {
            return Ok(Vec::new());
        }
        self.inner.search(query)
    }

    fn update(
        &mut self,
        id: HistoryItemId,
        updater: &dyn Fn(HistoryItem) -> HistoryItem,
    ) -> reedline::Result<()> {
        self.inner.update(id, updater)
    }

    fn clear(&mut self) -> reedline::Result<()> {
        self.inner.clear()
    }

    fn delete(&mut self, id: HistoryItemId) -> reedline::Result<()> {
        self.inner.delete(id)
    }

    fn sync(&mut self) -> std::io::Result<()> {
        if self.enabled {
            self.inner.sync()
        } else {
            Ok(())
        }
    }

    fn session(&self) -> Option<reedline::HistorySessionId> {
        self.inner.session()
    }
}

struct ShellPrompt {
    left: String,
}

impl Prompt for ShellPrompt {
    fn render_prompt_left(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.left)
    }

    fn render_prompt_right(&self) -> Cow<'_, str> {
        Cow::Borrowed("")
    }

    fn render_prompt_indicator(&self, _prompt_mode: PromptEditMode) -> Cow<'_, str> {
        Cow::Borrowed(" $ ")
    }

    fn render_prompt_multiline_indicator(&self) -> Cow<'_, str> {
        Cow::Borrowed("... ")
    }

    fn render_prompt_history_search_indicator(
        &self,
        _history_search: PromptHistorySearch,
    ) -> Cow<'_, str> {
        Cow::Borrowed("(search) ")
    }

    fn get_prompt_color(&self) -> Color {
        Color::Cyan
    }
}

struct ShellHighlighter {
    commands: BTreeSet<String>,
    builtins: BTreeSet<String>,
    enabled: bool,
}

impl Highlighter for ShellHighlighter {
    fn highlight(&self, line: &str, _cursor: usize) -> StyledText {
        let mut styled = StyledText::new();
        if !self.enabled || line.is_empty() {
            styled.push((Style::new(), line.to_owned()));
            return styled;
        }
        match lex_line(line) {
            Ok(tokens) => {
                let mut position = 0;
                for (index, token) in tokens.iter().enumerate() {
                    if token.start > position {
                        styled.push((Style::new(), line[position..token.start].to_owned()));
                    }
                    let style = if index == 0 {
                        if self.commands.contains(&token.value)
                            || self.builtins.contains(&token.value)
                        {
                            Style::new().fg(Color::Green).bold()
                        } else {
                            Style::new().fg(Color::Red).bold()
                        }
                    } else if token.value.starts_with('-') {
                        Style::new().fg(Color::Yellow)
                    } else if token.quoted {
                        Style::new().fg(Color::Cyan)
                    } else if token.value.contains('/') || token.value.contains(':') {
                        Style::new().fg(Color::Blue)
                    } else if token.value.parse::<u64>().is_ok()
                        || Uuid::parse_str(&token.value).is_ok()
                    {
                        Style::new().fg(Color::Yellow)
                    } else {
                        Style::new()
                    };
                    styled.push((style, line[token.start..token.end].to_owned()));
                    position = token.end;
                }
                if position < line.len() {
                    styled.push((Style::new(), line[position..].to_owned()));
                }
            }
            Err(_) => {
                styled.push((Style::new().fg(Color::Red), line.to_owned()));
            }
        }
        styled
    }
}

struct ShellValidator;

impl Validator for ShellValidator {
    fn validate(&self, line: &str) -> ValidationResult {
        if line.trim().is_empty() {
            return ValidationResult::Complete;
        }
        match lex_line(line) {
            Ok(_) => ValidationResult::Complete,
            Err(_) => ValidationResult::Incomplete,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct CommandInfo {
    subcommands: Vec<String>,
    flags: Vec<String>,
    flag_values: HashMap<String, Vec<String>>,
}

#[derive(Debug, Default)]
struct CompletionData {
    commands: HashMap<String, CommandInfo>,
    global_flags: Vec<String>,
    global_flag_values: HashMap<String, Vec<String>>,
}

fn collect_completion_commands(cmd: &clap::Command, path: &str, data: &mut CompletionData) {
    let mut flags = Vec::new();
    let mut flag_values = HashMap::new();
    for arg in cmd.get_arguments() {
        if let Some(long) = arg.get_long() {
            let flag = format!("--{long}");
            flags.push(flag.clone());
            let values: Vec<String> = arg
                .get_possible_values()
                .into_iter()
                .map(|value| value.get_name().to_owned())
                .collect();
            if !values.is_empty() {
                flag_values.insert(flag, values);
            }
        }
    }
    let subcommands: Vec<String> = cmd
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .map(|sub| sub.get_name().to_owned())
        .collect();
    data.commands.insert(
        path.to_owned(),
        CommandInfo {
            subcommands: subcommands.clone(),
            flags,
            flag_values,
        },
    );
    for sub in cmd.get_subcommands() {
        let child = if path.is_empty() {
            sub.get_name().to_owned()
        } else {
            format!("{path} {}", sub.get_name())
        };
        collect_completion_commands(sub, &child, data);
    }
}

fn build_completion_data() -> CompletionData {
    let root = Cli::command();
    let mut data = CompletionData::default();
    collect_completion_commands(&root, "", &mut data);
    if let Some(root) = data.commands.get("") {
        data.global_flags = root.flags.clone();
        data.global_flag_values = root.flag_values.clone();
    }
    data
}

struct ShellCompleter {
    data: Arc<CompletionData>,
    profiles: Arc<Mutex<Vec<String>>>,
    spaces: Arc<Mutex<Vec<String>>>,
}

impl ShellCompleter {
    fn named_candidates(values: Vec<String>) -> Vec<(String, Option<String>)> {
        values.into_iter().map(|value| (value, None)).collect()
    }

    fn flags_for(&self, path: &str) -> Vec<(String, Option<String>)> {
        let mut values = self.data.global_flags.clone();
        if let Some(info) = self.data.commands.get(path) {
            values.extend(info.flags.clone());
        }
        values.sort();
        values.dedup();
        values.into_iter().map(|flag| (flag, None)).collect()
    }
}

impl Completer for ShellCompleter {
    fn complete(&mut self, line: &str, pos: usize) -> CompletionResult {
        let pos = pos.min(line.len());
        let before = &line[..pos];
        let start = before
            .char_indices()
            .rev()
            .find(|(_, ch)| ch.is_whitespace())
            .map(|(index, ch)| index + ch.len_utf8())
            .unwrap_or(0);
        let prefix = &before[start..];
        let tokens: Vec<&str> = before[..start].split_whitespace().collect();
        let mut candidates: Vec<(String, Option<String>)> = Vec::new();

        if tokens.is_empty() {
            if let Some(root) = self.data.commands.get("") {
                candidates.extend(
                    BUILTINS
                        .iter()
                        .map(|name| ((*name).to_owned(), Some("built-in".to_owned()))),
                );
                candidates.extend(
                    root.subcommands
                        .iter()
                        .map(|name| (name.clone(), Some("command".to_owned()))),
                );
            }
            candidates.extend(self.flags_for(""));
        } else {
            let first = tokens[0];
            if BUILTINS.contains(&first) {
                match first {
                    "use" => {
                        if let Ok(spaces) = self.spaces.lock() {
                            candidates.extend(Self::named_candidates(spaces.clone()));
                        }
                    }
                    "profile" => {
                        if let Ok(profiles) = self.profiles.lock() {
                            candidates.extend(Self::named_candidates(profiles.clone()));
                        }
                    }
                    "help" => {
                        candidates.extend(BUILTINS.iter().map(|name| ((*name).to_owned(), None)));
                        if let Some(root) = self.data.commands.get("") {
                            candidates
                                .extend(root.subcommands.iter().map(|name| (name.clone(), None)));
                        }
                    }
                    "history" => {
                        if tokens.len() >= 2 {
                            candidates.push(("clear".to_owned(), None));
                        }
                    }
                    _ => {}
                }
            } else {
                let mut path = if self.data.commands.contains_key(first) {
                    first.to_owned()
                } else {
                    String::new()
                };
                let mut expecting_flag: Option<String> = None;
                for token in tokens.iter().skip(1) {
                    if let Some(flag) = expecting_flag.take() {
                        let _ = flag;
                        continue;
                    }
                    if token.starts_with('-') {
                        let has_values = self.data.global_flag_values.contains_key(*token)
                            || self
                                .data
                                .commands
                                .get(&path)
                                .is_some_and(|info| info.flag_values.contains_key(*token))
                            || matches!(*token, "--profile" | "--default-space");
                        if has_values {
                            expecting_flag = Some((*token).to_owned());
                        }
                        continue;
                    }
                    if let Some(info) = self.data.commands.get(&path)
                        && info.subcommands.iter().any(|sub| sub == token)
                    {
                        if path.is_empty() {
                            path = (*token).to_owned();
                        } else {
                            path = format!("{path} {token}");
                        }
                    }
                }
                if let Some(flag) = expecting_flag {
                    if flag == "--profile" {
                        if let Ok(profiles) = self.profiles.lock() {
                            candidates.extend(Self::named_candidates(profiles.clone()));
                        }
                    } else if flag == "--default-space" {
                        if let Ok(spaces) = self.spaces.lock() {
                            candidates.extend(Self::named_candidates(spaces.clone()));
                        }
                    } else if let Some(values) = self.data.global_flag_values.get(&flag) {
                        candidates.extend(values.iter().map(|value| (value.clone(), None)));
                    } else if let Some(info) = self.data.commands.get(&path)
                        && let Some(values) = info.flag_values.get(&flag)
                    {
                        candidates.extend(values.iter().map(|value| (value.clone(), None)));
                    }
                } else if prefix.starts_with('-') {
                    candidates.extend(self.flags_for(&path));
                } else if let Some(info) = self.data.commands.get(&path) {
                    candidates.extend(
                        info.subcommands
                            .iter()
                            .map(|name| (name.clone(), Some("subcommand".to_owned()))),
                    );
                }
            }
        }

        let mut seen = BTreeSet::new();
        let mut suggestions: Vec<Suggestion> = candidates
            .into_iter()
            .filter(|(value, _)| value.starts_with(prefix))
            .filter(|(value, _)| seen.insert(value.clone()))
            .map(|(value, description)| Suggestion {
                value,
                display_override: None,
                description,
                style: None,
                extra: None,
                span: Span::new(start, pos),
                append_whitespace: true,
                match_indices: None,
            })
            .collect();
        suggestions.truncate(64);
        CompletionResult::fresh(suggestions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc() -> ShellLocation {
        ShellLocation {
            space_id: Uuid::parse_str("019b0000-0000-7000-8000-000000000101").unwrap(),
            space_name: "space".to_owned(),
            path: "/docs".to_owned(),
        }
    }

    #[test]
    fn lexer_handles_quotes_escapes_and_errors() {
        let tokens = lex_line("upload \"my file.txt\" 'a b' c\\ d").unwrap();
        let values: Vec<&str> = tokens.iter().map(|token| token.value.as_str()).collect();
        assert_eq!(values, vec!["upload", "my file.txt", "a b", "c d"]);
        assert!(lex_line("echo \"unterminated").is_err());
        assert!(lex_line("echo 'unterminated").is_err());
        assert!(lex_line("echo trailing\\").is_err());
    }

    #[test]
    fn relative_paths_resolve_against_current_directory() {
        let current = loc();
        assert_eq!(normalize_remote_path("/docs", "a/../b").unwrap(), "/b");
        assert_eq!(normalize_remote_path("/docs", "sub").unwrap(), "/docs/sub");
        assert_eq!(normalize_remote_path("/docs", "/root").unwrap(), "/root");
        assert_eq!(
            rewrite_target("child.txt", &current).unwrap(),
            "019b0000-0000-7000-8000-000000000101:/docs/child.txt"
        );
        assert_eq!(rewrite_target("other:/x", &current).unwrap(), "other:/x");
    }

    #[test]
    fn sensitive_history_entries_are_filtered() {
        assert!(!should_record_history("login --token cf_secret"));
        assert!(!should_record_history(
            "share create file /a --password secret"
        ));
        assert!(!should_record_history(" echo hidden"));
        assert!(!should_record_history("upload cf_abc ./file.txt"));
        assert!(should_record_history("ls /docs"));
        assert!(should_record_history("cd sub"));
    }

    #[test]
    fn shell_rewrites_ls_upload_and_targets() {
        let current = loc();
        let space = current.space_id.to_string();
        assert_eq!(normalize_destination("sub", &current).unwrap(), "/docs/sub");
        assert_eq!(
            normalize_destination("other:/x", &current)
                .unwrap_err()
                .exit_code,
            2
        );
        let path = normalize_remote_path(&current.path, "sub").unwrap();
        assert_eq!(path, "/docs/sub");
        assert_eq!(format!("{space}:{path}"), format!("{space}:/docs/sub"));
    }

    #[test]
    fn validator_marks_unclosed_quotes_incomplete() {
        assert!(matches!(
            ShellValidator.validate("ls \"unterminated"),
            ValidationResult::Incomplete
        ));
        assert!(matches!(
            ShellValidator.validate("ls /docs"),
            ValidationResult::Complete
        ));
    }

    #[test]
    fn completion_offers_commands_flags_profiles_and_spaces() {
        let data = Arc::new(build_completion_data());
        let mut completer = ShellCompleter {
            data,
            profiles: Arc::new(Mutex::new(vec!["default".to_owned(), "work".to_owned()])),
            spaces: Arc::new(Mutex::new(vec!["personal".to_owned(), "team".to_owned()])),
        };
        let result = completer.complete("sha", 3);
        let values: Vec<&str> = result
            .suggestions()
            .iter()
            .map(|suggestion| suggestion.value.as_str())
            .collect();
        assert!(values.contains(&"share"));
        let result = completer.complete("use per", 7);
        assert_eq!(result.suggestions()[0].value, "personal");
        let result = completer.complete("profile wo", 10);
        assert_eq!(result.suggestions()[0].value, "work");
        let result = completer.complete("ls --", 5);
        assert!(
            result
                .suggestions()
                .iter()
                .any(|suggestion| suggestion.value == "--json")
        );
    }
}
