use std::time::Duration;

use cloudfile::{
    config::{DatabaseConfig, SecretString},
    db,
};

#[tokio::test]
async fn db_connect_applies_pool_configuration_and_transaction_guard() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL is set for integration tests");
    let config = DatabaseConfig {
        url: SecretString::new(url),
        max_connections: 3,
        acquire_timeout_seconds: 2,
        idle_in_transaction_timeout_seconds: 1,
    };
    let pool = db::connect(&config)
        .await
        .expect("connect with custom config");
    let timeout: String = sqlx::query_scalar("SHOW idle_in_transaction_session_timeout")
        .fetch_one(&pool)
        .await
        .expect("session setting");
    assert_eq!(timeout, "1s");

    // A transaction left idle without external I/O protection is terminated by
    // PostgreSQL itself after the configured timeout.
    tokio::time::timeout(Duration::from_secs(6), async {
        let mut tx = pool.begin().await.expect("begin");
        let _: i32 = sqlx::query_scalar("SELECT 1")
            .fetch_one(&mut *tx)
            .await
            .expect("initial query");
        tokio::time::sleep(Duration::from_millis(1600)).await;
        let result: Result<i32, _> = sqlx::query_scalar("SELECT 1").fetch_one(&mut *tx).await;
        assert!(
            result.is_err(),
            "idle-in-transaction session must be terminated by the guard"
        );
    })
    .await
    .expect("guard test completes");
}
