use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    favorites::{self, FavoriteError},
    identity::{bootstrap_local_admin, create_api_token},
    metadata::{self, GranteeType, NodeRef},
    router,
    spaces::{SpaceRole, ensure_personal_space},
    state::AppState,
    trash,
};
use http_body_util::BodyExt;
use serde_json::Value;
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
    .expect("user");
    ensure_personal_space(pool, user_id)
        .await
        .expect("personal space");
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

fn request(method: Method, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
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

#[sqlx::test(migrations = "./migrations")]
async fn favorites_permissions_grants_search_listing_and_lifecycle(pool: PgPool) {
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
    let space_id = personal_space(&pool, alice).await;
    let folder = metadata::create_folder(&pool, alice, space_id, None, "Projects")
        .await
        .expect("folder");
    let file = metadata::create_file(
        &pool,
        alice,
        space_id,
        Some(folder.id),
        "plan.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");

    // The owner can favorite both folders and files; duplicates are idempotent.
    favorites::set_favorite(&pool, alice, folder.id)
        .await
        .expect("favorite folder");
    favorites::set_favorite(&pool, alice, file.id)
        .await
        .expect("favorite file");
    favorites::set_favorite(&pool, alice, file.id)
        .await
        .expect("duplicate favorite is idempotent");
    let page = favorites::list_favorites(&pool, alice, 50, 0)
        .await
        .expect("list");
    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 2);
    assert!(page.items.iter().any(|item| item.node_id == folder.id));
    assert!(page.items.iter().any(|item| item.node_id == file.id));
    assert_eq!(page.items[0].space_name, "alice 的个人空间");

    // Bob has no access until a viewer grant on the folder is inherited by the file.
    assert!(matches!(
        favorites::set_favorite(&pool, bob, file.id).await,
        Err(FavoriteError::Forbidden)
    ));
    metadata::set_grant(
        &pool,
        alice,
        NodeRef::Folder(folder.id),
        GranteeType::User,
        bob,
        SpaceRole::Viewer,
    )
    .await
    .expect("share folder");
    favorites::set_favorite(&pool, bob, file.id)
        .await
        .expect("bob favorites shared file");
    let bob_page = favorites::list_favorites(&pool, bob, 50, 0)
        .await
        .expect("bob list");
    assert_eq!(bob_page.total, 1);
    assert_eq!(bob_page.items[0].node_id, file.id);

    // An explicit deny hides the favorite from listings without deleting the row.
    sqlx::query(
        "INSERT INTO node_grant \
         (id, tenant_id, node_id, grantee_type, grantee_id, permission, effect, created_by) \
         VALUES ($1, $2, $3, 'user', $4, 'viewer', 'deny', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(admin.tenant_id)
    .bind(file.id)
    .bind(bob)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("deny grant");
    assert_eq!(
        favorites::list_favorites(&pool, bob, 50, 0)
            .await
            .expect("hidden")
            .total,
        0
    );
    let row_still_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM favorite WHERE user_id = $1 AND node_id = $2)",
    )
    .bind(bob)
    .bind(file.id)
    .fetch_one(&pool)
    .await
    .expect("favorite row");
    assert!(row_still_exists);
    sqlx::query("DELETE FROM node_grant WHERE node_id = $1 AND grantee_id = $2")
        .bind(file.id)
        .bind(bob)
        .execute(&pool)
        .await
        .expect("remove deny");
    assert_eq!(
        favorites::list_favorites(&pool, bob, 50, 0)
            .await
            .expect("visible again")
            .total,
        1
    );

    // Trash hides without deleting; restore restores visibility; purge cascades.
    trash::trash_node(&pool, alice, file.id)
        .await
        .expect("trash");
    let trashed = favorites::list_favorites(&pool, alice, 50, 0)
        .await
        .expect("trash list");
    assert_eq!(trashed.total, 1);
    assert_eq!(trashed.items[0].node_id, folder.id);
    trash::restore_node(&pool, alice, file.id)
        .await
        .expect("restore");
    assert_eq!(
        favorites::list_favorites(&pool, alice, 50, 0)
            .await
            .expect("restored")
            .total,
        2
    );
    trash::trash_node(&pool, alice, file.id)
        .await
        .expect("trash again");
    trash::purge_node(&pool, alice, file.id)
        .await
        .expect("purge");
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM favorite WHERE node_id = $1")
        .bind(file.id)
        .fetch_one(&pool)
        .await
        .expect("favorite cascade");
    assert_eq!(remaining, 0);

    // HTTP contract and pagination.
    let alice_token = token_for(&pool, alice, "alice-fav").await;
    let app = router(AppState::with_db(pool.clone()));
    let response = send(
        &app,
        request(
            Method::PUT,
            &format!("/api/v1/nodes/{}/favorite", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        request(
            Method::PUT,
            &format!("/api/v1/nodes/{}/favorite", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/favorites?limit=10&offset=0",
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["total"], 1);
    assert_eq!(body["limit"], 10);
    assert_eq!(body["items"][0]["nodeId"], folder.id.to_string());
    assert_eq!(body["items"][0]["kind"], "folder");
    assert_eq!(body["items"][0]["spaceName"], "alice 的个人空间");

    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/nodes/{}/favorite", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/nodes/{}/favorite", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/nodes/{}/favorite", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
