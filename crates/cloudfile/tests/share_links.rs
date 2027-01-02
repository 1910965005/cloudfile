use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    metadata, router,
    spaces::ensure_personal_space,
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
    .expect("personal space exists")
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

fn storage_from_env() -> S3Storage {
    S3Storage::new(S3Config::from_env().expect("S3 env is configured"))
}

async fn send(app: &Router, request: Request<Body>) -> axum::response::Response {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

async fn json_body(response: axum::response::Response) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes();
    serde_json::from_slice(&body).expect("response is JSON")
}

async fn bytes_body(response: axum::response::Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes()
        .to_vec()
}

fn json_request(
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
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
    builder.body(body).expect("valid request")
}

async fn create_file_with_blob(
    pool: &PgPool,
    storage: &S3Storage,
    user_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    body: &'static [u8],
) -> (metadata::File, Uuid) {
    let blob_id = Uuid::now_v7();
    let key = format!("blobs/{blob_id}");
    storage
        .put_object(&key, bytes::Bytes::from_static(body))
        .await
        .expect("blob stored");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, (SELECT tenant_id FROM space WHERE id = $2), $3, $4, $5, \
                 'CRC64NVME', 'text/plain', 'committed', $6)",
    )
    .bind(blob_id)
    .bind(space_id)
    .bind(storage.bucket())
    .bind(&key)
    .bind(body.len() as i64)
    .bind(user_id)
    .execute(pool)
    .await
    .expect("blob row");
    let file = metadata::create_file(
        pool,
        user_id,
        space_id,
        parent_id,
        name,
        Some("text/plain"),
        body.len() as i64,
        Some(blob_id),
    )
    .await
    .expect("file created");
    (file, blob_id)
}

