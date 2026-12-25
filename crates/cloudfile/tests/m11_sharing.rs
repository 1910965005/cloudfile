use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    router,
    spaces::{self, ensure_personal_space},
    state::AppState,
};
use cloudfile_storage::{S3Config, S3Storage};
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

fn storage_from_env() -> S3Storage {
    S3Storage::new(S3Config::from_env().expect("S3 env"))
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

async fn bytes_body(response: axum::response::Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes()
        .to_vec()
}

fn request(method: Method, uri: &str, token: Option<&str>, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    builder.body(body).expect("request")
}

async fn upload_bytes(
    app: &Router,
    token: &str,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    bytes: &'static [u8],
    target_file_id: Option<Uuid>,
) -> Value {
    let mut body = json!({
        "name": name,
        "contentType": "text/plain",
        "sizeBytes": bytes.len(),
    });
    if let Some(parent) = parent_id {
        body["parentId"] = json!(parent);
    }
    if let Some(target) = target_file_id {
        body["targetFileId"] = json!(target);
    }
    let response = send(
        app,
        request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/uploads"),
            Some(token),
            Some(body),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED, "create upload");
    let created = json_body(response).await;
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let response = send(
        app,
        Request::builder()
            .method(Method::PUT)
            .uri(format!("/api/v1/uploads/{upload_id}/content"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_LENGTH, bytes.len().to_string())
            .body(Body::from(bytes.to_vec()))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK, "upload content");
    let response = send(
        app,
        request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            Some(token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK, "complete upload");
    json_body(response).await
}

#[sqlx::test(migrations = "./migrations")]
async fn share_password_limits_fixed_version_manifest_and_cookie(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-m11").await;
    let bob_token = token_for(&pool, bob, "bob-m11").await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    // Create a file with v1 content and upload v2.
    let v1_body = b"version-one";
    let v2_body = b"version-two-longer";
    let created = upload_bytes(
        &app,
        &alice_token,
        space_id,
        None,
        "report.txt",
        v1_body,
        None,
    )
    .await;
    let file_id = created["file"]["id"].as_str().expect("file id").to_owned();
    upload_bytes(
        &app,
        &alice_token,
        space_id,
        None,
        "report.txt",
        v2_body,
        Some(file_id.parse().expect("file uuid")),
    )
    .await;
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/versions"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let versions = json_body(response).await;
    let versions = versions.as_array().expect("versions array");
    let v1_id = versions
        .iter()
        .find(|item| item["versionNo"] == 1)
        .and_then(|item| item["id"].as_str())
        .expect("v1")
        .to_owned();

    // Create a protected, fixed-version share with view/download limits.
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/nodes/file/{file_id}/share-links"),
            Some(&alice_token),
            Some(json!({
                "password": "secret-pass",
                "maxDownloads": 1,
                "maxViews": 2,
                "pinnedVersionId": v1_id,
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created_share = json_body(response).await;
    let token = created_share["token"].as_str().expect("token").to_owned();
    let link_id = created_share["link"]["id"]
        .as_str()
        .expect("link id")
        .to_owned();
    assert_eq!(created_share["link"]["passwordProtected"], true);
    assert_eq!(created_share["link"]["maxDownloads"], 1);
    assert_eq!(created_share["link"]["maxViews"], 2);
    assert_eq!(created_share["link"]["pinnedVersionId"], v1_id.as_str());
    assert!(created_share["link"].get("passwordHash").is_none());

    // Locked metadata requires unlock.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "share_password_required"
    );

    // Wrong password is rejected with a distinct code and audited.
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/public/shares/{token}/unlock"),
            None,
            Some(json!({ "password": "wrong-password" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "invalid_share_password"
    );
    let failed_audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'share_link.unlock_failed'",
    )
    .fetch_one(&pool)
    .await
    .expect("audit count");
    assert_eq!(failed_audits, 1);

    // Unlock returns an access token plus an HttpOnly share cookie.
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/public/shares/{token}/unlock"),
            None,
            Some(json!({ "password": "secret-pass" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie_header = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie")
        .to_owned();
    assert!(cookie_header.contains("HttpOnly"));
    assert!(cookie_header.contains("cf_share_"));
    let cookie_pair = cookie_header
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned();
    let unlocked = json_body(response).await;
    let access = unlocked["accessToken"]
        .as_str()
        .expect("access token")
        .to_owned();

    // Metadata with the header consumes view 1 and returns pinned v1 size.
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/shares/{token}"))
            .header("x-share-access", &access)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let meta = json_body(response).await;
    assert_eq!(meta["name"], "report.txt");
    assert_eq!(meta["sizeBytes"], v1_body.len() as i64);
    assert_eq!(meta["passwordProtected"], true);

    // Metadata with the cookie consumes view 2.
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/shares/{token}"))
            .header(header::COOKIE, &cookie_pair)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    // View limit exhausted -> uniform 404.
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/shares/{token}"))
            .header("x-share-access", &access)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Download consumes the single allowance and returns fixed v1 bytes.
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/shares/{token}/content"))
            .header("x-share-access", &access)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_body(response).await, v1_body);
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/shares/{token}/content"))
            .header("x-share-access", &access)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Management list exposes counters without plaintext secrets.
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/shares/public-links",
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let links = json_body(response).await;
    assert_eq!(links[0]["viewCount"], 2);
    assert_eq!(links[0]["downloadCount"], 1);
    assert_eq!(links[0]["passwordProtected"], true);
    assert_eq!(links[0]["pinnedVersionNo"], 1);
    assert!(links[0].get("passwordHash").is_none());

    // A pinned version cannot be deleted while the share is active.
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/files/{file_id}/versions/{v1_id}"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // Revoke clears access sessions and releases the version pin.
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/share-links/{link_id}"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let sessions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM share_access_session WHERE share_link_id = $1")
            .bind(Uuid::parse_str(&link_id).expect("link uuid"))
            .fetch_one(&pool)
            .await
            .expect("session count");
    assert_eq!(sessions, 0);
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/files/{file_id}/versions/{v1_id}"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Folder manifest JSON + aria2 and password requirement.
    let folder = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/folders"),
            Some(&alice_token),
            Some(json!({ "name": "ManifestRoot" })),
        ),
    )
    .await;
    assert_eq!(folder.status(), StatusCode::CREATED);
    let folder_id = json_body(folder).await["id"]
        .as_str()
        .expect("folder id")
        .to_owned();
    upload_bytes(
        &app,
        &alice_token,
        space_id,
        Some(folder_id.parse().expect("folder uuid")),
        "manifest.txt",
        b"manifest bytes",
        None,
    )
    .await;
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/nodes/folder/{folder_id}/share-links"),
            Some(&alice_token),
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let folder_share = json_body(response).await;
    let folder_token = folder_share["token"].as_str().expect("token").to_owned();
    let folder_link_id = folder_share["link"]["id"].as_str().expect("id").to_owned();

    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/manifest?format=json"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let manifest = json_body(response).await;
    assert_eq!(manifest["name"], "ManifestRoot");
    let entries = manifest["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 1);
    assert!(
        entries[0]["path"]
            .as_str()
            .expect("path")
            .ends_with("manifest.txt")
    );
    assert!(
        entries[0]["downloadUrl"]
            .as_str()
            .expect("url")
            .contains("/s/")
    );

    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/manifest?format=aria2"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let text = String::from_utf8(bytes_body(response).await).expect("utf8");
    assert!(text.contains("out="));
    assert!(text.contains("manifest.txt"));
    assert!(text.contains("/download?path="));

    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/manifest?format=yaml"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // A file share cannot use the manifest endpoint.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}/manifest"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Password-protected folder requires unlock before manifest.
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/nodes/folder/{folder_id}/share-links"),
            Some(&alice_token),
            Some(json!({ "password": "folder-secret" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let locked_folder = json_body(response).await;
    let locked_token = locked_folder["token"].as_str().expect("token").to_owned();
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/public/shares/{locked_token}/manifest"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let unlock = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/public/shares/{locked_token}/unlock"),
            None,
            Some(json!({ "password": "folder-secret" })),
        ),
    )
    .await;
    assert_eq!(unlock.status(), StatusCode::OK);
    let locked_access = json_body(unlock).await["accessToken"]
        .as_str()
        .expect("token")
        .to_owned();
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/shares/{locked_token}/manifest"))
            .header("x-share-access", &locked_access)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    // Cleanup extra folder links.
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/share-links/{folder_link_id}"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Directory lookup and space member management.
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/directory/users?q=alice",
            Some(&bob_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let users = json_body(response).await;
    let users = users.as_array().expect("users");
    assert!(
        users
            .iter()
            .any(|user| user["email"] == "alice@example.test")
    );
    assert!(!users.is_empty());

    // Local administrators may have no email; lookup must still succeed.
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/directory/users?q=root.admin",
            Some(&bob_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let admin_users = json_body(response).await;
    let admin_users = admin_users.as_array().expect("admin users");
    assert_eq!(admin_users.len(), 1);
    assert!(admin_users[0]["email"].is_null());

    let team = spaces::create_team(&pool, alice, "Sharing Team", "")
        .await
        .expect("team");
    let team_space = spaces::create_team_space(&pool, alice, team.id, "Team Space", "")
        .await
        .expect("team space");
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/directory/teams?q=Sharing",
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let teams = json_body(response).await;
    assert_eq!(teams.as_array().expect("teams").len(), 1);
    assert_eq!(teams[0]["name"], "Sharing Team");

    // Non-members cannot list space members.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/spaces/{}/members", team_space.id),
            Some(&bob_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Alice adds Bob as editor; both can list members.
    let response = send(
        &app,
        request(
            Method::PUT,
            &format!("/api/v1/spaces/{}/members/{bob}", team_space.id),
            Some(&alice_token),
            Some(json!({ "role": "editor" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/spaces/{}/members", team_space.id),
            Some(&bob_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let members = json_body(response).await;
    let members = members.as_array().expect("members");
    assert!(
        members
            .iter()
            .any(|member| member["userId"] == bob.to_string() && member["role"] == "editor")
    );
    assert!(
        members
            .iter()
            .any(|member| member["userId"] == alice.to_string() && member["role"] == "owner")
    );

    // Update role then remove Bob; removed member loses access.
    let response = send(
        &app,
        request(
            Method::PUT,
            &format!("/api/v1/spaces/{}/members/{bob}", team_space.id),
            Some(&alice_token),
            Some(json!({ "role": "viewer" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/spaces/{}/members/{bob}", team_space.id),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/spaces/{}/members", team_space.id),
            Some(&bob_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
