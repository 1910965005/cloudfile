use sqlx::{
    PgPool,
    migrate::Migrator,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{str::FromStr, time::Duration};
use tracing::info;

use crate::config::DatabaseConfig;

/// Embedded migrations, shipped with the binary.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub async fn connect(config: &DatabaseConfig) -> Result<PgPool, sqlx::Error> {
    let options = PgConnectOptions::from_str(config.url.as_str())?.application_name("cloudfile");
    let idle_timeout = format!("{}s", config.idle_in_transaction_timeout_seconds.max(1));
    PgPoolOptions::new()
        .max_connections(config.max_connections.max(1))
        .acquire_timeout(Duration::from_secs(config.acquire_timeout_seconds.max(1)))
        .after_connect(move |connection, _meta| {
            let idle_timeout = idle_timeout.clone();
            Box::pin(async move {
                let _: String = sqlx::query_scalar(
                    "SELECT set_config('idle_in_transaction_session_timeout', $1, false)",
                )
                .bind(&idle_timeout)
                .fetch_one(&mut *connection)
                .await?;
                Ok(())
            })
        })
        .connect_with(options)
        .await
}

/// Apply pending migrations. Safe to call from every API start; SQLx records
/// applied versions in `_sqlx_migrations`.
pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    MIGRATOR.run(pool).await?;
    info!("database migrations are up to date");
    Ok(())
}