#[sqlx::test(migrations = "./migrations")]
async fn file_and_folder_share_links_crud_expiry_and_public_access(pool: PgPool) {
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
    let alice_token = token_for(
        &pool,
        alice,
        "alice-share",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let bob_token = token_for(&pool, bob, "bob-share", &["spaces:read", "spaces:write"]).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let (file, file_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        None,
        "hello.txt",
        b"hello share",
    )
    .await;
    let (outside_file, outside_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        None,
        "outside.txt",
        b"nope",
    )
    .await;

    // Create file share link.
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/nodes/{}/share-links", file.id),
            Some(&alice_token),
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let token = created["token"].as_str().expect("token").to_owned();
    assert!(Uuid::parse_str(&token).is_ok());
    let link_id = created["link"]["id"].as_str().expect("link id").to_owned();
    assert_eq!(created["link"]["kind"], "file");
    assert_eq!(created["link"]["permission"], "read");
    let hash: String = sqlx::query_scalar("SELECT token_hash FROM share_link WHERE id = $1")
        .bind(Uuid::parse_str(&link_id).expect("link uuid"))
        .fetch_one(&pool)
        .await
        .expect("token hash");
    assert_eq!(hash.len(), 64);
    assert_ne!(hash, token);
    let stored_token: Option<String> =
        sqlx::query_scalar("SELECT token FROM share_link WHERE id = $1")
            .bind(Uuid::parse_str(&link_id).expect("link uuid"))
            .fetch_one(&pool)
            .await
            .expect("stored token");
    assert_eq!(stored_token.as_deref(), Some(token.as_str()));

    // Create requires editor role in the source space.
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/nodes/{}/share-links", file.id),
            Some(&bob_token),
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // List share links without exposing token plaintext.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/nodes/{}/share-links", file.id),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let list = json_body(response).await;
    assert_eq!(list.as_array().expect("list").len(), 1);
    assert_eq!(list[0]["id"], link_id);
    assert!(list[0].get("token").is_none());

    // Public metadata and content work without authentication.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let meta = json_body(response).await;
    assert_eq!(meta["kind"], "file");
    assert_eq!(meta["name"], "hello.txt");
    assert_eq!(meta["sizeBytes"], 11);

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}/content"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("hello.txt"))
    );
    assert_eq!(bytes_body(response).await, b"hello share");

    // Expired share returns 404 even before revocation.
    let future = chrono::Utc::now() + chrono::Duration::hours(1);
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/nodes/{}/share-links", file.id),
            Some(&alice_token),
            Some(json!({ "expiresAt": future.to_rfc3339() })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let expiring = json_body(response).await;
    let expiring_token = expiring["token"].as_str().expect("token").to_owned();
    sqlx::query("UPDATE share_link SET expires_at = now() - interval '1 minute' WHERE id = $1")
        .bind(Uuid::parse_str(expiring["link"]["id"].as_str().expect("id")).expect("uuid"))
        .execute(&pool)
        .await
        .expect("expire link");
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{expiring_token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Unified download endpoint: file share returns raw bytes.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}/download"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_body(response).await, b"hello share");

    // File shares reject entry/path selection.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}/download?path=hello.txt"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Revoke the first link; public access stops immediately.
    let response = send(
        &app,
        json_request(
            Method::DELETE,
            &format!("/api/v1/share-links/{link_id}"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}/content"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action IN ('share_link.created', 'share_link.revoked', 'share_link.downloaded')",
    )
    .fetch_one(&pool)
    .await
    .expect("audit count");
    assert!(audit_count >= 4);

    // Folder share exposes folder entries and descendant files only.
    let folder = metadata::create_folder(&pool, alice, space_id, None, "SharedDocs")
        .await
        .expect("folder");
    let nested = metadata::create_folder(&pool, alice, space_id, Some(folder.id), "Nested")
        .await
        .expect("nested folder");
    let (inside_file, inside_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        Some(folder.id),
        "root-child.txt",
        b"root child",
    )
    .await;
    let (deep_file, deep_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        Some(nested.id),
        "deep.txt",
        b"deep",
    )
    .await;

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/nodes/{}/share-links", folder.id),
            Some(&alice_token),
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let folder_token = created["token"].as_str().expect("folder token").to_owned();

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["kind"], "folder");

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/entries"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    let entries = entries.as_array().expect("entries");
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().any(|entry| entry["name"] == "Nested"));
    assert!(
        entries
            .iter()
            .any(|entry| entry["name"] == "root-child.txt")
    );

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/entries?parentId={}",
                nested.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let nested_entries = json_body(response).await;
    assert_eq!(
        nested_entries.as_array().expect("entries")[0]["name"],
        "deep.txt"
    );

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/entries/{}/content",
                inside_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_body(response).await, b"root child");

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/entries/{}/content",
                deep_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_body(response).await, b"deep");

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/entries/{}/content",
                outside_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Folder share download: whole-folder ZIP (streaming store), path/entry
    // selection, tar.gz archive, traversal rejection and descendant checks.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/download"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("application/zip")
    );
    assert!(
        response
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("SharedDocs.zip"))
    );
    let zip_bytes = bytes_body(response).await;
    assert!(zip_bytes.starts_with(b"PK\x03\x04"));
    let has = |haystack: &[u8], needle: &[u8]| {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    };
    assert!(has(&zip_bytes, b"SharedDocs/Nested/"));
    assert!(has(&zip_bytes, b"root-child.txt"));
    assert!(zip_bytes.windows(4).any(|window| window == b"PK\x01\x02"));
    assert!(zip_bytes.windows(4).any(|window| window == b"PK\x05\x06"));

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/download?path=Nested/deep.txt"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_body(response).await, b"deep");

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/download?entry={}",
                deep_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_body(response).await, b"deep");

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/download?format=tar.gz"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("application/gzip")
    );
    let gz_bytes = bytes_body(response).await;
    assert!(gz_bytes.starts_with(&[0x1f, 0x8b]));
    let mut tar_bytes = Vec::new();
    {
        use std::io::Read;
        let mut decoder = flate2::read::GzDecoder::new(gz_bytes.as_slice());
        decoder.read_to_end(&mut tar_bytes).expect("tar.gz decodes");
    }
    assert!(
        tar_bytes
            .windows(b"root-child.txt".len())
            .any(|window| window == b"root-child.txt")
    );
    assert!(
        tar_bytes
            .windows(b"SharedDocs/Nested/deep.txt".len())
            .any(|window| window == b"SharedDocs/Nested/deep.txt")
    );
    assert!(tar_bytes.windows(5).any(|window| window == b"deep\0"));

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/download?path=../outside.txt"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/download?entry={}",
                outside_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/download?entry={}&path=Nested",
                inside_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{folder_token}/download?format=rar"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    for blob_id in [file_blob, outside_blob, inside_blob, deep_blob] {
        let _ = storage.delete_object(&format!("blobs/{blob_id}")).await;
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn public_link_management_updates_rotates_and_lists_revoked(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap");
    let alice = create_user(&pool, admin.tenant_id, "alice2").await;
    let space_id = personal_space(&pool, alice).await;
    let alice_token = token_for(
        &pool,
        alice,
        "alice-share-manage",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));
    let (file, _blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        None,
        "managed.txt",
        b"managed share",
    )
    .await;

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/nodes/{}/share-links", file.id),
            Some(&alice_token),
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let token = created["token"].as_str().expect("token").to_owned();
    let link_id = created["link"]["id"].as_str().expect("link id").to_owned();

    // Owner listing includes the original UUIDv4 token.
    let response = send(
        &app,
        json_request(
            Method::GET,
            "/api/v1/shares/public-links?includeRevoked=true",
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let links = json_body(response).await;
    assert_eq!(links[0]["token"], token);

    // Inline edit: password, limits, expiry and pinned state.
    let expiry = chrono::Utc::now() + chrono::Duration::hours(2);
    let response = send(
        &app,
        json_request(
            Method::PUT,
            &format!("/api/v1/share-links/{link_id}"),
            Some(&alice_token),
            Some(json!({
                "expiresAt": expiry.to_rfc3339(),
                "password": "secret-pass",
                "clearPassword": false,
                "maxDownloads": 5,
                "maxViews": 7,
                "pinnedVersionId": null,
                "revoked": false
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["passwordProtected"], true);
    assert_eq!(updated["maxDownloads"], 5);
    assert_eq!(updated["maxViews"], 7);
    assert_eq!(updated["token"], token);

    // Cannot set a limit below the observed count; currently zero so 0 is invalid.
    let response = send(
        &app,
        json_request(
            Method::PUT,
            &format!("/api/v1/share-links/{link_id}"),
            Some(&alice_token),
            Some(json!({
                "expiresAt": null,
                "clearPassword": true,
                "maxDownloads": 0,
                "maxViews": null,
                "pinnedVersionId": null,
                "revoked": false
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Revoke, verify default list hides it, includeRevoked shows it, public is 404.
    let response = send(
        &app,
        json_request(
            Method::PUT,
            &format!("/api/v1/share-links/{link_id}"),
            Some(&alice_token),
            Some(json!({
                "expiresAt": null,
                "clearPassword": true,
                "maxDownloads": null,
                "maxViews": null,
                "pinnedVersionId": null,
                "revoked": true
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(json_body(response).await["revokedAt"].is_string());
    let response = send(
        &app,
        json_request(
            Method::GET,
            "/api/v1/shares/public-links",
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert!(
        json_body(response)
            .await
            .as_array()
            .expect("links")
            .is_empty()
    );
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Re-enable and rotate token: old token stops working, new token works.
    let response = send(
        &app,
        json_request(
            Method::PUT,
            &format!("/api/v1/share-links/{link_id}"),
            Some(&alice_token),
            Some(json!({
                "expiresAt": null,
                "clearPassword": false,
                "password": null,
                "maxDownloads": null,
                "maxViews": null,
                "pinnedVersionId": null,
                "revoked": false
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/share-links/{link_id}/rotate-token"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let rotated = json_body(response).await;
    let new_token = rotated["token"].as_str().expect("new token");
    assert!(Uuid::parse_str(new_token).is_ok());
    assert_ne!(new_token, token);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{new_token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn public_share_content_supports_range_inline_and_download_count_protection(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "range.admin",
        "range-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let storage = storage_from_env();
    let alice = create_user(&pool, admin.tenant_id, "alice-range").await;
    let space_id = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-rw", &["spaces:read", "spaces:write"]).await;
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let (mp4_file, mp4_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        None,
        "clip.mp4",
        b"abcdefghijklmnopqrstuvwxyz",
    )
    .await;
    sqlx::query("UPDATE node SET content_type = 'video/mp4' WHERE id = $1")
        .bind(mp4_file.id)
        .execute(&pool)
        .await
        .expect("node content type");
    sqlx::query("UPDATE blob SET content_type = 'video/mp4' WHERE id = $1")
        .bind(mp4_blob)
        .execute(&pool)
        .await
        .expect("blob content type");

    let created = json_body(
        send(
            &app,
            json_request(
                Method::POST,
                &format!("/api/v1/nodes/{}/share-links", mp4_file.id),
                Some(&alice_token),
                Some(json!({ "maxDownloads": 1 })),
            ),
        )
        .await,
    )
    .await;
    let link_id = Uuid::parse_str(created["link"]["id"].as_str().expect("link id")).unwrap();
    let share_token = created["token"].as_str().expect("share token").to_owned();

    // First range request starting at byte 0 counts as download #1 and streams inline 206.
    let res = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!(
                "/api/v1/public/shares/{share_token}/content?disposition=inline"
            ))
            .header(header::RANGE, "bytes=0-4")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers().get(header::ACCEPT_RANGES).unwrap(), "bytes");
    assert_eq!(
        res.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes 0-4/26"
    );
    assert!(
        res.headers()
            .get(header::CONTENT_DISPOSITION)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("inline;")
    );
    assert_eq!(
        res.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert!(res.headers().get(header::CONTENT_SECURITY_POLICY).is_none());
    assert_eq!(bytes_body(res).await, b"abcde");

    // Mid-range continuation succeeds without consuming another download count.
    let res = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!(
                "/api/v1/public/shares/{share_token}/content?disposition=inline"
            ))
            .header(header::RANGE, "bytes=5-9")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        res.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes 5-9/26"
    );
    assert_eq!(bytes_body(res).await, b"fghij");

    let count: i64 = sqlx::query_scalar("SELECT download_count FROM share_link WHERE id = $1")
        .bind(link_id)
        .fetch_one(&pool)
        .await
        .expect("download count");
    assert_eq!(count, 1);

    // Out-of-bounds range returns 416.
    let res = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/shares/{share_token}/content"))
            .header(header::RANGE, "bytes=99-")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        res.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes */26"
    );

    // Full download is now blocked because maxDownloads=1 is exhausted.
    let res = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/public/shares/{share_token}/content"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // Folder share entries enforce inline allowlist, sandbox CSP and Range 206.
    let folder = metadata::create_folder(&pool, alice, space_id, None, "docs")
        .await
        .expect("folder created");
    let (pdf_file, pdf_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        Some(folder.id),
        "spec.pdf",
        b"%PDF-1.4-content",
    )
    .await;
    sqlx::query("UPDATE node SET content_type = 'application/pdf' WHERE id = $1")
        .bind(pdf_file.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE blob SET content_type = 'application/pdf' WHERE id = $1")
        .bind(pdf_blob)
        .execute(&pool)
        .await
        .unwrap();

    let (html_file, html_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        Some(folder.id),
        "index.html",
        b"<h1>hi</h1>",
    )
    .await;
    sqlx::query("UPDATE node SET content_type = 'text/html' WHERE id = $1")
        .bind(html_file.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE blob SET content_type = 'text/html' WHERE id = $1")
        .bind(html_blob)
        .execute(&pool)
        .await
        .unwrap();

    let folder_share = json_body(
        send(
            &app,
            json_request(
                Method::POST,
                &format!("/api/v1/nodes/{}/share-links", folder.id),
                Some(&alice_token),
                Some(json!({})),
            ),
        )
        .await,
    )
    .await;
    let folder_token = folder_share["token"].as_str().expect("folder token");

    let res = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/entries/{}/content?disposition=inline",
                pdf_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()
            .get(header::CONTENT_DISPOSITION)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("inline;")
    );
    assert_eq!(
        res.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert_eq!(
        res.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
        "sandbox"
    );

    let res = send(
        &app,
        json_request(
            Method::GET,
            &format!(
                "/api/v1/public/shares/{folder_token}/entries/{}/content?disposition=inline",
                html_file.id
            ),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()
            .get(header::CONTENT_DISPOSITION)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert_eq!(
        res.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert!(res.headers().get(header::CONTENT_SECURITY_POLICY).is_none());

    let res = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!(
                "/api/v1/public/shares/{folder_token}/entries/{}/content",
                pdf_file.id
            ))
            .header(header::RANGE, "bytes=0-3")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes_body(res).await, b"%PDF");
}
