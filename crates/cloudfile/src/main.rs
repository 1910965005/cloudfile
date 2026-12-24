#![forbid(unsafe_code)]

use std::{net::SocketAddr, path::PathBuf};

use clap::{Args, Parser, Subcommand};
use cloudfile::{
    db, identity,
    oidc::{OidcConfig, OidcService, configure_provider},
    openapi, router,
    state::AppState,
};
use cloudfile_storage::{S3Config, S3Storage};
use tracing_subscriber::EnvFilter;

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
    /// Print or write the generated OpenAPI contract.
    Openapi(OpenapiArgs),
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

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Api(args) => run_api(args).await?,
        Command::Migrate => run_migrate().await?,
        Command::Openapi(args) => write_openapi(args)?,
    }
    Ok(())
}

async fn run_api(args: ApiArgs) -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();

    let pool = db::connect_from_env().await?;
    db::migrate(&pool).await?;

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

    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn run_migrate() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    let pool = db::connect_from_env().await?;
    db::migrate(&pool).await?;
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
