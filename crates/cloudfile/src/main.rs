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
    config::{Config, ServiceRole, schema_entries},
    db, identity,
    oidc::{OidcConfig, OidcService, configure_provider},
    openapi, router,
    state::AppState,
    worker::{Worker, WorkerConfig},
};
use cloudfile_storage::{S3Config, S3Storage};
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
    /// Address to bind the HTTP server to.
    #[arg(long, env = "CLOUDFILE_BIND_ADDR", default_value = "127.0.0.1:8080")]
    bind: SocketAddr,
}

#[derive(Debug, Args)]
struct OpenapiArgs {
    /// Write the OpenAPI document to a file instead of stdout.
    #[arg(long, short)]
    output: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct WorkerArgs {
    /// Stable worker identifier shown on task leases.
    #[arg(long, env = "CLOUDFILE_WORKER_ID")]
    worker_id: Option<String>,
    /// Comma-separated task queues to consume.
    #[arg(long, env = "CLOUDFILE_WORKER_QUEUES", default_value = "cleanup")]
    queues: String,
    /// Poll interval when no task is available.
    #[arg(long, env = "CLOUDFILE_WORKER_POLL_MS", default_value_t = 1000)]
    poll_ms: u64,
    /// Interval between expired-upload and quota reconciliation sweeps.
    #[arg(long, env = "CLOUDFILE_WORKER_SWEEP_MS", default_value_t = 60_000)]
    sweep_ms: u64,
    #[arg(long, env = "CLOUDFILE_WORKER_LEASE_SECONDS", default_value_t = 60)]
    lease_seconds: u64,
    #[arg(long, env = "CLOUDFILE_WORKER_RETRY_BASE_MS", default_value_t = 5000)]
    retry_base_ms: u64,
    #[arg(long, env = "CLOUDFILE_WORKER_RETRY_MAX_MS", default_value_t = 300_000)]
    retry_max_ms: u64,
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
            let document = format!(
                "{}\n",
                serde_json::to_string_pretty(&schema_entries())?
            );
            if let Some(path) = args.output {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&path, document)?;
                eprintln!("wrote config schema to {}", path.display());
            } else {
                print!("{document}");
            }
            Ok(())
        }
    }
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
    init_tracing();
    cloudfile::rate_limit::validate_startup_config()
        .await
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;

    let pool = db::connect_from_env().await?;
    db::migrate(&pool).await?;
    cloudfile::totp::validate_startup(&pool)
        .await
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;

    if let (Ok(username), Ok(password)) = (
        std::env::var("CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME"),
        std::env::var("CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD"),
    ) && !username.trim().is_empty()
        && !password.is_empty()
    {
        let tenant_slug = std::env::var("CLOUDFILE_BOOTSTRAP_TENANT_SLUG")
            .unwrap_or_else(|_| "default".to_owned());
        let tenant_name = std::env::var("CLOUDFILE_BOOTSTRAP_TENANT_NAME")
            .unwrap_or_else(|_| "Default tenant".to_owned());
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

    let oidc = match OidcConfig::from_env()? {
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

    let storage = S3Storage::new(S3Config::from_env()?);
    storage.ensure_bucket().await?;

    let state = AppState::with_dependencies(pool, storage).with_oidc(oidc);
    let listener = tokio::net::TcpListener::bind(args.bind).await?;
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
    init_tracing();
    let pool = db::connect_from_env().await?;
    db::migrate(&pool).await?;
    let storage = S3Storage::new(S3Config::from_env()?);
    storage.ensure_bucket().await?;

    let queues: Vec<String> = args
        .queues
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
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("worker-{}", Uuid::now_v7()));
    let config = WorkerConfig {
        worker_id,
        queues,
        lease: Duration::from_secs(args.lease_seconds.max(1)),
        retry_base_delay: Duration::from_millis(args.retry_base_ms),
        retry_max_delay: Duration::from_millis(args.retry_max_ms.max(args.retry_base_ms)),
        sweep_batch: 100,
        webhook_allow_private_networks: cloudfile::webhook::allow_private_networks_from_env(),
    };
    tracing::info!(
        worker_id = %config.worker_id,
        queues = ?config.queues,
        "cloudfile worker starting"
    );
    let worker = Worker::new(pool, storage, config);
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
            Duration::from_millis(args.poll_ms.max(10)),
            Duration::from_millis(args.sweep_ms.max(10)),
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
    init_tracing();
    let pool = db::connect_from_env().await?;
    db::migrate(&pool).await?;
    let user_id = cloudfile::totp::break_glass_reset(&pool, tenant, username, reason)
        .await
        .map_err(|error| format!("TOTP reset failed: {error:?}"))?;
    tracing::info!(%user_id, username, tenant, "break-glass TOTP reset completed");
    eprintln!("TOTP reset completed for {username} ({user_id})");
    Ok(())
}

async fn run_migrate() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    let pool = db::connect_from_env().await?;
    db::migrate(&pool).await?;
    Ok(())
}

async fn run_db_check(args: DbCheckArgs) -> Result<(), Box<dyn std::error::Error>> {
    if !args.json {
        init_tracing();
    }
    let pool = db::connect_from_env().await?;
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

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("cloudfile=info,tower_http=info"));
    let json_logs = std::env::var("CLOUDFILE_LOG_FORMAT").is_ok_and(|value| value == "json");

    if json_logs {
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
