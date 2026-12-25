#![forbid(unsafe_code)]

use std::{net::SocketAddr, time::Duration};

use cloudfile_dav::{handlers::DavState, router, settings::DavSettings};
use cloudfile_storage::{S3Config, S3Storage};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    let pool = cloudfile::db::connect_from_env().await?;
    cloudfile::db::migrate(&pool).await?;
    let storage = S3Storage::new(S3Config::from_env()?);
    storage.ensure_bucket().await?;
    let settings = DavSettings::from_env();
    let bind: SocketAddr = settings.bind.parse()?;
    let state = DavState::new(pool, storage, settings);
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

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info"));
    if std::env::var("CLOUDFILE_LOG_FORMAT")
        .map(|value| value.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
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
