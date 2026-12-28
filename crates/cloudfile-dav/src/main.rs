#![forbid(unsafe_code)]

use std::{net::SocketAddr, time::Duration};

use cloudfile::config::{Config, LogFormat, ServiceRole};
use cloudfile_dav::{handlers::DavState, router, settings::DavSettings};
use cloudfile_storage::S3Storage;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env(ServiceRole::Dav)?;
    init_tracing(config.server.log_format);
    let pool = cloudfile::db::connect(config.database.url.as_str()).await?;
    cloudfile::db::migrate(&pool).await?;
    let storage = S3Storage::new(config.storage.to_s3_config());
    storage.ensure_bucket().await?;
    let settings = DavSettings::from_config(&config.dav);
    let bind: SocketAddr = settings.bind.parse()?;
    let state = DavState::new(pool, storage, settings).with_upload_settings(config.upload);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(
        address = %listener.local_addr()?,
        "cloudfile-dav listening"
    );
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

fn init_tracing(log_format: LogFormat) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info"));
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
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
}
