use axum::{
    Router,
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    router,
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

async fn token_for(pool: &PgPool, user_id: Uuid, name: &str, scopes: &[&str]) -> String {
    create_api_token(
        pool,
        user_id,
        name,
        &scopes
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        None,
    )
    .await
    .expect("api token created")
    .token
}

async fn send(app: &Router, request: Request<Body>) -> Response<Body> {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

async fn json_body(response: Response<Body>) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body can be collected")
        .to_bytes();
    serde_json::from_slice(&body).expect("response is JSON")
}

fn api_request(method: Method, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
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
    builder.body(body).expect("valid request")
}

#[sqlx::test(migrations = "./migrations")]
async fn spaces_and_metadata_api_flow_with_grants_and_scopes(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let alice_token = token_for(&pool, alice, "alice-full", &["spaces:read", "spaces:write"]).await;
    let alice_readonly = token_for(&pool, alice, "alice-readonly", &["spaces:read"]).await;
    let bob_token = token_for(&pool, bob, "bob-full", &["spaces:read", "spaces:write"]).await;
    let app = router(AppState::with_db(pool));

    // List spaces: each user sees only their personal space with owner role.
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/spaces", &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let spaces = json_body(response).await;
    assert_eq!(spaces.as_array().map(Vec::len), Some(1));
    assert_eq!(spaces[0]["kind"], "personal");
    assert_eq!(spaces[0]["role"], "owner");
    let alice_space = spaces[0]["id"].as_str().expect("space id").to_owned();
    assert_eq!(spaces[0]["ownerUserId"], alice.to_string());

    // Read-only tokens cannot create folders.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            &alice_readonly,
            Some(json!({ "name": "Blocked" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let error = json_body(response).await;
    assert_eq!(error["error"]["code"], "insufficient_scope");

    // Owner creates a folder tree and a zero-byte file.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            &alice_token,
            Some(json!({ "name": "Docs" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let docs = json_body(response).await;
    let docs_id = docs["id"].as_str().expect("folder id").to_owned();
    assert_eq!(docs["name"], "Docs");
    assert!(docs["parentId"].is_null());

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            &alice_token,
            Some(json!({ "name": "Nested", "parentId": docs_id })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let nested = json_body(response).await;
    let nested_id = nested["id"].as_str().expect("nested id").to_owned();

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/files"),
            &alice_token,
            Some(json!({
                "name": "README.txt",
                "contentType": "text/plain",
                "sizeBytes": 0,
                "parentId": docs_id
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let file = json_body(response).await;
    let file_id = file["id"].as_str().expect("file id").to_owned();
    assert_eq!(file["sizeBytes"], 0);
    assert!(file["blobId"].is_null());

    // File endpoints: fetch and rename.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/files/{file_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["name"], "README.txt");

    let response = send(
        &app,
        api_request(
            Method::PATCH,
            &format!("/api/v1/files/{file_id}"),
            &alice_token,
            Some(json!({ "name": "README.md" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["name"], "README.md");

    // Non-empty files without a committed blob are rejected.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/files"),
            &alice_token,
            Some(json!({ "name": "raw.bin", "sizeBytes": 12 })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Root listing returns folders and files; folder listing returns children.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/spaces/{alice_space}/entries"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    assert_eq!(entries.as_array().map(Vec::len), Some(1));
    assert_eq!(entries[0]["name"], "Docs");
    assert_eq!(entries[0]["kind"], "folder");

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/folders/{docs_id}/entries"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    let names: Vec<_> = entries
        .as_array()
        .expect("entries array")
        .iter()
        .map(|entry| entry["name"].as_str().unwrap_or_default())
        .collect();
    assert!(names.contains(&"Nested"));
    assert!(names.contains(&"README.md"));
    assert_eq!(names.len(), 2);

    // Move the file to the root and then delete it.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/files/{file_id}/move"),
            &alice_token,
            Some(json!({ "parentId": null })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(json_body(response).await["parentId"].is_null());

    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/files/{file_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/files/{file_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Rename, cycle rejection, move, and delete protections.
    let response = send(
        &app,
        api_request(
            Method::PATCH,
            &format!("/api/v1/folders/{docs_id}"),
            &alice_token,
            Some(json!({ "name": "Documents" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["name"], "Documents");

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/folders/{docs_id}/move"),
            &alice_token,
            Some(json!({ "parentId": nested_id })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Deleting a non-empty folder moves its subtree into the recycle bin;
    // restore it to continue the grant tests against the same tree.
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/folders/{docs_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/folders/{docs_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/trash/folder/{docs_id}/restore"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/folders/{docs_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    // Bob cannot see anything in Alice's personal space.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/folders/{docs_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Alice grants viewer on Documents; Bob can read inherited entries but
    // cannot mutate or list the space root.
    let grant_uri = format!("/api/v1/grants/folder/{docs_id}/user/{}", bob);
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &grant_uri,
            &alice_token,
            Some(json!({ "permission": "viewer" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/folders/{docs_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/folders/{docs_id}/entries"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/spaces/{alice_space}/entries"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            &bob_token,
            Some(json!({ "name": "Intrusion", "parentId": docs_id })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // Upgrade to editor and Bob can create inside the shared folder.
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &grant_uri,
            &alice_token,
            Some(json!({ "permission": "editor" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            &bob_token,
            Some(json!({ "name": "Draft", "parentId": docs_id })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let draft = json_body(response).await;
    let draft_id = draft["id"].as_str().expect("draft id").to_owned();
    assert_eq!(draft["createdBy"], bob.to_string());

    // Owner grants cannot be created on a node.
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &grant_uri,
            &alice_token,
            Some(json!({ "permission": "owner" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Removing the grant revokes access immediately.
    let response = send(
        &app,
        api_request(Method::DELETE, &grant_uri, &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/folders/{docs_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Bob cleans up the folder he created while he had editor access (now
    // revoked, so cleanup is done by Alice after deleting children).
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/folders/{draft_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
async fn teams_spaces_and_member_roles_over_http(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let alice_token = token_for(&pool, alice, "alice", &["spaces:read", "spaces:write"]).await;
    let bob_token = token_for(&pool, bob, "bob", &["spaces:read", "spaces:write"]).await;
    let app = router(AppState::with_db(pool));

    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/teams",
            &alice_token,
            Some(json!({ "name": "Platform", "description": "Core team" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let team = json_body(response).await;
    let team_id = team["id"].as_str().expect("team id").to_owned();
    assert_eq!(team["name"], "Platform");

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/teams/{team_id}/spaces"),
            &alice_token,
            Some(json!({ "name": "Shared files", "description": "Team documents" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let space = json_body(response).await;
    let space_id = space["id"].as_str().expect("space id").to_owned();
    assert_eq!(space["kind"], "team");
    assert_eq!(space["teamId"], team_id);
    assert_eq!(space["role"], "owner");

    // Bob is not a space member yet.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/spaces/{space_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Alice adds Bob as editor through the space member endpoint.
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &format!("/api/v1/spaces/{space_id}/members/{bob}"),
            &alice_token,
            Some(json!({ "role": "editor" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/spaces/{space_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["role"], "editor");

    // Editors cannot manage members.
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &format!("/api/v1/spaces/{space_id}/members/{alice}"),
            &bob_token,
            Some(json!({ "role": "viewer" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // Invalid role names are rejected with a clear 400.
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &format!("/api/v1/spaces/{space_id}/members/{bob}"),
            &alice_token,
            Some(json!({ "role": "superuser" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Team membership endpoints mirror the same role model.
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &format!("/api/v1/teams/{team_id}/members/{bob}"),
            &alice_token,
            Some(json!({ "role": "admin" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/teams/{team_id}/members/{alice}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
}
