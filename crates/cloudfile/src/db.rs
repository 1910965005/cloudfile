use sqlx::{
    PgPool,
    migrate::Migrator,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{str::FromStr, time::Duration};
use tracing::info;

/// Embedded migrations, shipped with the binary.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Connect to PostgreSQL using `CLOUDFILE_DATABASE_URL` / `DATABASE_URL`.
pub async fn connect_from_env() -> Result<PgPool, sqlx::Error> {
    let url = std::env::var("CLOUDFILE_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .map_err(|_| {
            sqlx::Error::Configuration("DATABASE_URL is not configured".to_owned().into())
        })?;
    connect(&url).await
}

pub async fn connect(url: &str) -> Result<PgPool, sqlx::Error> {
    let options = PgConnectOptions::from_str(url)?.application_name("cloudfile");
    PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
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
