use cloudfile::db::MIGRATOR;
use sqlx::PgPool;
use uuid::Uuid;

const V052_SEED: &str = include_str!("fixtures/v052_seed.sql");

async fn seed_workspace(pool: &PgPool) -> (Uuid, Uuid, Uuid) {
    let tenant = Uuid::now_v7();
    let user = Uuid::now_v7();
    let space = Uuid::now_v7();
    sqlx::query("INSERT INTO tenant (id, slug, name) VALUES ($1, $2, $3)")
        .bind(tenant)
        .bind(format!("t-{}", &tenant.to_string()[..8]))
        .bind("Tenant")
        .execute(pool)
        .await
        .expect("tenant");
    sqlx::query(
        "INSERT INTO app_user (id, tenant_id, display_name, status) VALUES ($1, $2, $3, 'active')",
    )
    .bind(user)
    .bind(tenant)
    .bind("User")
    .execute(pool)
    .await
    .expect("user");
    sqlx::query(
        "INSERT INTO space (id, tenant_id, name, kind, owner_user_id, created_by) \
         VALUES ($1, $2, 'Personal', 'personal', $3, $3)",
    )
    .bind(space)
    .bind(tenant)
    .bind(user)
    .execute(pool)
    .await
    .expect("space");
    (tenant, user, space)
}

#[sqlx::test(migrations = "./migrations")]
async fn final_node_schema_enforces_kind_parent_name_and_removes_legacy_tables(pool: PgPool) {
    let (tenant, user, space) = seed_workspace(&pool).await;
    let folder_id = Uuid::now_v7();
    let file_id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, created_by) \
         VALUES ($1, $2, $3, NULL, 'folder', 'Docs', $4)",
    )
    .bind(folder_id)
    .bind(tenant)
    .bind(space)
    .bind(user)
    .execute(&pool)
    .await
    .expect("node folder insert");

    sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, size_bytes, created_by) \
         VALUES ($1, $2, $3, $4, 'file', 'a.txt', 5, $5)",
    )
    .bind(file_id)
    .bind(tenant)
    .bind(space)
    .bind(folder_id)
    .bind(user)
    .execute(&pool)
    .await
    .expect("node file insert");

    // Unified name uniqueness applies across file/folder kinds (case-insensitive).
    let duplicate_name = sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, size_bytes, created_by) \
         VALUES ($1, $2, $3, NULL, 'file', 'docs', 0, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant)
    .bind(space)
    .bind(user)
    .execute(&pool)
    .await;
    assert!(
        duplicate_name.is_err(),
        "cross-kind duplicate name must fail"
    );

    // A file cannot be parented by another file; parent must be a folder.
    let file_parent = sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, size_bytes, created_by) \
         VALUES ($1, $2, $3, $4, 'file', 'child.txt', 0, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant)
    .bind(space)
    .bind(file_id)
    .bind(user)
    .execute(&pool)
    .await;
    assert!(file_parent.is_err(), "file parent must be rejected");

    // Kind-specific field invariants.
    let folder_with_size = sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, kind, name, size_bytes, created_by) \
         VALUES ($1, $2, $3, 'folder', 'BadFolder', 1, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant)
    .bind(space)
    .bind(user)
    .execute(&pool)
    .await;
    assert!(
        folder_with_size.is_err(),
        "folder size_bytes must be rejected"
    );

    let file_without_size = sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, kind, name, created_by) \
         VALUES ($1, $2, $3, 'file', 'BadFile', $4)",
    )
    .bind(Uuid::now_v7())
    .bind(tenant)
    .bind(space)
    .bind(user)
    .execute(&pool)
    .await;
    assert!(
        file_without_size.is_err(),
        "file size_bytes must be required"
    );

    // The v0.6.0 contract migration leaves only the canonical node table and no
    // temporary legacy synchronization triggers.
    let legacy_tables: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM pg_class \
         WHERE relname IN ('file', 'folder') AND relkind = 'r'",
    )
    .fetch_one(&pool)
    .await
    .expect("legacy table count");
    assert_eq!(legacy_tables, 0);
    let legacy_triggers: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM pg_trigger \
         WHERE tgname IN ('node_sync_folder_trigger', 'node_sync_file_trigger', \
                          'node_sync_legacy_trigger')",
    )
    .fetch_one(&pool)
    .await
    .expect("legacy trigger count");
    assert_eq!(legacy_triggers, 0);
}

#[sqlx::test(migrations = false)]
async fn migration_aborts_on_cross_kind_name_collision(pool: PgPool) {
    MIGRATOR
        .run_to(17, &pool)
        .await
        .expect("apply v0.5.2 baseline migrations");
    sqlx::raw_sql(V052_SEED)
        .execute(&pool)
        .await
        .expect("load v0.5.2 seed");
    sqlx::query(
        "INSERT INTO file (id, tenant_id, space_id, parent_id, name, size_bytes) \
         VALUES ($1, $2, $3, NULL, 'docs', 0)",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::parse_str("019b0000-0000-7000-8000-000000000001").expect("tenant"))
    .bind(Uuid::parse_str("019b0000-0000-7000-8000-000000000031").expect("space"))
    .execute(&pool)
    .await
    .expect("conflicting legacy file");

    let error = MIGRATOR
        .run(&pool)
        .await
        .expect_err("cross-kind duplicate must abort node migration");
    let message = format!("{error:?}");
    assert!(
        message.contains("collision"),
        "unexpected migration error: {message}"
    );
    let node_table: Option<String> = sqlx::query_scalar("SELECT to_regclass('public.node')::text")
        .fetch_one(&pool)
        .await
        .expect("lookup node table");
    assert!(
        node_table.is_none(),
        "failed migration left node table behind"
    );
}
