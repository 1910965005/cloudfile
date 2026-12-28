#![forbid(unsafe_code)]

use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Command as ProcessCommand,
    time::Duration,
};

use clap::{Args, Parser, Subcommand};
use cloudfile::{
    config::{
        Config, LogFormat, ServiceRole,
        docs::{ExampleProfile, render_example, render_markdown},
        schema_entries,
    },
    db, identity,
    oidc::{OidcConfig, OidcService, configure_provider},
    openapi, router,
    state::AppState,
    worker::{Worker, WorkerConfig, WorkerDomainConfig},
};
use cloudfile_storage::S3Storage;
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(
    name = "cloudfile",
    version,
    about = "API-first cloud drive built on PostgreSQL and S3-compatible storage"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the HTTP API server. Applies pending migrations before listening.
    Api(ApiArgs),
    /// Apply PostgreSQL migrations and exit.
    Migrate,
    /// Database status and integrity diagnostics.
    Db(DbArgs),
    /// Print or write the generated OpenAPI contract.
    Openapi(OpenapiArgs),
    /// Run the background lifecycle worker.
    Worker(WorkerArgs),
    /// Run the standalone cloudfile-cli binary (auto-discovered).
    Cli(CliPassthroughArgs),
    /// Server-side administrative recovery commands (requires database access).
    Admin(AdminArgs),
    /// Inspect and validate process configuration.
    Config(ConfigArgs),
}

#[derive(Debug, Args)]
struct ConfigArgs {
    #[command(subcommand)]
    command: ConfigCommand,
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Validate environment configuration for a service role.
    Check(ConfigCheckArgs),
    /// Print the environment schema as JSON.
    Schema(ConfigSchemaArgs),
    /// Print generated configuration reference and environment matrix.
    Docs(ConfigOutputArgs),
    /// Print a generated .env example for a profile.
    Example(ConfigExampleArgs),
}

#[derive(Debug, Args)]
struct ConfigCheckArgs {
    /// Service role: api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp or all.
    #[arg(long, default_value = "api")]
    role: String,
    /// Emit the report as JSON.
    #[arg(long)]
    json: bool,
    /// Treat warnings (including unknown CLOUDFILE_* variables) as errors.
    #[arg(long)]
    strict: bool,
}

