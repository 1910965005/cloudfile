use chrono::{Duration, Utc};
use cloudfile::{
    identity::{
        self, AuthMethod, IdentityError, activate_emergency_mode, active_emergency_mode,
        authenticate_api_token, authenticate_session, bootstrap_local_admin, clear_user_avatar,
        create_api_token, create_emergency_session, deactivate_emergency_mode, get_user_avatar,
        list_api_tokens, login_local_admin, purge_api_token, revoke_api_token, revoke_session,
        set_user_avatar, update_api_token, update_user_profile,
    },
    metadata, quota,
    spaces::{SpaceRole, list_spaces},
};
use sqlx::PgPool;

const ADMIN_USERNAME: &str = "root.admin";
const ADMIN_PASSWORD: &str = "stage1-admin-password";

#[sqlx::test(migrations = "./migrations")]
async fn bootstrap_creates_admin_hash_and_personal_space_idempotently(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");

    assert!(admin.is_platform_admin);
    assert_eq!(admin.display_name, ADMIN_USERNAME);
    assert_eq!(admin.status, "active");

    let password_hash = sqlx::query_scalar::<_, String>(
        "SELECT password_hash FROM local_credential WHERE user_id = $1",
    )
    .bind(admin.id)
    .fetch_one(&pool)
    .await
    .expect("credential exists");
    assert!(password_hash.starts_with("$argon2id$"));
    assert!(!password_hash.contains(ADMIN_PASSWORD));

    let spaces = list_spaces(&pool, admin.id).await.expect("spaces load");
    assert_eq!(spaces.len(), 1);
    assert!(spaces[0].0.is_personal());
    assert_eq!(spaces[0].1, SpaceRole::Owner);
    assert_eq!(spaces[0].0.owner_user_id, Some(admin.id));

    // A second bootstrap with a different password must not overwrite the
    // existing administrator credential.
    let again = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        "another-admin-password",
    )
    .await
    .expect("bootstrap is idempotent");
    assert_eq!(again.id, admin.id);

    let session = login_local_admin(&pool, ADMIN_USERNAME, ADMIN_PASSWORD, Duration::hours(1))
        .await
        .expect("original password still works");
    assert!(matches!(
        login_local_admin(
            &pool,
            ADMIN_USERNAME,
            "another-admin-password",
            Duration::hours(1)
        )
        .await,
        Err(IdentityError::InvalidCredentials)
    ));
    assert_eq!(session.session.user_id, admin.id);

    let audit_count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM audit_log WHERE action = 'admin.bootstrap' AND actor_user_id = $1",
    )
    .bind(admin.id)
    .fetch_one(&pool)
    .await
    .expect("audit count");
    assert_eq!(audit_count, 1);

    let conflict = bootstrap_local_admin(
        &pool,
        "other",
        "Other tenant",
        ADMIN_USERNAME,
        "third-admin-password-value",
    )
    .await;
    assert!(matches!(conflict, Err(IdentityError::Conflict(_))));
}

