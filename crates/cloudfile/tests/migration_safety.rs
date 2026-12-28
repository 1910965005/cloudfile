use cloudfile::db::MIGRATOR;
use sqlx::PgPool;

const V052_SEED: &str = include_str!("fixtures/v052_seed.sql");
const V052_BASELINE_VERSION: i64 = 17;

const SEEDED_TABLES: &[&str] = &[
    "tenant",
    "app_user",
    "local_credential",
    "team",
    "team_member",
    "space",
    "space_member",
    "space_quota",
    "blob",
    "folder",
    "file",
    "file_version",
    "upload_session",
    "quota_ledger",
    "share_link",
    "share_access_session",
    "node_grant",
    "space_sync_state",
    "sync_change",
    "audit_log",
    "task",
    "webhook",
    "webhook_delivery",
    "file_request",
    "file_request_upload",
    "preview_pack",
    "preview_asset",
    "dav_lock",
    "oidc_provider",
    "external_identity",
    "oidc_login_flow",
    "user_session",
    "api_token",
    "cli_device_auth",
    "user_totp",
    "user_totp_recovery_code",
    "mfa_challenge",
    "copy_job",
    "trash_batch",
    "trash_batch_item",
];

async fn schema_snapshot(pool: &PgPool) -> Vec<String> {
    let mut entries = Vec::new();

    let columns: Vec<(String, String, String, bool, Option<String>)> = sqlx::query_as(
        "SELECT c.relname, a.attname, format_type(a.atttypid, a.atttypmod), \
                a.attnotnull, pg_get_expr(d.adbin, d.adrelid) \
         FROM pg_class c \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         JOIN pg_attribute a ON a.attrelid = c.oid \
         LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') \
           AND a.attnum > 0 AND NOT a.attisdropped \
         ORDER BY c.relname, a.attnum",
    )
    .fetch_all(pool)
    .await
    .expect("column metadata");
    for (table, column, data_type, not_null, default) in columns {
        entries.push(format!(
            "column|{table}|{column}|{data_type}|{not_null}|{}",
            default.unwrap_or_default()
        ));
    }

    let constraints: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT c.relname, con.conname, con.contype::text, pg_get_constraintdef(con.oid) \
         FROM pg_constraint con \
         JOIN pg_class c ON c.oid = con.conrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' \
         ORDER BY c.relname, con.conname",
    )
    .fetch_all(pool)
    .await
    .expect("constraint metadata");
    for (table, name, kind, definition) in constraints {
        entries.push(format!(
            "constraint|{table}|{name}|{kind}|{definition}"
        ));
    }

    let indexes: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT tablename, indexname, indexdef \
         FROM pg_indexes WHERE schemaname = 'public' \
         ORDER BY tablename, indexname",
    )
    .fetch_all(pool)
    .await
    .expect("index metadata");
    for (table, name, definition) in indexes {
        entries.push(format!("index|{table}|{name}|{definition}"));
    }

    let extensions: Vec<(String, String)> = sqlx::query_as(
        "SELECT extname, extversion FROM pg_extension ORDER BY extname",
    )
    .fetch_all(pool)
    .await
    .expect("extension metadata");
    for (name, version) in extensions {
        entries.push(format!("extension|{name}|{version}"));
    }

    entries.sort();
    entries
}

async fn seed_is_preserved(pool: &PgPool) {
    for table in SEEDED_TABLES {
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
            .fetch_one(pool)
            .await
            .unwrap_or_else(|error| panic!("count {table}: {error}"));
        assert!(count > 0, "seed table {table} became empty after upgrade");
    }

    let name: String = sqlx::query_scalar(
        "SELECT name FROM file WHERE id = '019b0000-0000-7000-8000-000000000061'",
    )
    .fetch_one(pool)
    .await
    .expect("seeded file");
    assert_eq!(name, "report.txt");

    let pinned: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT pinned_version_id FROM share_link \
         WHERE id = '019b0000-0000-7000-8000-000000000081'",
    )
    .fetch_one(pool)
    .await
    .expect("seeded share link");
    assert_eq!(
        pinned.map(|value| value.to_string()).as_deref(),
        Some("019b0000-0000-7000-8000-000000000071")
    );
}

#[sqlx::test(migrations = false)]
async fn upgrade_from_v052_preserves_data_matches_fresh_and_is_idempotent(pool: PgPool) {
    let migration_count = MIGRATOR.iter().count();
    assert!(
        migration_count >= V052_BASELINE_VERSION as usize,
        "MIGRATOR must include the v0.5.2 baseline migrations"
    );

    MIGRATOR
        .run_to(&pool, V052_BASELINE_VERSION)
        .await
        .expect("apply v0.5.2 baseline migrations");
    sqlx::raw_sql(V052_SEED)
        .execute(&pool)
        .await
        .expect("load v0.5.2 seed");

    MIGRATOR
        .run(&pool)
        .await
        .expect("upgrade v0.5.2 schema to latest");
    seed_is_preserved(&pool).await;

    let upgraded_schema = schema_snapshot(&pool).await;
    let applied_after_upgrade: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .expect("migration count");
    assert_eq!(applied_after_upgrade as usize, migration_count);

    // Re-running migrations is a no-op for both data and schema.
    MIGRATOR
        .run(&pool)
        .await
        .expect("re-run migrations is idempotent");
    assert_eq!(
        schema_snapshot(&pool).await,
        upgraded_schema,
        "idempotent migration run changed schema"
    );
    seed_is_preserved(&pool).await;

    // Build a fresh database schema and prove it matches the upgraded schema.
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&pool)
        .await
        .expect("drop public schema for fresh install comparison");
    sqlx::query("CREATE SCHEMA public")
        .execute(&pool)
        .await
        .expect("recreate public schema");
    MIGRATOR
        .run(&pool)
        .await
        .expect("fresh migration run");
    let fresh_schema = schema_snapshot(&pool).await;
    assert_eq!(
        fresh_schema, upgraded_schema,
        "fresh install schema differs from upgraded v0.5.2 schema"
    );
}

#[sqlx::test(migrations = false)]
async fn concurrent_migrators_are_serialized_by_database_lock(pool: PgPool) {
    let results = tokio::join!(
        MIGRATOR.run(&pool),
        MIGRATOR.run(&pool),
        MIGRATOR.run(&pool),
        MIGRATOR.run(&pool)
    );
    for (index, result) in [
        results.0, results.1, results.2, results.3,
    ]
    .into_iter()
    .enumerate()
    {
        result.unwrap_or_else(|error| panic!("migrator {index} failed: {error}"));
    }

    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .expect("migration count");
    assert_eq!(applied as usize, MIGRATOR.iter().count());

    let tenant_table_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('public.tenant') IS NOT NULL")
            .fetch_one(&pool)
            .await
            .expect("lookup tenant table");
    assert!(tenant_table_exists);
}
