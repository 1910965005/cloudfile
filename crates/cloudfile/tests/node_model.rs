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
async fn node_and_legacy_tables_stay_synced_both_directions(pool: PgPool) {
    let (tenant, user, space) = seed_workspace(&pool).await;
    let folder_id = Uuid::now_v7();
    let file_id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO folder (id, tenant_id, space_id, parent_id, name, created_by) \
         VALUES ($1, $2, $3, NULL, 'Docs', $4)",
    )
    .bind(folder_id)
    .bind(tenant)
    .bind(space)
    .bind(user)
    .execute(&pool)
    .await
    .expect("legacy folder insert");
    let node_kind: String = sqlx::query_scalar("SELECT kind FROM node WHERE id = $1")
        .bind(folder_id)
        .fetch_one(&pool)
        .await
        .expect("folder synced to node");
    assert_eq!(node_kind, "folder");

    sqlx::query(
        "INSERT INTO file (id, tenant_id, space_id, parent_id, name, size_bytes, created_by) \
         VALUES ($1, $2, $3, $4, 'a.txt', 5, $5)",
    )
    .bind(file_id)
    .bind(tenant)
    .bind(space)
    .bind(folder_id)
    .bind(user)
    .execute(&pool)
    .await
    .expect("legacy file insert");
    let (kind, name, parent): (String, String, Option<Uuid>) =
        sqlx::query_as("SELECT kind, name, parent_id FROM node WHERE id = $1")
            .bind(file_id)
            .fetch_one(&pool)
            .await
            .expect("file synced to node");
    assert_eq!(kind, "file");
    assert_eq!(name, "a.txt");
    assert_eq!(parent, Some(folder_id));

    sqlx::query("UPDATE folder SET name = 'Docs2' WHERE id = $1")
        .bind(folder_id)
        .execute(&pool)
        .await
        .expect("legacy folder update");
    let updated_name: String = sqlx::query_scalar("SELECT name FROM node WHERE id = $1")
        .bind(folder_id)
        .fetch_one(&pool)
        .await
        .expect("folder update synced");
    assert_eq!(updated_name, "Docs2");

    sqlx::query("UPDATE file SET name = 'a2.txt', deleted_at = now(), trash_batch = $2 WHERE id = $1")
        .bind(file_id)
        .bind(Uuid::now_v7())
        .execute(&pool)
        .await
        .expect("legacy file soft delete");
    let (node_name, deleted): (String, bool) =
        sqlx::query_as("SELECT name, deleted_at IS NOT NULL FROM node WHERE id = $1")
            .bind(file_id)
            .fetch_one(&pool)
            .await
            .expect("file delete synced");
    assert_eq!(node_name, "a2.txt");
    assert!(deleted);

    let direct_folder = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, kind, name, created_by) \
         VALUES ($1, $2, $3, 'folder', 'Direct', $4)",
    )
    .bind(direct_folder)
    .bind(tenant)
    .bind(space)
    .bind(user)
    .execute(&pool)
    .await
    .expect("node folder insert");
    let legacy_name: String = sqlx::query_scalar("SELECT name FROM folder WHERE id = $1")
        .bind(direct_folder)
        .fetch_one(&pool)
        .await
        .expect("node folder synced to legacy");
    assert_eq!(legacy_name, "Direct");

    let direct_file = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, size_bytes, created_by) \
         VALUES ($1, $2, $3, $4, 'file', 'direct.txt', 3, $5)",
    )
    .bind(direct_file)
    .bind(tenant)
    .bind(space)
    .bind(direct_folder)
    .bind(user)
    .execute(&pool)
    .await
    .expect("node file insert");
    let legacy_size: i64 = sqlx::query_scalar("SELECT size_bytes FROM file WHERE id = $1")
        .bind(direct_file)
        .fetch_one(&pool)
        .await
        .expect("node file synced to legacy");
    assert_eq!(legacy_size, 3);

    sqlx::query("UPDATE node SET name = 'Direct2' WHERE id = $1")
        .bind(direct_folder)
        .execute(&pool)
        .await
        .expect("node folder update");
    let legacy_name: String = sqlx::query_scalar("SELECT name FROM folder WHERE id = $1")
        .bind(direct_folder)
        .fetch_one(&pool)
        .await
        .expect("node update synced");
    assert_eq!(legacy_name, "Direct2");

    sqlx::query("DELETE FROM file WHERE id = $1")
        .bind(file_id)
        .execute(&pool)
        .await
        .expect("legacy file delete");
    let node_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM node WHERE id = $1)")
        .bind(file_id)
        .fetch_one(&pool)
        .await
        .expect("node deleted");
    assert!(!node_exists);

    sqlx::query("DELETE FROM node WHERE id = $1")
        .bind(direct_file)
        .execute(&pool)
        .await
        .expect("node delete");
    let legacy_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM file WHERE id = $1)")
        .bind(direct_file)
        .fetch_one(&pool)
        .await
        .expect("legacy file deleted");
    assert!(!legacy_exists);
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
    let node_table: Option<String> =
        sqlx::query_scalar("SELECT to_regclass('public.node')::text")
            .fetch_one(&pool)
            .await
            .expect("lookup node table");
    assert!(node_table.is_none(), "failed migration left node table behind");
}
