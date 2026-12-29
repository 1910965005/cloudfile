use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    spaces::ensure_personal_space,
};
use cloudfile_dav::{handlers::DavState, router, settings::DavSettings};
use cloudfile_storage::{S3Config, S3Storage};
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

async fn text_body(response: axum::response::Response) -> String {
    String::from_utf8_lossy(
        &response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes(),
    )
    .into_owned()
}

fn basic(username: &str, token: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{username}:{token}")))
}

fn request(
    method: &str,
    uri: &str,
    auth: Option<&str>,
    extra: &[(&str, &str)],
    body: Vec<u8>,
    content_length: bool,
) -> Request<Body> {
    let method = Method::from_bytes(method.as_bytes()).expect("method");
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(auth) = auth {
        builder = builder.header(header::AUTHORIZATION, auth);
    }
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    if content_length {
        builder = builder.header(header::CONTENT_LENGTH, body.len().to_string());
    }
    builder.body(Body::from(body)).expect("request")
}

fn propfind_request(auth: &str, uri: &str, depth: &str) -> Request<Body> {
    request(
        "PROPFIND",
        uri,
        Some(auth),
        &[("Depth", depth), (header::CONTENT_TYPE.as_str(), "application/xml")],
        b"<?xml version=\"1.0\"?><d:propfind xmlns:d=\"DAV:\"><d:prop><d:resourcetype/><d:displayname/><d:getcontentlength/><d:getetag/><d:lockdiscovery/></d:prop></d:propfind>".to_vec(),
        true,
    )
}

fn propfind_body() -> Vec<u8> {
    b"<?xml version=\"1.0\"?><d:propfind xmlns:d=\"DAV:\"><d:prop><d:resourcetype/><d:displayname/><d:getcontentlength/><d:getetag/></d:prop></d:propfind>".to_vec()
}

fn lock_body(scope: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\"?><d:lockinfo xmlns:d=\"DAV:\"><d:lockscope><d:{scope}/></d:lockscope><d:locktype><d:write/></d:locktype><d:owner><d:href>alice</d:href></d:owner></d:lockinfo>"
    )
    .into_bytes()
}

