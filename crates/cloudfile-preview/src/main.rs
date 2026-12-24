#![forbid(unsafe_code)]

use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use cloudfile::{db, preview::PreviewPackSettings};
use cloudfile_preview::{PreviewWorker, PreviewWorkerConfig, storage_from_env};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(
    name = "cloudfile-preview",
    version,
    about = "Isolated preview worker for cloudfile derived thumbnails"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the preview generation and cleanup worker.
    Worker(WorkerArgs),
}

#[derive(Debug, Args)]
struct WorkerArgs {
    #[arg(long, env = "CLOUDFILE_PREVIEW_WORKER_ID")]
    worker_id: Option<String>,
    #[arg(long, env = "CLOUDFILE_PREVIEW_POLL_MS", default_value_t = 1000)]
    poll_ms: u64,
    #[arg(long, env = "CLOUDFILE_PREVIEW_LEASE_SECONDS", default_value_t = 120)]
    lease_seconds: u64,
    #[arg(long, env = "CLOUDFILE_PREVIEW_RETRY_BASE_MS", default_value_t = 5000)]
    retry_base_ms: u64,
    #[arg(
        long,
        env = "CLOUDFILE_PREVIEW_RETRY_MAX_MS",
        default_value_t = 300_000
    )]
    retry_max_ms: u64,
    /// Drain available preview tasks once and exit.
    #[arg(long)]
    once: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Worker(args) => run_worker(args).await?,
    }
    Ok(())
}

async fn run_worker(args: WorkerArgs) -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    let pool = db::connect_from_env().await?;
    db::migrate(&pool).await?;
    let storage = storage_from_env()?;
    storage.ensure_bucket().await?;
    let config = PreviewWorkerConfig {
        worker_id: args
            .worker_id
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| format!("preview-worker-{}", Uuid::now_v7())),
        lease: Duration::from_secs(args.lease_seconds.max(1)),
        retry_base_delay: Duration::from_millis(args.retry_base_ms),
        retry_max_delay: Duration::from_millis(args.retry_max_ms.max(args.retry_base_ms)),
        pack_settings: PreviewPackSettings::from_env(),
    };
    tracing::info!(
        worker_id = %config.worker_id,
        "cloudfile preview worker starting"
    );
    let worker = PreviewWorker::new(pool, storage, config);
    if args.once {
        let processed = worker.run_until_idle().await?;
        tracing::info!(
            processed_tasks = processed,
            "preview worker one-shot pass finished"
        );
        return Ok(());
    }
    worker
        .run_forever(
            Duration::from_millis(args.poll_ms.max(10)),
            shutdown_signal(),
        )
        .await?;
    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("cloudfile_preview=info,cloudfile=info"));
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
    tracing::info!("preview worker shutdown signal received");
}
