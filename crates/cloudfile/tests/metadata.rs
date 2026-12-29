use cloudfile::{
    identity::bootstrap_local_admin,
    metadata::{
        GranteeType, MetadataError, NodeRef, create_file, create_folder, delete_file,
        delete_folder, effective_role, get_file, get_folder, list_folder_entries,
        list_space_entries, move_file, move_folder, remove_grant, rename_file, rename_folder,
        set_grant,
    },
    spaces::{
        SpaceRole, TeamRole, create_team, ensure_personal_space, list_spaces, set_team_member_role,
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

async fn personal_space(pool: &PgPool, user_id: Uuid) -> Uuid {
    list_spaces(pool, user_id).await.expect("spaces load")[0]
        .0
        .id
}

async fn setup(pool: &PgPool) -> (Uuid, Uuid, Uuid, Uuid, Uuid) {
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
    let carol = create_user(pool, admin.tenant_id, "carol").await;
    (admin.id, admin.tenant_id, alice, bob, carol)
}

#[sqlx::test(migrations = "./migrations")]
async fn folder_tree_enforces_names_permissions_and_cycles(pool: PgPool) {
    let (_admin, _tenant, alice, bob, _carol) = setup(&pool).await;
    let alice_space = personal_space(&pool, alice).await;
    let bob_space = personal_space(&pool, bob).await;

    let docs = create_folder(&pool, alice, alice_space, None, "Docs")
        .await
        .expect("folder created");
    assert_eq!(docs.parent_id, None);

    // Case-insensitive duplicates across folders and files are rejected.
    assert!(matches!(
        create_folder(&pool, alice, alice_space, None, "docs").await,
        Err(MetadataError::Conflict(_))
    ));
    assert!(matches!(
        create_folder(&pool, alice, alice_space, None, "bad/name").await,
        Err(MetadataError::Validation(_))
    ));
    let empty_file = create_file(
        &pool,
        alice,
        alice_space,
        None,
        "README",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("zero-byte file metadata created");
    assert!(matches!(
        create_folder(&pool, alice, alice_space, None, "readme").await,
        Err(MetadataError::Conflict(_))
    ));

    let contracts = create_folder(&pool, alice, alice_space, Some(docs.id), "Contracts")
        .await
        .expect("child folder created");
    let legal = create_folder(&pool, alice, alice_space, Some(contracts.id), "Legal")
        .await
        .expect("grandchild folder created");

    // Bob cannot enumerate or fetch Alice's space, even with valid IDs.
    assert!(matches!(
        list_space_entries(&pool, bob, alice_space, None).await,
        Err(MetadataError::NotFound)
    ));
    assert!(matches!(
        get_folder(&pool, bob, docs.id).await,
        Err(MetadataError::NotFound)
    ));
    assert!(matches!(
        get_file(&pool, bob, empty_file.id).await,
        Err(MetadataError::NotFound)
    ));

    let entries = list_space_entries(&pool, alice, alice_space, None)
        .await
        .expect("root listing");
    let names: Vec<_> = entries.iter().map(|entry| entry.name()).collect();
    assert_eq!(names, vec!["Docs", "README"]);

    // Rename and moves reject collisions and cycles.
    let renamed = rename_folder(&pool, alice, docs.id, "Documents")
        .await
        .expect("folder renamed");
    assert_eq!(renamed.name, "Documents");
    assert!(matches!(
        move_folder(&pool, alice, docs.id, Some(legal.id)).await,
        Err(MetadataError::Validation(_))
    ));
    assert!(matches!(
        move_folder(&pool, alice, docs.id, Some(contracts.id)).await,
        Err(MetadataError::Validation(_))
    ));
    let moved = move_folder(&pool, alice, legal.id, Some(docs.id))
        .await
        .expect("folder moved to root child");
    assert_eq!(moved.parent_id, Some(docs.id));

    // A non-empty folder cannot be deleted; children must go first.
    assert!(matches!(
        delete_folder(&pool, alice, docs.id).await,
        Err(MetadataError::Conflict(_))
    ));
    delete_folder(&pool, alice, contracts.id)
        .await
        .expect("empty child deleted");
    delete_folder(&pool, alice, legal.id)
        .await
        .expect("empty grandchild deleted");
    delete_folder(&pool, alice, docs.id)
        .await
        .expect("now-empty folder deleted");
    assert!(matches!(
        get_folder(&pool, alice, docs.id).await,
        Err(MetadataError::NotFound)
    ));

    // A fresh folder can reuse a soft-deleted name.
    create_folder(&pool, alice, alice_space, None, "Documents")
        .await
        .expect("soft-deleted name is reusable");

    // Moving a metadata file within a space works and preserves its blob ID.
    let archive = create_folder(&pool, alice, alice_space, None, "Archive")
        .await
        .expect("archive created");
    let renamed_file = rename_file(&pool, alice, empty_file.id, "README.txt")
        .await
        .expect("file renamed");
    assert_eq!(renamed_file.name, "README.txt");
    let moved_file = move_file(&pool, alice, empty_file.id, Some(archive.id))
        .await
        .expect("file moved");
    assert_eq!(moved_file.parent_id, Some(archive.id));
    delete_file(&pool, alice, empty_file.id)
        .await
        .expect("file deleted");

    // Cross-space parents are hidden and rejected by the composite FK too.
    assert!(matches!(
        create_folder(&pool, alice, alice_space, Some(Uuid::now_v7()), "Orphan").await,
        Err(MetadataError::NotFound)
    ));
    let foreign_parent = create_folder(&pool, bob, bob_space, None, "BobDocs")
        .await
        .expect("bob folder created");
    assert!(matches!(
        create_folder(&pool, alice, alice_space, Some(foreign_parent.id), "Stolen").await,
        Err(MetadataError::NotFound)
    ));
    let direct_insert = sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, created_by) \
         VALUES ($1, $2, $3, $4, 'folder', 'cross-space', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(foreign_parent.tenant_id)
    .bind(alice_space)
    .bind(foreign_parent.id)
    .bind(alice)
    .execute(&pool)
    .await;
    assert!(direct_insert.is_err());
}

#[sqlx::test(migrations = "./migrations")]
async fn file_metadata_requires_committed_blob_and_matches_size(pool: PgPool) {
    let (_admin, tenant_id, alice, bob, _carol) = setup(&pool).await;
    let alice_space = personal_space(&pool, alice).await;

    assert!(matches!(
        create_file(&pool, alice, alice_space, None, "bad.bin", None, 10, None).await,
        Err(MetadataError::Validation(_))
    ));
    assert!(matches!(
        create_file(
            &pool,
            alice,
            alice_space,
            None,
            "negative.bin",
            None,
            -1,
            None
        )
        .await,
        Err(MetadataError::Validation(_))
    ));

    let blob_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, checksum_value, status, created_by) \
         VALUES ($1, $2, 'cloudfile-test', $3, 12, 'CRC64NVME', 'abc', 'committed', $4)",
    )
    .bind(blob_id)
    .bind(tenant_id)
    .bind(format!("blobs/{blob_id}"))
    .bind(alice)
    .execute(&pool)
    .await
    .expect("blob inserts");

    assert!(matches!(
        create_file(
            &pool,
            alice,
            alice_space,
            None,
            "wrong-size.bin",
            None,
            13,
            Some(blob_id)
        )
        .await,
        Err(MetadataError::Validation(_))
    ));

    let file = create_file(
        &pool,
        alice,
        alice_space,
        None,
        "report.bin",
        Some("application/octet-stream"),
        12,
        Some(blob_id),
    )
    .await
    .expect("file metadata is created");
    assert_eq!(file.blob_id, Some(blob_id));
    assert_eq!(file.size_bytes, 12);

    // Bob cannot attach Alice's blob in his own space.
    let bob_space = personal_space(&pool, bob).await;
    assert!(matches!(
        create_file(
            &pool,
            bob,
            bob_space,
            None,
            "stolen.bin",
            None,
            12,
            Some(blob_id)
        )
        .await,
        Err(MetadataError::NotFound)
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn node_grants_inherit_through_folders_and_respect_roles(pool: PgPool) {
    let (_admin, _tenant, alice, bob, carol) = setup(&pool).await;
    let alice_space = personal_space(&pool, alice).await;

    let shared = create_folder(&pool, alice, alice_space, None, "Shared")
        .await
        .expect("shared folder created");
    let nested = create_folder(&pool, alice, alice_space, Some(shared.id), "Nested")
        .await
        .expect("nested folder created");
    let file = create_file(
        &pool,
        alice,
        alice_space,
        Some(nested.id),
        "plan.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file created");

    assert!(matches!(
        get_folder(&pool, bob, shared.id).await,
        Err(MetadataError::NotFound)
    ));

    // Owner grants Bob viewer on the top folder; descendants inherit it.
    set_grant(
        &pool,
        alice,
        NodeRef::Folder(shared.id),
        GranteeType::User,
        bob,
        SpaceRole::Viewer,
    )
    .await
    .expect("grant succeeds");
    assert_eq!(
        effective_role(&pool, bob, NodeRef::Folder(nested.id))
            .await
            .expect("role resolves"),
        SpaceRole::Viewer
    );
    assert_eq!(
        effective_role(&pool, bob, NodeRef::File(file.id))
            .await
            .expect("role resolves"),
        SpaceRole::Viewer
    );
    let entries = list_folder_entries(&pool, bob, shared.id)
        .await
        .expect("grantee lists shared folder");
    assert_eq!(entries.len(), 1);
    assert!(matches!(
        create_folder(&pool, bob, alice_space, Some(shared.id), "Intrusion").await,
        Err(MetadataError::Forbidden)
    ));
    // Space-level listing and metadata creation still require membership.
    assert!(matches!(
        list_space_entries(&pool, bob, alice_space, None).await,
        Err(MetadataError::NotFound)
    ));

    // Viewer grant on folder still allows reading the nested file.
    let got_file = get_file(&pool, bob, file.id)
        .await
        .expect("file readable through inherited grant");
    assert_eq!(got_file.id, file.id);

    // Upgrade to editor: mutations inside the granted subtree are allowed.
    set_grant(
        &pool,
        alice,
        NodeRef::Folder(shared.id),
        GranteeType::User,
        bob,
        SpaceRole::Editor,
    )
    .await
    .expect("grant update succeeds");
    let created_by_bob = create_folder(&pool, bob, alice_space, Some(shared.id), "BobDraft")
        .await
        .expect("editor creates under shared folder");
    assert_eq!(created_by_bob.created_by, Some(bob));

    // Editors cannot manage grants.
    assert!(matches!(
        set_grant(
            &pool,
            bob,
            NodeRef::Folder(shared.id),
            GranteeType::User,
            carol,
            SpaceRole::Viewer
        )
        .await,
        Err(MetadataError::Forbidden)
    ));

    // Team grants apply to every team member.
    let team = create_team(&pool, alice, "Design", "")
        .await
        .expect("team created");
    set_team_member_role(&pool, alice, team.id, carol, TeamRole::Member)
        .await
        .expect("carol joins team");
    set_grant(
        &pool,
        alice,
        NodeRef::Folder(shared.id),
        GranteeType::Team,
        team.id,
        SpaceRole::Viewer,
    )
    .await
    .expect("team grant succeeds");
    assert_eq!(
        effective_role(&pool, carol, NodeRef::File(file.id))
            .await
            .expect("team member inherits role"),
        SpaceRole::Viewer
    );

    // Removing the user grant revokes Bob's access while the team grant keeps
    // Carol's access intact.
    remove_grant(
        &pool,
        alice,
        NodeRef::Folder(shared.id),
        GranteeType::User,
        bob,
    )
    .await
    .expect("grant removed");
    assert!(matches!(
        get_folder(&pool, bob, shared.id).await,
        Err(MetadataError::NotFound)
    ));
    assert!(get_folder(&pool, carol, shared.id).await.is_ok());
}