#[sqlx::test(migrations = "../cloudfile/migrations")]
async fn webdav_gateway_core_operations_locks_versions_and_permissions(pool: PgPool) {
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
    let viewer = create_user(&pool, admin.tenant_id, "viewer").await;
    let space_id = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-dav").await;
    let bob_token = token_for(&pool, bob, "bob-dav").await;
    let viewer_token = token_for(&pool, viewer, "viewer-dav").await;
    sqlx::query(
        "INSERT INTO space_member (tenant_id, space_id, user_id, role) VALUES ($1, $2, $3, 'viewer')",
    )
    .bind(admin.tenant_id)
    .bind(space_id)
    .bind(viewer)
    .execute(&pool)
    .await
    .expect("viewer member");

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket");
    let settings = DavSettings {
        rate_limit_per_minute: 0,
        ..DavSettings::default()
    };
    let app = router(DavState::new(pool.clone(), storage.clone(), settings));

    // OPTIONS is public and advertises WebDAV class 1/2.
    let response = send(
        &app,
        request("OPTIONS", "/dav/", None, &[], Vec::new(), false),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers()["dav"].to_str().unwrap().contains("1, 2"));
    assert!(
        response.headers()["allow"]
            .to_str()
            .unwrap()
            .contains("PROPFIND")
    );

    // Cookie sessions are rejected; only API tokens are accepted.
    let response = send(
        &app,
        request(
            "PROPFIND",
            "/dav/me/",
            None,
            &[("Cookie", "cloudfile_session=not-a-token"), ("Depth", "0")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.headers().contains_key(header::WWW_AUTHENTICATE));

    // Wrong Basic username is rejected; matching email/display name works.
    let response = send(
        &app,
        request(
            "PROPFIND",
            "/dav/me/",
            Some(&basic("wrong-user", &alice_token)),
            &[("Depth", "0")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // PROPFIND root and personal space via Basic auth.
    let alice_basic = basic("alice", &alice_token);
    let response = send(
        &app,
        request(
            "PROPFIND",
            "/dav/",
            Some(&alice_basic),
            &[("Depth", "1")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::MULTI_STATUS);
    let body = text_body(response).await;
    assert!(body.contains("/dav/me/"));
    assert!(body.contains(&format!("/dav/spaces/{space_id}/")));

    let response = send(&app, propfind_request(&alice_basic, "/dav/me/", "0")).await;
    assert_eq!(response.status(), StatusCode::MULTI_STATUS);
    let body = text_body(response).await;
    assert!(body.contains("<d:collection/>"));
    assert!(body.contains("alice"));

    // Bearer auth works on the explicit space endpoint.
    let alice_bearer = format!("Bearer {alice_token}");
    let response = send(
        &app,
        request(
            "PROPFIND",
            &format!("/dav/spaces/{space_id}/"),
            Some(&alice_bearer),
            &[("Depth", "1")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::MULTI_STATUS);

    // MKCOL + conflict + body rejection.
    let response = send(
        &app,
        request(
            "MKCOL",
            "/dav/me/Docs/",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let response = send(
        &app,
        request(
            "MKCOL",
            "/dav/me/Docs",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    let response = send(
        &app,
        request(
            "MKCOL",
            "/dav/me/with-body",
            Some(&alice_basic),
            &[],
            b"body".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let response = send(
        &app,
        request(
            "MKCOL",
            "/dav/me/missing/child",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // PUT requires Content-Length and writes through the upload/version pipeline.
    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("Content-Type", "text/plain; charset=utf-8")],
            b"one".to_vec(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::LENGTH_REQUIRED);

    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("Content-Type", "text/plain; charset=utf-8")],
            b"one".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let first_etag = response.headers()["etag"].to_str().unwrap().to_owned();

    // PROPFIND depth 0 and depth 1 expose metadata + escaped href.
    let response = send(
        &app,
        propfind_request(&alice_basic, "/dav/me/Docs/hello%20world.txt", "0"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::MULTI_STATUS);
    let body = text_body(response).await;
    assert!(body.contains("hello world.txt"));
    assert!(body.contains("/dav/me/Docs/hello%20world.txt"));
    assert!(body.contains("<d:getcontentlength>3</d:getcontentlength>"));
    assert!(body.contains("<d:getcontenttype>text/plain</d:getcontenttype>"));
    assert!(body.contains(&first_etag));
    assert!(body.contains("<d:supportedlock>"));

    let response = send(&app, propfind_request(&alice_basic, "/dav/me/Docs/", "1")).await;
    assert_eq!(response.status(), StatusCode::MULTI_STATUS);
    let body = text_body(response).await;
    assert!(body.contains("/dav/me/Docs/hello%20world.txt"));

    // GET, HEAD and Range.
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE].to_str().unwrap(),
        "text/plain"
    );
    assert_eq!(bytes_body(response).await, b"one");

    let response = send(
        &app,
        request(
            "HEAD",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_LENGTH], "3");
    assert!(bytes_body(response).await.is_empty());

    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("Range", "bytes=1-2")],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response.headers()[header::CONTENT_RANGE].to_str().unwrap(),
        "bytes 1-2/3"
    );
    assert_eq!(bytes_body(response).await, b"ne");

    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("Range", "bytes=99-")],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */3");

    // Overwrite creates a new file version and changes ETag/content.
    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("Content-Type", "text/plain")],
            b"two!".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let second_etag = response.headers()["etag"].to_str().unwrap().to_owned();
    assert_ne!(first_etag, second_etag);
    let version_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_version v JOIN node f ON f.id = v.node_id \
         WHERE f.name = 'hello world.txt' AND f.space_id = $1",
    )
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .expect("versions");
    assert_eq!(version_count, 2);
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(bytes_body(response).await, b"two!");

    // Conditional requests.
    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("If-None-Match", "*")],
            b"nope".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("If-None-Match", &second_etag)],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);

    // Viewer can read but cannot write (even with spaces:write token scope).
    let viewer_basic = basic("viewer", &viewer_token);
    let response = send(
        &app,
        request(
            "GET",
            &format!("/dav/spaces/{space_id}/Docs/hello%20world.txt"),
            Some(&viewer_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &app,
        request(
            "PUT",
            &format!("/dav/spaces/{space_id}/Docs/viewer.txt"),
            Some(&viewer_basic),
            &[],
            b"no".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = send(
        &app,
        request(
            "MKCOL",
            &format!("/dav/spaces/{space_id}/viewer-folder"),
            Some(&viewer_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // Other users and cross-space destinations are isolated.
    let bob_bearer = format!("Bearer {bob_token}");
    let response = send(
        &app,
        request(
            "PROPFIND",
            &format!("/dav/spaces/{space_id}/"),
            Some(&bob_bearer),
            &[("Depth", "0")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let bob_space = personal_space(&pool, bob).await;
    let response = send(
        &app,
        request(
            "COPY",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[(
                "Destination",
                &format!("/dav/spaces/{bob_space}/stolen.txt"),
            )],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // MOVE rename within folder.
    let response = send(
        &app,
        request(
            "MOVE",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[("Destination", "/dav/me/Docs/renamed.txt")],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/hello%20world.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(bytes_body(response).await, b"two!");

    // COPY file and recursive folder copy.
    let response = send(
        &app,
        request(
            "COPY",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[("Destination", "/dav/me/Docs/copy.txt")],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/copy.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(bytes_body(response).await, b"two!");
    let response = send(
        &app,
        request(
            "COPY",
            "/dav/me/Docs/",
            Some(&alice_basic),
            &[("Destination", "/dav/me/DocsCopy/"), ("Depth", "infinity")],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/DocsCopy/copy.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(bytes_body(response).await, b"two!");
    // Overwrite: F on existing destination is rejected with 412.
    let response = send(
        &app,
        request(
            "COPY",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[("Destination", "/dav/me/Docs/copy.txt"), ("Overwrite", "F")],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);

    // LOCK blocks writes without a token, allows writes with the token, and
    // UNLOCK releases it. Locks are persisted in dav_lock.
    let response = send(
        &app,
        request(
            "LOCK",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[("Timeout", "Second-300")],
            lock_body("exclusive"),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let lock_token = response.headers()["lock-token"]
        .to_str()
        .unwrap()
        .trim_matches(|ch| ch == '<' || ch == '>')
        .to_owned();
    assert!(lock_token.starts_with("urn:uuid:"));
    let body = text_body(response).await;
    assert!(body.contains("<d:lockdiscovery>"));
    assert!(body.contains("Second-"));
    let lock_count: i64 = sqlx::query_scalar("SELECT count(*) FROM dav_lock WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("locks");
    assert_eq!(lock_count, 1);

    let response = send(
        &app,
        request(
            "LOCK",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[],
            lock_body("exclusive"),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::LOCKED);

    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[],
            b"blocked".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::LOCKED);

    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[("If", &format!("(<{lock_token}>)"))],
            b"updated".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &app,
        request(
            "UNLOCK",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[("Lock-Token", &format!("<{lock_token}>"))],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let lock_count: i64 = sqlx::query_scalar("SELECT count(*) FROM dav_lock WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("locks after unlock");
    assert_eq!(lock_count, 0);

    // Expired locks are ignored lazily.
    let response = send(
        &app,
        request(
            "LOCK",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[("Timeout", "Second-1")],
            lock_body("exclusive"),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/renamed.txt",
            Some(&alice_basic),
            &[],
            b"after-expiry".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Quota exhaustion maps to 507 Insufficient Storage.
    sqlx::query(
        "UPDATE space_quota SET quota_bytes = used_bytes + reserved_bytes WHERE space_id = $1",
    )
    .bind(space_id)
    .execute(&pool)
    .await
    .expect("tight quota");
    let response = send(
        &app,
        request(
            "PUT",
            "/dav/me/Docs/quota.txt",
            Some(&alice_basic),
            &[],
            b"over quota".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INSUFFICIENT_STORAGE);
    sqlx::query("UPDATE space_quota SET quota_bytes = 107374182400 WHERE space_id = $1")
        .bind(space_id)
        .execute(&pool)
        .await
        .expect("restore quota");

    // DELETE moves to the recycle bin.
    let response = send(
        &app,
        request(
            "DELETE",
            "/dav/me/Docs/copy.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            "GET",
            "/dav/me/Docs/copy.txt",
            Some(&alice_basic),
            &[],
            Vec::new(),
            false,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let trashed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node WHERE kind = 'file' AND space_id = $1 AND name = 'copy.txt' \
         AND deleted_at IS NOT NULL AND trash_batch IS NOT NULL",
    )
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .expect("trashed");
    assert_eq!(trashed, 1);

    // Revoked token stops working immediately.
    let record = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, name FROM api_token WHERE user_id = $1 AND name = 'alice-dav'",
    )
    .bind(alice)
    .fetch_one(&pool)
    .await
    .expect("token record");
    assert_eq!(record.1, "alice-dav");
    sqlx::query("UPDATE api_token SET revoked_at = now() WHERE id = $1")
        .bind(record.0)
        .execute(&pool)
        .await
        .expect("revoke");
    let response = send(
        &app,
        request(
            "PROPFIND",
            "/dav/me/",
            Some(&alice_basic),
            &[("Depth", "0")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let _ = json_body;
}

#[sqlx::test(migrations = "../cloudfile/migrations")]
async fn webdav_token_scope_errors_and_rate_limit(pool: PgPool) {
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
    let space_id = personal_space(&pool, alice).await;
    let read_token = create_api_token(
        &pool,
        alice,
        "webdav-readonly",
        &["spaces:read".to_owned()],
        None,
    )
    .await
    .expect("read token")
    .token;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket");
    let settings = DavSettings {
        rate_limit_per_minute: 2,
        ..DavSettings::default()
    };
    let app = router(DavState::new(pool.clone(), storage, settings));
    let auth = format!("Bearer {read_token}");

    // Read-only token can browse.
    let response = send(
        &app,
        request(
            "PROPFIND",
            &format!("/dav/spaces/{space_id}/"),
            Some(&auth),
            &[("Depth", "0")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::MULTI_STATUS);

    // Write requires spaces:write scope even before touching the filesystem.
    let response = send(
        &app,
        request(
            "PUT",
            &format!("/dav/spaces/{space_id}/no-write.txt"),
            Some(&auth),
            &[],
            b"no".to_vec(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = text_body(response).await;
    assert!(body.contains("need-privileges"));

    // Second read succeeds, third authenticated request exceeds the limit of 2/min.
    let response = send(
        &app,
        request(
            "PROPFIND",
            &format!("/dav/spaces/{space_id}/"),
            Some(&auth),
            &[("Depth", "0")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::MULTI_STATUS);
    let response = send(
        &app,
        request(
            "PROPFIND",
            &format!("/dav/spaces/{space_id}/"),
            Some(&auth),
            &[("Depth", "0")],
            propfind_body(),
            true,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}
