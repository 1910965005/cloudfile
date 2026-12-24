use cloudfile::{
    identity::bootstrap_local_admin,
    spaces::{
        SpaceError, SpaceRole, TeamRole, create_team, create_team_space, ensure_personal_space,
        get_space, list_spaces, remove_space_member, remove_team_member, set_space_member_role,
        set_team_member_role,
    },
};
use sqlx::PgPool;
use uuid::Uuid;

async fn create_user(pool: &PgPool, tenant_id: Uuid, name: &str) -> Uuid {
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app_user (id, tenant_id, display_name, email) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id)
    .bind(tenant_id)
    .bind(name)
    .bind(format!("{name}@example.test"))
    .execute(pool)
    .await
    .expect("user inserts");
    ensure_personal_space(pool, user_id)
        .await
        .expect("personal space initializes");
    user_id
}

async fn setup(pool: &PgPool) -> (Uuid, Uuid, Uuid, Uuid) {
    let admin = bootstrap_local_admin(
        pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(pool, admin.tenant_id, "alice").await;
    let bob = create_user(pool, admin.tenant_id, "bob").await;
    (admin.id, admin.tenant_id, alice, bob)
}

#[sqlx::test(migrations = "./migrations")]
async fn personal_spaces_are_isolated_within_and_across_tenants(pool: PgPool) {
    let (_admin, tenant_id, alice, bob) = setup(&pool).await;

    let alice_spaces = list_spaces(&pool, alice).await.expect("list spaces");
    assert_eq!(alice_spaces.len(), 1);
    assert_eq!(alice_spaces[0].0.owner_user_id, Some(alice));
    assert_eq!(alice_spaces[0].1, SpaceRole::Owner);

    let bob_spaces = list_spaces(&pool, bob).await.expect("list spaces");
    let bob_space = bob_spaces[0].0.clone();
    assert_ne!(bob_space.id, alice_spaces[0].0.id);

    // Alice cannot fetch Bob's personal space by ID.
    assert!(matches!(
        get_space(&pool, alice, bob_space.id).await,
        Err(SpaceError::NotFound)
    ));

    // Another tenant cannot see or join tenant-one spaces.
    let other_tenant_admin = bootstrap_local_admin(
        &pool,
        "other",
        "Other tenant",
        "other.admin",
        "other-tenant-password",
    )
    .await
    .expect("second tenant bootstraps");
    assert!(matches!(
        get_space(&pool, other_tenant_admin.id, bob_space.id).await,
        Err(SpaceError::NotFound)
    ));
    assert!(matches!(
        set_space_member_role(
            &pool,
            other_tenant_admin.id,
            bob_space.id,
            other_tenant_admin.id,
            SpaceRole::Owner,
        )
        .await,
        Err(SpaceError::NotFound)
    ));

    // The composite foreign keys reject cross-tenant memberships even if the
    // application layer is bypassed.
    let other_space = list_spaces(&pool, other_tenant_admin.id)
        .await
        .expect("list spaces")[0]
        .0
        .id;
    let cross_tenant = sqlx::query(
        "INSERT INTO space_member (tenant_id, space_id, user_id, role) \
         VALUES ($1, $2, $3, 'viewer')",
    )
    .bind(tenant_id)
    .bind(other_space)
    .bind(alice)
    .execute(&pool)
    .await;
    assert!(cross_tenant.is_err());

    // Personal spaces do not accept member roles.
    assert!(matches!(
        set_space_member_role(&pool, bob, bob_space.id, alice, SpaceRole::Viewer).await,
        Err(SpaceError::Validation(_))
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn team_space_roles_enforce_management_and_last_owner(pool: PgPool) {
    let (_admin, tenant_id, alice, bob) = setup(&pool).await;
    let carol = create_user(&pool, tenant_id, "carol").await;

    let team = create_team(&pool, alice, "Platform", "Platform team")
        .await
        .expect("team created");
    assert_eq!(team.created_by, Some(alice));

    assert!(matches!(
        set_team_member_role(&pool, alice, team.id, bob, TeamRole::Admin).await,
        Ok(())
    ));
    assert!(matches!(
        set_team_member_role(&pool, bob, team.id, carol, TeamRole::Member).await,
        Ok(())
    ));

    let space = create_team_space(&pool, alice, team.id, "Shared files", "")
        .await
        .expect("team space created");
    assert_eq!(space.kind, "team");
    assert_eq!(space.team_id, Some(team.id));

    // Team admin can create spaces but not add an owner or demote the last owner.
    set_space_member_role(&pool, alice, space.id, bob, SpaceRole::Admin)
        .await
        .expect("owner grants admin");
    assert!(matches!(
        set_space_member_role(&pool, bob, space.id, bob, SpaceRole::Owner).await,
        Err(SpaceError::Forbidden)
    ));
    assert!(matches!(
        remove_space_member(&pool, bob, space.id, alice).await,
        Err(SpaceError::Conflict(_))
    ));

    set_space_member_role(&pool, alice, space.id, carol, SpaceRole::Editor)
        .await
        .expect("owner grants editor");
    assert_eq!(
        get_space(&pool, carol, space.id)
            .await
            .expect("carol can view")
            .1,
        SpaceRole::Editor
    );

    // Editors cannot manage members.
    assert!(matches!(
        set_space_member_role(&pool, carol, space.id, bob, SpaceRole::Viewer).await,
        Err(SpaceError::Forbidden)
    ));
    assert!(matches!(
        remove_space_member(&pool, carol, space.id, bob).await,
        Err(SpaceError::Forbidden)
    ));

    // Promote a second owner, then the first owner may leave.
    set_space_member_role(&pool, alice, space.id, bob, SpaceRole::Owner)
        .await
        .expect("owner promotes second owner");
    remove_space_member(&pool, alice, space.id, alice)
        .await
        .expect("owner leaves with another owner present");
    assert!(matches!(
        get_space(&pool, alice, space.id).await,
        Err(SpaceError::NotFound)
    ));

    // Team membership management also preserves an owner.
    assert!(matches!(
        remove_team_member(&pool, bob, team.id, alice).await,
        Err(SpaceError::Conflict(_))
    ));
    set_team_member_role(&pool, alice, team.id, bob, TeamRole::Owner)
        .await
        .expect("second team owner");
    remove_team_member(&pool, alice, team.id, alice)
        .await
        .expect("first team owner leaves");

    let audit_actions = sqlx::query_scalar::<_, String>(
        "SELECT action FROM audit_log \
         WHERE target_id IN ($1, $2) ORDER BY created_at, id",
    )
    .bind(team.id)
    .bind(space.id)
    .fetch_all(&pool)
    .await
    .expect("audit events load");
    assert!(audit_actions.iter().any(|a| a == "team.created"));
    assert!(audit_actions.iter().any(|a| a == "space.created"));
}
