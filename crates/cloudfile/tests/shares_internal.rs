use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token, ensure_tenant},
    metadata, router,
    spaces::ensure_personal_space,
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
    .expect("user");
    ensure_personal_space(pool, user_id).await.expect("space");
    user_id
}

async fn personal_space(pool: &PgPool, user_id: Uuid) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM space WHERE kind = 'personal' AND owner_user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("space id")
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

async fn send(app: &Router, request: Request<Body>) -> axum::response::Response {
    app.clone().oneshot(request).await.expect("request")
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

fn request(method: Method, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    builder.body(body).expect("request")
}

#[sqlx::test(migrations = "./migrations")]
async fn internal_shares_lists_boundary_path_and_permissions(pool: PgPool) {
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
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-shares").await;
    let bob_token = token_for(&pool, bob, "bob-shares").await;
    let app = router(AppState::with_db(pool.clone()));

    let parent = metadata::create_folder(&pool, alice, alice_space, None, "Parent")
        .await
        .expect("parent");
    let shared = metadata::create_folder(&pool, alice, alice_space, Some(parent.id), "Shared")
        .await
        .expect("shared");
    let child = metadata::create_folder(&pool, alice, alice_space, Some(shared.id), "Child")
        .await
        .expect("child");
    let file = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(child.id),
        "inside.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");

    // Grant Bob viewer on the Shared folder (not on Parent).
    let response = send(
        &app,
        request(
            Method::PUT,
            &format!("/api/v1/nodes/{}/grants/user/{bob}", shared.id),
            &alice_token,
            Some(json!({ "permission": "viewer" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Bob's accessible breadcrumb stops at the granted folder boundary.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/folders/{}/path", child.id),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let path = json_body(response).await;
    let names: Vec<_> = path
        .as_array()
        .expect("path")
        .iter()
        .map(|folder| folder["name"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(names, vec!["Shared", "Child"]);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/folders/{}/path", parent.id),
            &bob_token,
            None,
        ),
    )
    .await;
    assert!(matches!(
        response.status(),
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ));

    // Bob still can browse the shared folder and list its file.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/folders/{}/entries", shared.id),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    assert_eq!(entries.as_array().expect("entries")[0]["name"], "Child");

    // Received shares show the grant root with space/permission metadata.
    let response = send(
        &app,
        request(Method::GET, "/api/v1/shares/received", &bob_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let received = json_body(response).await;
    let items = received.as_array().expect("received");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "folder");
    assert_eq!(items[0]["nodeId"], shared.id.to_string());
    assert_eq!(items[0]["name"], "Shared");
    assert_eq!(items[0]["spaceId"], alice_space.to_string());
    assert_eq!(items[0]["permission"], "viewer");
    assert_eq!(items[0]["granteeType"], "user");
    assert_eq!(items[0]["spaceKind"], "personal");
    assert_eq!(items[0]["sourcePath"], "/Parent/Shared");
    assert!(items[0]["grantId"].is_string());
    assert_eq!(items[0]["sharedBy"]["displayName"], "alice");
    assert_eq!(items[0]["sharedBy"]["userId"], alice.to_string());

    // Tenant-scoped public profile endpoint returns full public fields to
    // authenticated users in the same tenant, and never to anonymous callers.
    sqlx::query(
        "INSERT INTO local_credential (id, user_id, username, password_hash) \
         VALUES ($1, $2, 'alice', 'test-hash')",
    )
    .bind(Uuid::now_v7())
    .bind(alice)
    .execute(&pool)
    .await
    .expect("local credential");
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/users/{alice}/profile"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let profile = json_body(response).await;
    assert_eq!(profile["id"], alice.to_string());
    assert_eq!(profile["username"], "alice");
    assert_eq!(profile["displayName"], "alice");
    assert_eq!(profile["email"], "alice@example.test");
    assert_eq!(profile["status"], "active");
    let anonymous = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/v1/users/{alice}/profile"))
        .body(Body::empty())
        .expect("request");
    let response = send(&app, anonymous).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let other_tenant = ensure_tenant(&pool, "other", "Other tenant")
        .await
        .expect("other tenant");
    let carol = create_user(&pool, other_tenant, "carol").await;
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/users/{carol}/profile"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Outgoing list is visible to the grantor/admin; Bob has none.
    let response = send(
        &app,
        request(Method::GET, "/api/v1/shares/outgoing", &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let outgoing = json_body(response).await;
    let items = outgoing.as_array().expect("outgoing");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["name"], "Shared");
    assert_eq!(items[0]["granteeId"], bob.to_string());
    assert_eq!(items[0]["granteeName"], "bob");
    assert_eq!(items[0]["permission"], "viewer");
    let response = send(
        &app,
        request(Method::GET, "/api/v1/shares/outgoing", &bob_token, None),
    )
    .await;
    assert_eq!(
        json_body(response).await.as_array().expect("empty").len(),
        0
    );

    // Node grant list requires space admin/owner.
    let grant_uri = format!("/api/v1/nodes/{}/grants", shared.id);
    let response = send(&app, request(Method::GET, &grant_uri, &bob_token, None)).await;
    assert!(matches!(
        response.status(),
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ));
    let response = send(&app, request(Method::GET, &grant_uri, &alice_token, None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let grants = json_body(response).await;
    assert_eq!(grants.as_array().expect("grants")[0]["granteeName"], "bob");

    // Public links management list (metadata only) for creator.
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/nodes/{}/share-links", shared.id),
            &alice_token,
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let created_token = created["token"].as_str().expect("token").to_owned();
    assert!(Uuid::parse_str(&created_token).is_ok());
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/shares/public-links",
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let links = json_body(response).await;
    let items = links.as_array().expect("links");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["name"], "Shared");
    assert_eq!(items[0]["kind"], "folder");
    assert_eq!(items[0]["tokenPrefix"].as_str().expect("prefix").len(), 12);
    assert_eq!(items[0]["token"], created_token);

    // Revoking the grant removes Bob's received share and folder access.
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/nodes/{}/grants/user/{bob}", shared.id),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(Method::GET, "/api/v1/shares/received", &bob_token, None),
    )
    .await;
    assert_eq!(
        json_body(response)
            .await
            .as_array()
            .expect("received")
            .len(),
        0
    );
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/folders/{}", shared.id),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // File grant still appears as a received file with size/content type.
    let root_file = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(child.id),
        "granted.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("root file");
    let response = send(
        &app,
        request(
            Method::PUT,
            &format!("/api/v1/nodes/{}/grants/user/{bob}", root_file.id),
            &alice_token,
            Some(json!({ "permission": "viewer" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(Method::GET, "/api/v1/shares/received", &bob_token, None),
    )
    .await;
    let received = json_body(response).await;
    let items = received.as_array().expect("received");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "file");
    assert_eq!(items[0]["nodeId"], root_file.id.to_string());
    assert!(file.id != root_file.id);
}