#[sqlx::test(migrations = "./migrations")]
async fn local_admin_sessions_authenticate_expire_and_revoke(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");

    assert!(matches!(
        login_local_admin(&pool, ADMIN_USERNAME, "wrong-password", Duration::hours(1)).await,
        Err(IdentityError::InvalidCredentials)
    ));
    assert!(matches!(
        login_local_admin(&pool, "unknown", ADMIN_PASSWORD, Duration::hours(1)).await,
        Err(IdentityError::InvalidCredentials)
    ));

    let issued = login_local_admin(&pool, "ROOT.ADMIN", ADMIN_PASSWORD, Duration::hours(1))
        .await
        .expect("login succeeds");
    assert!(!issued.token.is_empty());

    let stored_hash =
        sqlx::query_scalar::<_, String>("SELECT token_hash FROM user_session WHERE id = $1")
            .bind(issued.session.id)
            .fetch_one(&pool)
            .await
            .expect("session stored");
    assert_ne!(stored_hash, issued.token);

    let context = authenticate_session(&pool, &issued.token)
        .await
        .expect("lookup succeeds")
        .expect("session is valid");
    assert_eq!(context.user.id, admin.id);
    assert_eq!(context.method, AuthMethod::LocalAdmin);
    assert_eq!(context.session_id, Some(issued.session.id));
    assert!(context.is_platform_admin());

    assert!(revoke_session(&pool, &issued.token).await.expect("revoke"));
    assert!(
        authenticate_session(&pool, &issued.token)
            .await
            .expect("lookup succeeds")
            .is_none()
    );

    // Expiry is enforced by the database clock.
    let expired = login_local_admin(&pool, ADMIN_USERNAME, ADMIN_PASSWORD, Duration::hours(1))
        .await
        .expect("login succeeds");
    sqlx::query("UPDATE user_session SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(expired.session.id)
        .execute(&pool)
        .await
        .expect("expire session");
    assert!(
        authenticate_session(&pool, &expired.token)
            .await
            .expect("lookup succeeds")
            .is_none()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn api_tokens_are_scoped_hashed_and_revocable(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");

    let issued = create_api_token(
        &pool,
        admin.id,
        "ci integration",
        &["spaces:read".to_owned(), "files:write".to_owned()],
        Some(Utc::now() + Duration::days(7)),
    )
    .await
    .expect("token issues");
    assert!(issued.token.starts_with("cf_"));
    assert_eq!(issued.record.token_prefix, &issued.token[..10]);

    let stored = sqlx::query_scalar::<_, String>("SELECT token_hash FROM api_token WHERE id = $1")
        .bind(issued.record.id)
        .fetch_one(&pool)
        .await
        .expect("token row exists");
    assert_ne!(stored, issued.token);
    assert_eq!(stored, identity::hash_token(&issued.token));

    let context = authenticate_api_token(&pool, &issued.token, Some("spaces:read"))
        .await
        .expect("lookup succeeds")
        .expect("token is valid");
    assert_eq!(context.user.id, admin.id);
    assert_eq!(context.method, AuthMethod::ApiToken);
    assert_eq!(context.api_token_id, Some(issued.record.id));
    assert!(
        authenticate_api_token(&pool, &issued.token, Some("admin:write"))
            .await
            .expect("lookup succeeds")
            .is_none()
    );

    let listed = list_api_tokens(&pool, admin.id).await.expect("tokens list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "ci integration");
    assert!(listed[0].last_used_at.is_some());

    assert!(
        revoke_api_token(&pool, admin.id, issued.record.id)
            .await
            .expect("revoke succeeds")
    );
    assert!(
        authenticate_api_token(&pool, &issued.token, None)
            .await
            .expect("lookup succeeds")
            .is_none()
    );
    assert!(
        !revoke_api_token(&pool, admin.id, issued.record.id)
            .await
            .expect("second revoke is a no-op")
    );

    // An already-expired token cannot be created.
    assert!(matches!(
        create_api_token(
            &pool,
            admin.id,
            "expired",
            &["spaces:read".to_owned()],
            Some(Utc::now() - Duration::seconds(1)),
        )
        .await,
        Err(IdentityError::Validation(_))
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn emergency_mode_is_bounded_audited_and_revokes_sessions(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");

    assert!(
        active_emergency_mode(&pool)
            .await
            .expect("lookup succeeds")
            .is_none()
    );

    let mode = activate_emergency_mode(
        &pool,
        admin.id,
        "IdP outage during recovery drill",
        Duration::hours(2),
    )
    .await
    .expect("emergency mode activates");
    assert_eq!(mode.activated_by, admin.id);
    assert!(mode.expires_at > mode.activated_at);

    assert!(matches!(
        activate_emergency_mode(&pool, admin.id, "second window", Duration::hours(1)).await,
        Err(IdentityError::Conflict(_))
    ));

    let active = active_emergency_mode(&pool)
        .await
        .expect("lookup succeeds")
        .expect("mode is active");
    assert_eq!(active.id, mode.id);

    let session = create_emergency_session(&pool, admin.id, mode.id, Duration::minutes(30))
        .await
        .expect("emergency session issues");
    let context = authenticate_session(&pool, &session.token)
        .await
        .expect("lookup succeeds")
        .expect("emergency session is valid");
    assert_eq!(context.method, AuthMethod::Emergency);
    assert_eq!(context.emergency_mode_id, Some(mode.id));

    let deactivated = deactivate_emergency_mode(&pool, admin.id)
        .await
        .expect("mode deactivates");
    assert!(deactivated.deactivated_at.is_some());
    assert!(
        active_emergency_mode(&pool)
            .await
            .expect("lookup succeeds")
            .is_none()
    );
    assert!(
        authenticate_session(&pool, &session.token)
            .await
            .expect("lookup succeeds")
            .is_none()
    );

    let severity = sqlx::query_scalar::<_, String>(
        "SELECT metadata->>'severity' FROM audit_log \
         WHERE action = 'emergency.activated' AND target_id = $1",
    )
    .bind(mode.id)
    .fetch_one(&pool)
    .await
    .expect("critical audit entry exists");
    assert_eq!(severity, "critical");
}

#[sqlx::test(migrations = "./migrations")]
async fn token_update_purge_profile_avatar_and_personal_storage(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");

    let issued = create_api_token(
        &pool,
        admin.id,
        "editable",
        &["spaces:read".to_owned()],
        None,
    )
    .await
    .expect("token issues");
    let expiry = Utc::now() + Duration::days(30);
    let updated = update_api_token(&pool, admin.id, issued.record.id, "renamed", Some(expiry))
        .await
        .expect("token updates");
    assert_eq!(updated.name, "renamed");
    assert_eq!(
        updated.expires_at.map(|value| value.timestamp()),
        Some(expiry.timestamp())
    );
    assert!(matches!(
        purge_api_token(&pool, admin.id, issued.record.id).await,
        Err(IdentityError::Conflict(_))
    ));
    assert!(
        revoke_api_token(&pool, admin.id, issued.record.id)
            .await
            .expect("revoke succeeds")
    );
    purge_api_token(&pool, admin.id, issued.record.id)
        .await
        .expect("revoked token purges");
    assert!(
        list_api_tokens(&pool, admin.id)
            .await
            .expect("list")
            .is_empty()
    );

    let profile = update_user_profile(&pool, admin.id, "New Admin", Some("📅"), Some("会议中"))
        .await
        .expect("profile updates");
    assert_eq!(profile.display_name, "New Admin");
    assert_eq!(profile.status_emoji.as_deref(), Some("📅"));
    assert_eq!(profile.status_text.as_deref(), Some("会议中"));
    assert!(matches!(
        update_user_profile(&pool, admin.id, " ", None, None).await,
        Err(IdentityError::Validation(_))
    ));

    let (with_avatar, old_key) =
        set_user_avatar(&pool, admin.id, "avatars/test/avatar.png", "image/png")
            .await
            .expect("avatar metadata set");
    assert!(old_key.is_none());
    assert_eq!(
        with_avatar.avatar_object_key.as_deref(),
        Some("avatars/test/avatar.png")
    );
    assert_eq!(
        get_user_avatar(&pool, admin.tenant_id, admin.id)
            .await
            .expect("avatar lookup"),
        Some(("avatars/test/avatar.png".to_owned(), "image/png".to_owned()))
    );
    let (without_avatar, removed_key) = clear_user_avatar(&pool, admin.id)
        .await
        .expect("avatar cleared");
    assert!(without_avatar.avatar_object_key.is_none());
    assert_eq!(removed_key.as_deref(), Some("avatars/test/avatar.png"));
    assert_eq!(
        get_user_avatar(&pool, admin.tenant_id, admin.id)
            .await
            .expect("avatar lookup"),
        None
    );

    let spaces = list_spaces(&pool, admin.id).await.expect("spaces load");
    let space_id = spaces[0].0.id;
    metadata::create_folder(&pool, admin.id, space_id, None, "Docs")
        .await
        .expect("folder creates");
    let storage = quota::personal_storage(&pool, admin.id, 1000)
        .await
        .expect("personal storage");
    assert_eq!(storage.space_id, space_id);
    assert_eq!(storage.quota.quota_bytes, 1000);
    assert_eq!(storage.folder_count, 1);
}
