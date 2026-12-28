#![forbid(unsafe_code)]

use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use cloudfile::{
    config::{Config, LogFormat, ServiceRole},
    db,
};
use cloudfile_preview::{PreviewWorker, PreviewWorkerConfig};
use cloudfile_storage::S3Storage;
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
    #[arg(long)]
    worker_id: Option<String>,
    #[arg(long)]
    poll_ms: Option<u64>,
    #[arg(long)]
    lease_seconds: Option<u64>,
    #[arg(long)]
    retry_base_ms: Option<u64>,
    #[arg(long)]
    retry_max_ms: Option<u64>,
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
    let runtime_config = Config::from_env(ServiceRole::PreviewWorker)?;
    init_tracing(runtime_config.server.log_format);
    let pool = db::connect(runtime_config.database.url.as_str()).await?;
    db::migrate(&pool).await?;
    let storage = S3Storage::new(runtime_config.storage.to_s3_config());
    storage.ensure_bucket().await?;
    let process = &runtime_config.preview_worker;
    let poll_ms = args.poll_ms.unwrap_or(process.poll_ms);
    let lease_seconds = args.lease_seconds.unwrap_or(process.lease_seconds);
    let retry_base_ms = args.retry_base_ms.unwrap_or(process.retry_base_ms);
    let retry_max_ms = args.retry_max_ms.unwrap_or(process.retry_max_ms);
    let config = PreviewWorkerConfig {
        worker_id: args
            .worker_id
            .or_else(|| process.worker_id.clone())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| format!("preview-worker-{}", Uuid::now_v7())),
        lease: Duration::from_secs(lease_seconds.max(1)),
        retry_base_delay: Duration::from_millis(retry_base_ms),
        retry_max_delay: Duration::from_millis(retry_max_ms.max(retry_base_ms)),
        pack_settings: runtime_config.preview.pack,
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
        .run_forever(Duration::from_millis(poll_ms.max(10)), shutdown_signal())
        .await?;
    Ok(())
}

fn init_tracing(log_format: LogFormat) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("cloudfile_preview=info,cloudfile=info"));
    if matches!(log_format, LogFormat::Json) {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
