use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::{Duration, Utc};
use cloudfile::{
    authz::{GrantEffect, Permission},
    identity::{bootstrap_local_admin, create_api_token},
    metadata::{self, GranteeType},
    router,
    spaces::{SpaceRole, ensure_personal_space},
    state::AppState,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn create_user(pool: &PgPool, tenant_id: Uuid, name: &str) -> Uuid {
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app_user (id, tenant_id, display_name, email) VALUES ($1, $2, $3, $4)",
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
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM space WHERE kind = 'personal' AND owner_user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("personal space")
}

async fn token_for(pool: &PgPool, user_id: Uuid, name: &str) -> String {
    create_api_token(
        pool,
        user_id,
        name,
        &["spaces:read".to_owned(), "spaces:write".to_owned()],
        None,
    )
    .await
    .expect("token")
    .token
}

fn request(method: Method, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .expect("request")
}

async fn send(app: &Router, request: Request<Body>) -> axum::response::Response {
    app.clone().oneshot(request).await.expect("response")
}

async fn json_body(response: axum::response::Response) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    serde_json::from_slice(&body).expect("json")
}

async fn search_report(app: &Router, token: &str) -> Value {
    let response = send(
        app,
        request(Method::GET, "/api/v1/search?q=report", token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

#[sqlx::test(migrations = "./migrations")]
async fn effective_permission_deny_expiry_and_shared_search_visibility(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let carol = create_user(&pool, admin.tenant_id, "carol").await;
    let alice_space = personal_space(&pool, alice).await;
    let bob_token = token_for(&pool, bob, "bob-authz").await;
    let carol_token = token_for(&pool, carol, "carol-authz").await;
    let app = router(AppState::with_db(pool.clone()));

    let folder = metadata::create_folder(&pool, alice, alice_space, None, "Docs")
        .await
        .expect("folder");
    let file = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(folder.id),
        "report.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");

    // A cross-space node grant makes a shared node searchable for Bob.
    metadata::set_grant(
        &pool,
        alice,
        metadata::NodeRef::Folder(folder.id),
        GranteeType::User,
        bob,
        SpaceRole::Viewer,
    )
    .await
    .expect("share folder with bob");
    let found = search_report(&app, &bob_token).await;
    assert_eq!(found["total"], 1);
    assert_eq!(found["items"][0]["nodeId"], file.id.to_string());

    // Effective permission is visible with its grant source.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/nodes/{}/permissions/effective", file.id),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let effective = json_body(response).await;
    assert_eq!(effective["allowed"], true);
    assert_eq!(effective["effectiveRole"], "viewer");
    assert_eq!(effective["source"], "grant");
    assert_eq!(effective["grants"].as_array().map(Vec::len), Some(1));

    // Explicit deny overrides the inherited folder allow and hides search hits.
    metadata::set_grant_with_options(
        &pool,
        alice,
        metadata::NodeRef::File(file.id),
        GranteeType::User,
        bob,
        SpaceRole::Viewer,
        GrantEffect::Deny,
        None,
    )
    .await
    .expect("deny file");
    let access = cloudfile::authz::effective_access(&pool, bob, file.id)
        .await
        .expect("effective access");
    assert!(access.denied);
    assert!(access.effective_role.is_none());
    assert!(!access.has(Permission::View));
    assert_eq!(search_report(&app, &bob_token).await["total"], 0);

    // The folder owner cannot be locked out by a deny grant on their own node.
    metadata::set_grant_with_options(
        &pool,
        alice,
        metadata::NodeRef::Folder(folder.id),
        GranteeType::User,
        alice,
        SpaceRole::Viewer,
        GrantEffect::Deny,
        None,
    )
    .await
    .expect("owner deny ignored");
    let owner_access = cloudfile::authz::effective_access(&pool, alice, file.id)
        .await
        .expect("owner access");
    assert_eq!(owner_access.effective_role, Some(SpaceRole::Owner));
    assert!(!owner_access.denied);

    // Expired grants no longer contribute to effective permission or search.
    let expiry = Utc::now() + Duration::hours(1);
    metadata::set_grant_with_options(
        &pool,
        alice,
        metadata::NodeRef::File(file.id),
        GranteeType::User,
        carol,
        SpaceRole::Viewer,
        GrantEffect::Allow,
        Some(expiry),
    )
    .await
    .expect("carol grant");
    assert_eq!(search_report(&app, &carol_token).await["total"], 1);
    sqlx::query(
        "UPDATE node_grant SET expires_at = now() - interval '1 minute' \
         WHERE node_id = $1 AND grantee_id = $2",
    )
    .bind(file.id)
    .bind(carol)
    .execute(&pool)
    .await
    .expect("expire grant");
    assert_eq!(search_report(&app, &carol_token).await["total"], 0);
    let expired = cloudfile::authz::effective_access(&pool, carol, file.id)
        .await
        .expect("expired access");
    assert!(expired.effective_role.is_none());
}

#[sqlx::test(migrations = "./migrations")]
async fn bulk_grants_are_atomic_and_support_expiry_and_revoke(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let carol = create_user(&pool, admin.tenant_id, "carol").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-bulk").await;
    let bob_token = token_for(&pool, bob, "bob-bulk").await;
    let app = router(AppState::with_db(pool.clone()));

    let folder = metadata::create_folder(&pool, alice, alice_space, None, "Bulk")
        .await
        .expect("folder");
    let file = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(folder.id),
        "report-bulk.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");
    let expires_at = Utc::now() + Duration::hours(2);

    // One invalid entry rolls back the whole atomic batch.
    let invalid_bulk = json!({
        "entries": [
            {
                "nodeId": file.id,
                "granteeType": "user",
                "granteeId": bob,
                "permission": "viewer",
                "effect": "allow"
            },
            {
                "nodeId": folder.id,
                "granteeType": "user",
                "granteeId": Uuid::now_v7(),
                "permission": "editor",
                "effect": "allow"
            }
        ]
    });
    let response = send(
        &app,
        request(
            Method::POST,
            "/api/v1/grants/bulk",
            &alice_token,
            Some(invalid_bulk),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let grant_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node_grant WHERE node_id = ANY($1)")
            .bind(vec![folder.id, file.id])
            .fetch_one(&pool)
            .await
            .expect("grant count");
    assert_eq!(grant_count, 0);

    let valid_bulk = json!({
        "entries": [
            {
                "nodeId": file.id,
                "granteeType": "user",
                "granteeId": bob,
                "permission": "viewer",
                "effect": "allow",
                "expiresAt": expires_at
            },
            {
                "nodeId": folder.id,
                "granteeType": "user",
                "granteeId": carol,
                "permission": "editor",
                "effect": "allow",
                "expiresAt": null
            }
        ]
    });
    let response = send(
        &app,
        request(
            Method::POST,
            "/api/v1/grants/bulk",
            &alice_token,
            Some(valid_bulk),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/search?q=report-bulk&spaceId={}", alice_space),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["total"], 1);

    let bob_access = cloudfile::authz::effective_access(&pool, bob, file.id)
        .await
        .expect("bob access");
    assert_eq!(bob_access.effective_role, Some(SpaceRole::Viewer));
    let carol_access = cloudfile::authz::effective_access(&pool, carol, folder.id)
        .await
        .expect("carol access");
    assert_eq!(carol_access.effective_role, Some(SpaceRole::Editor));

    let revoke = json!({
        "entries": [
            {
                "nodeId": file.id,
                "granteeType": "user",
                "granteeId": bob
            },
            {
                "nodeId": folder.id,
                "granteeType": "user",
                "granteeId": carol
            }
        ]
    });
    let response = send(
        &app,
        request(
            Method::DELETE,
            "/api/v1/grants/bulk",
            &alice_token,
            Some(revoke),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let grant_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node_grant WHERE node_id = ANY($1)")
            .bind(vec![folder.id, file.id])
            .fetch_one(&pool)
            .await
            .expect("grant count after revoke");
    assert_eq!(grant_count, 0);
}
