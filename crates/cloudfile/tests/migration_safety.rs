use cloudfile::db::MIGRATOR;
use sqlx::PgPool;

const V052_SEED: &str = include_str!("fixtures/v052_seed.sql");
const V052_BASELINE_VERSION: i64 = 17;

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
        entries.push(format!("constraint|{table}|{name}|{kind}|{definition}"));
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

    let extensions: Vec<(String, String)> =
        sqlx::query_as("SELECT extname, extversion FROM pg_extension ORDER BY extname")
            .fetch_all(pool)
            .await
            .expect("extension metadata");
    for (name, version) in extensions {
        entries.push(format!("extension|{name}|{version}"));
    }

    entries.sort();
    entries
}

macro_rules! assert_seeded_counts {
    ($pool:expr, $(($table:literal, $expected:expr)),+ $(,)?) => {
        $(
            let count: i64 = sqlx::query_scalar(concat!("SELECT count(*) FROM ", $table))
                .fetch_one($pool)
                .await
                .unwrap_or_else(|error| panic!("count {}: {error}", $table));
            assert_eq!(count, $expected, "row count changed for {}", $table);
        )+
    };
}

async fn seed_is_preserved(pool: &PgPool) {
    assert_seeded_counts!(
        pool,
        ("tenant", 1),
        ("app_user", 2),
        ("local_credential", 1),
        ("team", 1),
        ("team_member", 2),
        ("space", 3),
        ("space_member", 4),
        ("space_quota", 3),
        ("blob", 3),
        ("node", 4),
        ("file_version", 2),
        ("upload_session", 1),
        ("quota_ledger", 1),
        ("share_link", 1),
        ("share_access_session", 1),
        ("node_grant", 1),
        ("space_sync_state", 1),
        ("sync_change", 1),
        ("audit_log", 1),
        ("task", 1),
        ("webhook", 1),
        ("webhook_delivery", 1),
        ("file_request", 1),
        ("file_request_upload", 1),
        ("preview_pack", 1),
        ("preview_asset", 1),
        ("dav_lock", 1),
        ("oidc_provider", 1),
        ("external_identity", 1),
        ("oidc_login_flow", 1),
        ("user_session", 1),
        ("api_token", 1),
        ("cli_device_auth", 1),
        ("user_totp", 1),
        ("user_totp_recovery_code", 1),
        ("mfa_challenge", 1),
        ("copy_job", 1),
        ("trash_batch", 1),
        ("trash_batch_item", 1),
    );

    let name: String = sqlx::query_scalar(
        "SELECT name FROM node WHERE kind = 'file' AND id = '019b0000-0000-7000-8000-000000000061'",
    )
    .fetch_one(pool)
    .await
    .expect("seeded file");
    assert_eq!(name, "report.txt");

    let node_rows: Vec<(String, String, Option<uuid::Uuid>, Option<String>)> =
        sqlx::query_as("SELECT id::text, kind, parent_id, name FROM node ORDER BY id")
            .fetch_all(pool)
            .await
            .expect("seeded nodes");
    assert_eq!(node_rows.len(), 4);
    let file_node = node_rows
        .iter()
        .find(|row| row.0 == "019b0000-0000-7000-8000-000000000061")
        .expect("seeded file node");
    assert_eq!(file_node.1, "file");
    assert_eq!(
        file_node.2.map(|value| value.to_string()).as_deref(),
        Some("019b0000-0000-7000-8000-000000000041")
    );
    assert_eq!(file_node.3.as_deref(), Some("report.txt"));
    let folder_node = node_rows
        .iter()
        .find(|row| row.0 == "019b0000-0000-7000-8000-000000000041")
        .expect("seeded folder node");
    assert_eq!(folder_node.1, "folder");
    assert_eq!(folder_node.3.as_deref(), Some("Docs"));
    let file_size: Option<i64> = sqlx::query_scalar(
        "SELECT size_bytes FROM node WHERE id = '019b0000-0000-7000-8000-000000000061'",
    )
    .fetch_one(pool)
    .await
    .expect("seeded node size");
    assert_eq!(file_size, Some(12));
    let trashed_batch: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT trash_batch FROM node WHERE id = '019b0000-0000-7000-8000-000000000062'",
    )
    .fetch_one(pool)
    .await
    .expect("seeded trashed node batch");
    assert_eq!(
        trashed_batch.map(|value| value.to_string()).as_deref(),
        Some("019b0000-0000-7000-8000-000000000094")
    );

    let file_id = uuid::Uuid::parse_str("019b0000-0000-7000-8000-000000000061").expect("file id");
    let folder_id =
        uuid::Uuid::parse_str("019b0000-0000-7000-8000-000000000041").expect("folder id");
    let version_node: uuid::Uuid = sqlx::query_scalar(
        "SELECT node_id FROM file_version WHERE id = '019b0000-0000-7000-8000-000000000071'",
    )
    .fetch_one(pool)
    .await
    .expect("version node");
    assert_eq!(version_node, file_id);
    let share_node: uuid::Uuid = sqlx::query_scalar(
        "SELECT node_id FROM share_link WHERE id = '019b0000-0000-7000-8000-000000000081'",
    )
    .fetch_one(pool)
    .await
    .expect("share node");
    assert_eq!(share_node, file_id);
    let grant_node: uuid::Uuid = sqlx::query_scalar(
        "SELECT node_id FROM node_grant WHERE id = '019b0000-0000-7000-8000-000000000083'",
    )
    .fetch_one(pool)
    .await
    .expect("grant node");
    assert_eq!(grant_node, folder_id);
    let request_node: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT node_id FROM file_request WHERE id = '019b0000-0000-7000-8000-000000000087'",
    )
    .fetch_one(pool)
    .await
    .expect("file request node");
    assert_eq!(request_node, Some(folder_id));
    let lock_node: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT node_id FROM dav_lock WHERE id = '019b0000-0000-7000-8000-000000000097'",
    )
    .fetch_one(pool)
    .await
    .expect("dav lock node");
    assert_eq!(lock_node, Some(file_id));
    let copy_source: uuid::Uuid = sqlx::query_scalar(
        "SELECT source_node_id FROM copy_job WHERE id = '019b0000-0000-7000-8000-000000000093'",
    )
    .fetch_one(pool)
    .await
    .expect("copy source node");
    assert_eq!(copy_source, folder_id);
    let sync_kind: String = sqlx::query_scalar(
        "SELECT kind FROM sync_change WHERE space_id = '019b0000-0000-7000-8000-000000000031' AND seq = 1",
    )
    .fetch_one(pool)
    .await
    .expect("sync kind");
    assert_eq!(sync_kind, "file");
    let trash_kind: String = sqlx::query_scalar(
        "SELECT kind FROM trash_batch_item WHERE batch_id = '019b0000-0000-7000-8000-000000000094' AND position = 0",
    )
    .fetch_one(pool)
    .await
    .expect("trash kind");
    assert_eq!(trash_kind, "file");

    let legacy_tables: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM pg_class \
         WHERE relname IN ('file', 'folder') AND relkind = 'r'",
    )
    .fetch_one(pool)
    .await
    .expect("legacy table count");
    assert_eq!(legacy_tables, 0);
    let legacy_triggers: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM pg_trigger \
         WHERE tgname IN ('node_sync_folder_trigger', 'node_sync_file_trigger', \
                          'node_sync_legacy_trigger')",
    )
    .fetch_one(pool)
    .await
    .expect("legacy trigger count");
    assert_eq!(legacy_triggers, 0);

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
        .run_to(V052_BASELINE_VERSION, &pool)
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
    MIGRATOR.run(&pool).await.expect("fresh migration run");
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
    for (index, result) in [results.0, results.1, results.2, results.3]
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