#[derive(Debug, Args)]
struct ConfigSchemaArgs {
    /// Output format (currently json).
    #[arg(long, default_value = "json")]
    format: String,
    /// Write output to a file instead of stdout.
    #[arg(long, short)]
    output: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct ConfigOutputArgs {
    /// Write output to a file instead of stdout.
    #[arg(long, short)]
    output: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct ConfigExampleArgs {
    /// Profile: dev, prod or test.
    #[arg(long, default_value = "dev")]
    profile: String,
    /// Write output to a file instead of stdout.
    #[arg(long, short)]
    output: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct DbArgs {
    #[command(subcommand)]
    command: DbCommand,
}

#[derive(Debug, Subcommand)]
enum DbCommand {
    /// Run read-only database invariant checks.
    Check(DbCheckArgs),
}

#[derive(Debug, Args)]
struct DbCheckArgs {
    /// Emit the report as machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct AdminArgs {
    #[command(subcommand)]
    command: AdminCommand,
}

#[derive(Debug, Subcommand)]
enum AdminCommand {
    /// Reset a local administrator's TOTP configuration (break-glass).
    ResetTotp {
        #[arg(long)]
        username: String,
        #[arg(long, default_value = "default")]
        tenant: String,
        #[arg(long)]
        reason: String,
    },
}

#[derive(Debug, Args)]
struct CliPassthroughArgs {
    /// Arguments forwarded verbatim to cloudfile-cli.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

#[derive(Debug, Args)]
struct ApiArgs {
    /// Address to bind the HTTP server to (overrides CLOUDFILE_BIND_ADDR).
    #[arg(long)]
    bind: Option<SocketAddr>,
}

#[derive(Debug, Args)]
struct OpenapiArgs {
    /// Write the OpenAPI document to a file instead of stdout.
    #[arg(long, short)]
    output: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct WorkerArgs {
    /// Stable worker identifier shown on task leases (overrides CLOUDFILE_WORKER_ID).
    #[arg(long)]
    worker_id: Option<String>,
    /// Comma-separated task queues to consume (overrides CLOUDFILE_WORKER_QUEUES).
    #[arg(long)]
    queues: Option<String>,
    /// Poll interval when no task is available.
    #[arg(long)]
    poll_ms: Option<u64>,
    /// Interval between expired-upload and quota reconciliation sweeps.
    #[arg(long)]
    sweep_ms: Option<u64>,
    #[arg(long)]
    lease_seconds: Option<u64>,
    #[arg(long)]
    retry_base_ms: Option<u64>,
    #[arg(long)]
    retry_max_ms: Option<u64>,
    /// Run one sweep and drain available tasks, then exit.
    #[arg(long)]
    once: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Api(args) => run_api(args).await?,
        Command::Migrate => run_migrate().await?,
        Command::Db(args) => match args.command {
            DbCommand::Check(args) => run_db_check(args).await?,
        },
        Command::Openapi(args) => write_openapi(args)?,
        Command::Worker(args) => run_worker(args).await?,
        Command::Cli(args) => {
            let code = run_external_cli(&args.args)?;
            if code != 0 {
                std::process::exit(code);
            }
        }
        Command::Admin(args) => match args.command {
            AdminCommand::ResetTotp {
                username,
                tenant,
                reason,
            } => {
                run_reset_totp(&username, &tenant, &reason).await?;
            }
        },
        Command::Config(args) => run_config(args)?,
    }
    Ok(())
}

fn run_config(args: ConfigArgs) -> Result<(), Box<dyn std::error::Error>> {
    match args.command {
        ConfigCommand::Check(args) => {
            let role = ServiceRole::parse(&args.role)
                .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
            let result = if args.strict {
                Config::from_env_strict(role)
            } else {
                Config::from_env(role)
            };
            match result {
                Ok(config) => {
                    if args.json {
                        let report = serde_json::json!({
                            "ok": true,
                            "role": role.as_str(),
                            "errors": [],
                            "warnings": config.warnings,
                        });
                        println!("{}", serde_json::to_string_pretty(&report)?);
                    } else {
                        for warning in &config.warnings {
                            eprintln!("warning: {} {}", warning.variable, warning.message);
                        }
                        println!("configuration valid (role {role})");
                    }
                    Ok(())
                }
                Err(error) => {
                    if args.json {
                        let report = serde_json::json!({
                            "ok": false,
                            "role": role.as_str(),
                            "errors": error.issues(),
                            "warnings": [],
                        });
                        println!("{}", serde_json::to_string_pretty(&report)?);
                    } else {
                        eprint!("{error}");
                    }
                    Err("configuration check failed".into())
                }
            }
        }
        ConfigCommand::Schema(args) => {
            if args.format != "json" {
                return Err(format!(
                    "unsupported config schema format '{}'; expected json",
                    args.format
                )
                .into());
            }
            let document = format!("{}\n", serde_json::to_string_pretty(&schema_entries())?);
            write_config_output(args.output, &document, "config schema")
        }
        ConfigCommand::Docs(args) => {
            write_config_output(args.output, &render_markdown(), "config docs")
        }
        ConfigCommand::Example(args) => {
            let profile = ExampleProfile::parse(&args.profile)
                .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
            write_config_output(args.output, &render_example(profile), "config example")
        }
    }
}

fn write_config_output(
    output: Option<PathBuf>,
    document: &str,
    label: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = output {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, document)?;
        eprintln!("wrote {label} to {}", path.display());
    } else {
        print!("{document}");
    }
    Ok(())
}

/// Locate the standalone `cloudfile-cli` binary:
/// 1. CLOUDFILE_CLI_BIN override;
/// 2. sibling of the current `cloudfile` executable;
/// 3. first matching executable in PATH.
fn find_cloudfile_cli() -> Option<PathBuf> {
    if let Some(path) = env::var_os("CLOUDFILE_CLI_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let binary_name = if cfg!(windows) {
        "cloudfile-cli.exe"
    } else {
        "cloudfile-cli"
    };
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn run_external_cli(args: &[String]) -> Result<i32, Box<dyn std::error::Error>> {
    let Some(binary) = find_cloudfile_cli() else {
        return Err(
            "cloudfile-cli executable not found; build it with `cargo build -p cloudfile-cli` or set CLOUDFILE_CLI_BIN"
                .into(),
        );
    };
    let status = ProcessCommand::new(&binary)
        .args(args)
        .status()
        .map_err(|error| format!("failed to launch {}: {error}", Path::new(&binary).display()))?;
    Ok(status.code().unwrap_or(1))
}

async fn run_api(args: ApiArgs) -> Result<(), Box<dyn std::error::Error>> {
    let runtime_config = Config::from_env(ServiceRole::Api)?;
    init_tracing(runtime_config.server.log_format);
    cloudfile::rate_limit::validate_startup(&runtime_config.rate_limit)
        .await
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;

    let pool = db::connect(runtime_config.database.url.as_str()).await?;
    db::migrate(&pool).await?;
    cloudfile::totp::validate_startup(&pool, &runtime_config.auth.totp)
        .await
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;

    if let (Some(username), Some(password)) = (
        runtime_config.auth.bootstrap.admin_username.as_deref(),
        runtime_config.auth.bootstrap.admin_password.as_ref(),
    ) {
        let tenant_slug = runtime_config.auth.bootstrap.tenant_slug.as_str();
        let tenant_name = runtime_config.auth.bootstrap.tenant_name.as_str();
        let admin = identity::bootstrap_local_admin(
            &pool,
            tenant_slug.trim(),
            tenant_name.trim(),
            username.trim(),
            password.as_str(),
        )
        .await?;
        tracing::info!(user_id = %admin.id, "local administrator is ready");
    }

    let oidc = match OidcConfig::from_settings(&runtime_config.auth.oidc) {
        Some(config) => {
            let provider = configure_provider(&pool, &config).await?;
            tracing::info!(
                provider = %provider.slug,
                issuer = %provider.issuer,
                "OIDC provider configured"
            );
            Some(std::sync::Arc::new(OidcService::new(config)?))
        }
        None => None,
    };

    let storage = S3Storage::new(runtime_config.storage.to_s3_config());
    storage.ensure_bucket().await?;
    let configured_bind: SocketAddr = runtime_config.server.bind.parse()?;
    let bind = args.bind.unwrap_or(configured_bind);
    let state = AppState::from_config(runtime_config, pool, storage).with_oidc(oidc);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(
        address = %listener.local_addr()?,
        instance_id = %state.instance_id(),
        "cloudfile API listening"
    );

    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    Ok(())
}

async fn run_worker(args: WorkerArgs) -> Result<(), Box<dyn std::error::Error>> {
    let runtime_config = Config::from_env(ServiceRole::Worker)?;
    init_tracing(runtime_config.server.log_format);
    let pool = db::connect(runtime_config.database.url.as_str()).await?;
    db::migrate(&pool).await?;
    let storage = S3Storage::new(runtime_config.storage.to_s3_config());
    storage.ensure_bucket().await?;

    let process = &runtime_config.worker;
    let queues_raw = args.queues.unwrap_or_else(|| process.queues.clone());
    let queues: Vec<String> = queues_raw
        .split(',')
        .map(str::trim)
        .filter(|queue| !queue.is_empty())
        .map(str::to_owned)
        .collect();
    let queues = if queues.is_empty() {
        vec!["cleanup".to_owned()]
    } else {
        queues
    };
    let worker_id = args
        .worker_id
        .or_else(|| process.worker_id.clone())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("worker-{}", Uuid::now_v7()));
    let poll_ms = args.poll_ms.unwrap_or(process.poll_ms);
    let sweep_ms = args.sweep_ms.unwrap_or(process.sweep_ms);
    let lease_seconds = args.lease_seconds.unwrap_or(process.lease_seconds);
    let retry_base_ms = args.retry_base_ms.unwrap_or(process.retry_base_ms);
    let retry_max_ms = args.retry_max_ms.unwrap_or(process.retry_max_ms);
    let config = WorkerConfig {
        worker_id,
        queues,
        lease: Duration::from_secs(lease_seconds.max(1)),
        retry_base_delay: Duration::from_millis(retry_base_ms),
        retry_max_delay: Duration::from_millis(retry_max_ms.max(retry_base_ms)),
        sweep_batch: 100,
        webhook_allow_private_networks: runtime_config.webhook.allow_private_networks,
    };
    tracing::info!(
        worker_id = %config.worker_id,
        queues = ?config.queues,
        "cloudfile worker starting"
    );
    let domain = WorkerDomainConfig::from_config(&runtime_config);
    let worker = Worker::new(pool, storage, config).with_domain_config(domain);
    if args.once {
        let summary = worker.sweep().await?;
        let processed = worker.run_until_idle().await?;
        tracing::info!(
            expired_uploads = summary.expired_uploads,
            quota_drifts = summary.quota_drifts,
            processed_tasks = processed,
            "worker one-shot pass finished"
        );
        return Ok(());
    }
    worker
        .run_forever(
            Duration::from_millis(poll_ms.max(10)),
            Duration::from_millis(sweep_ms.max(10)),
            shutdown_signal(),
        )
        .await?;
    Ok(())
}

async fn run_reset_totp(
    username: &str,
    tenant: &str,
    reason: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let runtime_config = Config::from_env(ServiceRole::AdminResetTotp)?;
    init_tracing(runtime_config.server.log_format);
    let pool = db::connect(runtime_config.database.url.as_str()).await?;
    db::migrate(&pool).await?;
    let user_id = cloudfile::totp::break_glass_reset(&pool, tenant, username, reason)
        .await
        .map_err(|error| format!("TOTP reset failed: {error:?}"))?;
    tracing::info!(%user_id, username, tenant, "break-glass TOTP reset completed");
    eprintln!("TOTP reset completed for {username} ({user_id})");
    Ok(())
}

async fn run_migrate() -> Result<(), Box<dyn std::error::Error>> {
    let runtime_config = Config::from_env(ServiceRole::Migrate)?;
    init_tracing(runtime_config.server.log_format);
    let pool = db::connect(runtime_config.database.url.as_str()).await?;
    db::migrate(&pool).await?;
    Ok(())
}

async fn run_db_check(args: DbCheckArgs) -> Result<(), Box<dyn std::error::Error>> {
    let runtime_config = Config::from_env(ServiceRole::DbCheck)?;
    if !args.json {
        init_tracing(runtime_config.server.log_format);
    }
    let pool = db::connect(runtime_config.database.url.as_str()).await?;
    let report = cloudfile::integrity::check_database(&pool).await?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report.render_text());
    }
    if !report.ok {
        return Err("database integrity check failed".into());
    }
    Ok(())
}

fn write_openapi(args: OpenapiArgs) -> Result<(), Box<dyn std::error::Error>> {
    let document = format!(
        "{}\n",
        serde_json::to_string_pretty(&openapi::openapi_spec())?
    );
    if let Some(path) = args.output {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, document)?;
        eprintln!("wrote OpenAPI contract to {}", path.display());
    } else {
        print!("{document}");
    }
    Ok(())
}

fn init_tracing(log_format: LogFormat) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("cloudfile=info,tower_http=info"));
    if matches!(log_format, LogFormat::Json) {
        tracing_subscriber::fmt()
            .json()
            .with_env_filter(filter)
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}
