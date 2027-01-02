use std::process::{Command, Stdio};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, Response, StatusCode, header},
};
use bytes::Bytes;
use cloudfile::{
    download::DownloadSettings,
    identity::{bootstrap_local_admin, create_api_token},
    router,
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

async fn send(app: &Router, request: Request<Body>) -> Response<Body> {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

struct CapturedResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

async fn capture(response: Response<Body>) -> CapturedResponse {
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body can be collected")
        .to_bytes();
    CapturedResponse {
        status,
        headers,
        body,
    }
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

fn json_request(method: Method, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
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

fn content_request(uri: &str, token: &str, body: Vec<u8>) -> Request<Body> {
    let length = body.len();
    Request::builder()
        .method(Method::PUT)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_LENGTH, length.to_string())
        .body(Body::from(body))
        .expect("valid request")
}

fn range_request(uri: &str, token: &str, range: &str) -> Request<Body> {
    Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::RANGE, range)
        .body(Body::empty())
        .expect("valid request")
}

async fn upload_file(
    app: &Router,
    token: &str,
    space_id: Uuid,
    name: &str,
    content_type: &str,
    body: &[u8],
) -> String {
    let response = send(
        app,
        json_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/uploads"),
            token,
            Some(json!({
                "name": name,
                "contentType": content_type,
                "sizeBytes": body.len(),
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let upload_id = created["id"].as_str().expect("upload id");
    let response = send(
        app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/content"),
            token,
            body.to_vec(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = json_body(response).await;
    completed["file"]["id"]
        .as_str()
        .expect("file id")
        .to_owned()
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> String {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

/// Run a presigned GET through curl inside the test container and capture the
/// status, response headers and body.
fn curl_get(signed: &Value) -> (u16, String, Vec<u8>) {
    let id = Uuid::now_v7();
    let body_path = std::env::temp_dir().join(format!("cloudfile-download-{id}.bin"));
    let header_path = std::env::temp_dir().join(format!("cloudfile-download-{id}.hdr"));
    let mut command = Command::new("curl");
    command
        .args(["-sS", "-o"])
        .arg(&body_path)
        .arg("-D")
        .arg(&header_path)
        .args(["-w", "%{http_code}", "-X", "GET"]);
    let headers = signed["headers"]
        .as_object()
        .expect("presigned headers are an object");
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("host") {
            continue;
        }
        command.args([
            "-H",
            &format!("{name}: {}", value.as_str().expect("header value")),
        ]);
    }
    command.arg(signed["url"].as_str().expect("presigned URL"));
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let output = command.output().expect("curl is available");
    assert!(
        output.status.success(),
        "curl GET failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u16>()
        .expect("curl returns an HTTP status");
    let headers = std::fs::read_to_string(&header_path).expect("curl wrote headers");
    let body = std::fs::read(&body_path).expect("curl wrote body");
    let _ = std::fs::remove_file(&body_path);
    let _ = std::fs::remove_file(&header_path);
    (status, headers, body)
}

#[sqlx::test(migrations = "./migrations")]
async fn proxy_and_direct_downloads_support_range_permissions_and_audit(pool: PgPool) {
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
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-full", &["spaces:read", "spaces:write"]).await;
    let alice_read = token_for(&pool, alice, "alice-read", &["spaces:read"]).await;
    let alice_write = token_for(&pool, alice, "alice-write", &["spaces:write"]).await;
    let bob_token = token_for(&pool, bob, "bob-full", &["spaces:read", "spaces:write"]).await;

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_download_settings(
            DownloadSettings {
                direct_download_enabled: true,
                presign_ttl_minutes: 15,
            },
        ),
    );

    let content = b"hello world";
    let file_id = upload_file(
        &app,
        &alice_token,
        alice_space,
        "hello.txt",
        "text/plain",
        content,
    )
    .await;
    let empty_id = upload_file(
        &app,
        &alice_token,
        alice_space,
        "empty.txt",
        "text/plain",
        b"",
    )
    .await;
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/files"),
            &alice_token,
            Some(json!({ "name": "note.txt", "contentType": "text/plain", "sizeBytes": 0 })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let metadata_only_id = json_body(response).await["id"]
        .as_str()
        .expect("metadata-only file id")
        .to_owned();

    let content_uri = format!("/api/v1/files/{file_id}/content");
    let download_uri = format!("/api/v1/files/{file_id}/download");

    // Access control and scope checks.
    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &bob_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        json_request(Method::POST, &download_uri, &bob_token, Some(json!({}))),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &alice_write, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "insufficient_scope"
    );

    // Full proxy download and metadata headers.
    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &alice_token, None),
    )
    .await;
    let full = capture(response).await;
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(full.body, Bytes::from_static(content));
    assert_eq!(header_text(&full.headers, header::CONTENT_LENGTH), "11");
    assert_eq!(
        header_text(&full.headers, header::CONTENT_TYPE),
        "text/plain"
    );
    assert_eq!(header_text(&full.headers, header::ACCEPT_RANGES), "bytes");
    let disposition = header_text(&full.headers, header::CONTENT_DISPOSITION);
    assert!(disposition.contains("attachment;"));
    assert!(disposition.contains("filename*=UTF-8''hello.txt"));
    assert!(full.headers.contains_key(header::ETAG));

    // Single-range forms: bounded, open-ended, suffix and clamped end.
    let response = send(&app, range_request(&content_uri, &alice_token, "bytes=0-4")).await;
    let part = capture(response).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.body, Bytes::from_static(b"hello"));
    assert_eq!(header_text(&part.headers, header::CONTENT_LENGTH), "5");
    assert_eq!(
        header_text(&part.headers, header::CONTENT_RANGE),
        "bytes 0-4/11"
    );
    let response = send(&app, range_request(&content_uri, &alice_token, "bytes=6-")).await;
    let part = capture(response).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.body, Bytes::from_static(b"world"));
    assert_eq!(
        header_text(&part.headers, header::CONTENT_RANGE),
        "bytes 6-10/11"
    );
    let response = send(&app, range_request(&content_uri, &alice_token, "bytes=-5")).await;
    let part = capture(response).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.body, Bytes::from_static(b"world"));
    let response = send(
        &app,
        range_request(&content_uri, &alice_token, "bytes=8-99"),
    )
    .await;
    let part = capture(response).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.body, Bytes::from_static(b"rld"));
    assert_eq!(
        header_text(&part.headers, header::CONTENT_RANGE),
        "bytes 8-10/11"
    );

    // Invalid and unsatisfiable ranges.
    let response = send(&app, range_request(&content_uri, &alice_token, "bytes=20-")).await;
    let unsatisfied = capture(response).await;
    assert_eq!(unsatisfied.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        header_text(&unsatisfied.headers, header::CONTENT_RANGE),
        "bytes */11"
    );
    assert!(unsatisfied.body.is_empty());
    let response = send(
        &app,
        range_request(&content_uri, &alice_token, "bytes=0-1,3-4"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(&app, range_request(&content_uri, &alice_token, "items=0-1")).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Zero-byte files: uploaded blob and metadata-only file both stream as 200.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/files/{empty_id}/content"),
            &alice_token,
            None,
        ),
    )
    .await;
    let empty = capture(response).await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(empty.body.is_empty());
    assert_eq!(header_text(&empty.headers, header::CONTENT_LENGTH), "0");
    let response = send(
        &app,
        range_request(
            &format!("/api/v1/files/{empty_id}/content"),
            &alice_token,
            "bytes=0-",
        ),
    )
    .await;
    let unsatisfied = capture(response).await;
    assert_eq!(unsatisfied.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        header_text(&unsatisfied.headers, header::CONTENT_RANGE),
        "bytes */0"
    );
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/files/{metadata_only_id}/content"),
            &alice_token,
            None,
        ),
    )
    .await;
    let metadata_only = capture(response).await;
    assert_eq!(metadata_only.status, StatusCode::OK);
    assert!(metadata_only.body.is_empty());
    assert_eq!(
        header_text(&metadata_only.headers, header::CONTENT_LENGTH),
        "0"
    );

    // Proxy ticket decision and read-only token usage.
    let response = send(
        &app,
        json_request(Method::POST, &download_uri, &alice_read, Some(json!({}))),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let ticket = json_body(response).await;
    assert_eq!(ticket["mode"], "proxy");
    assert_eq!(ticket["requestedMode"], Value::Null);
    assert_eq!(ticket["fallbackUsed"], false);
    assert_eq!(ticket["method"], "GET");
    assert_eq!(ticket["url"], content_uri);
    assert_eq!(ticket["expiresAt"], Value::Null);
    assert_eq!(ticket["fileId"], file_id);
    assert_eq!(ticket["name"], "hello.txt");
    assert_eq!(ticket["sizeBytes"], 11);
    assert_eq!(ticket["contentType"], "text/plain");

    // A viewer grant permits downloading Alice's file as Bob.
    let response = send(
        &app,
        json_request(
            Method::PUT,
            &format!("/api/v1/nodes/{file_id}/grants/user/{bob}"),
            &alice_token,
            Some(json!({ "permission": "viewer" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &bob_token, None),
    )
    .await;
    let granted = capture(response).await;
    assert_eq!(granted.status, StatusCode::OK);
    assert_eq!(granted.body, Bytes::from_static(content));

    // Direct ticket returns a short-lived presigned GET that preserves headers.
    let response = send(
        &app,
        json_request(
            Method::POST,
            &download_uri,
            &alice_token,
            Some(json!({ "preferredMode": "direct", "allowFallback": false })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let ticket = json_body(response).await;
    assert_eq!(ticket["mode"], "direct");
    assert_eq!(ticket["requestedMode"], "direct");
    assert_eq!(ticket["fallbackUsed"], false);
    assert_eq!(ticket["method"], "GET");
    assert!(
        ticket["url"]
            .as_str()
            .is_some_and(|url| url.starts_with("http://"))
    );
    assert!(ticket["expiresAt"].is_string());
    let (status, direct_headers, direct_body) = curl_get(&ticket);
    assert_eq!(status, 200);
    assert_eq!(direct_body, content);
    let lower_headers = direct_headers.to_ascii_lowercase();
    assert!(
        lower_headers.contains("content-disposition:"),
        "missing direct content-disposition: {direct_headers}"
    );
    assert!(
        lower_headers.contains("filename*=utf-8''hello.txt"),
        "missing direct filename: {direct_headers}"
    );
    assert!(
        lower_headers.contains("content-type: text/plain"),
        "missing direct content type: {direct_headers}"
    );

    // Disabled direct mode rejects or falls back according to allowFallback.
    let fallback_app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_download_settings(
            DownloadSettings {
                direct_download_enabled: false,
                presign_ttl_minutes: 15,
            },
        ),
    );
    let response = send(
        &fallback_app,
        json_request(
            Method::POST,
            &download_uri,
            &alice_token,
            Some(json!({ "preferredMode": "direct", "allowFallback": false })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &fallback_app,
        json_request(
            Method::POST,
            &download_uri,
            &alice_token,
            Some(json!({ "preferredMode": "direct", "allowFallback": true })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let fallback = json_body(response).await;
    assert_eq!(fallback["mode"], "proxy");
    assert_eq!(fallback["requestedMode"], "direct");
    assert_eq!(fallback["fallbackUsed"], true);
    assert_eq!(fallback["url"], content_uri);

    // Proxy GET records one download audit per actor; repeated ranged requests
    // and an immediate direct ticket within the dedupe window do not flood it.
    let audit_rows: Vec<(Value,)> = sqlx::query_as(
        "SELECT metadata FROM audit_log \
         WHERE target_type = 'file' AND target_id = $1 AND action = 'file.downloaded'",
    )
    .bind(Uuid::parse_str(&file_id).expect("file uuid"))
    .fetch_all(&pool)
    .await
    .expect("audit rows");
    assert_eq!(
        audit_rows.len(),
        2,
        "expected one download audit for Alice and one for Bob, got {audit_rows:?}"
    );
    assert!(
        audit_rows
            .iter()
            .all(|(metadata,)| metadata["mode"] == "proxy" && metadata["intent"] == "download"),
        "expected proxy download audits with intent=download: {audit_rows:?}"
    );

    // A missing storage object maps to 404 on proxy download.
    let object_key: String = sqlx::query_scalar(
        "SELECT b.object_key FROM node f JOIN blob b ON b.id = f.blob_id WHERE f.kind = 'file' AND f.id = $1",
    )
    .bind(Uuid::parse_str(&file_id).expect("file uuid"))
    .fetch_one(&pool)
    .await
    .expect("object key");
    storage
        .delete_object(&object_key)
        .await
        .expect("object deleted");
    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn content_disposition_inline_enforces_safe_allowlist_and_headers(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "inline.admin",
        "inline-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice-inline").await;
    let alice_space = personal_space(&pool, alice).await;
    let token = token_for(&pool, alice, "alice-rw", &["spaces:read", "spaces:write"]).await;
    let app = router(AppState::with_dependencies(pool, storage_from_env()));

    let pdf_id = upload_file(
        &app,
        &token,
        alice_space,
        "guide.pdf",
        "application/pdf",
        b"%PDF-1.4\n",
    )
    .await;
    let mp4_id = upload_file(
        &app,
        &token,
        alice_space,
        "clip.mp4",
        "video/mp4",
        b"0123456789",
    )
    .await;
    let txt_id = upload_file(
        &app,
        &token,
        alice_space,
        "notes.txt",
        "text/plain",
        b"hello inline",
    )
    .await;
    let html_id = upload_file(
        &app,
        &token,
        alice_space,
        "page.html",
        "text/html",
        b"<script>alert(1)</script>",
    )
    .await;
    let svg_id = upload_file(
        &app,
        &token,
        alice_space,
        "icon.svg",
        "image/svg+xml",
        b"<svg xmlns='http://www.w3.org/2000/svg'/>",
    )
    .await;

    // Default remains attachment with nosniff and no sandbox CSP.
    let res = capture(
        send(
            &app,
            json_request(
                Method::GET,
                &format!("/api/v1/files/{pdf_id}/content"),
                &token,
                None,
            ),
        )
        .await,
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(header_text(&res.headers, header::CONTENT_DISPOSITION).starts_with("attachment;"));
    assert_eq!(
        header_text(&res.headers, header::X_CONTENT_TYPE_OPTIONS),
        "nosniff"
    );
    assert!(res.headers.get(header::CONTENT_SECURITY_POLICY).is_none());

    // PDF and text/plain inline responses include sandbox CSP.
    for id in [&pdf_id, &txt_id] {
        let res = capture(
            send(
                &app,
                json_request(
                    Method::GET,
                    &format!("/api/v1/files/{id}/content?disposition=inline"),
                    &token,
                    None,
                ),
            )
            .await,
        )
        .await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(header_text(&res.headers, header::CONTENT_DISPOSITION).starts_with("inline;"));
        assert_eq!(
            header_text(&res.headers, header::X_CONTENT_TYPE_OPTIONS),
            "nosniff"
        );
        assert_eq!(
            header_text(&res.headers, header::CONTENT_SECURITY_POLICY),
            "sandbox"
        );
    }

    // Video inline response omits sandbox CSP so browser media players work.
    let res = capture(
        send(
            &app,
            json_request(
                Method::GET,
                &format!("/api/v1/files/{mp4_id}/content?disposition=inline"),
                &token,
                None,
            ),
        )
        .await,
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(header_text(&res.headers, header::CONTENT_DISPOSITION).starts_with("inline;"));
    assert_eq!(
        header_text(&res.headers, header::X_CONTENT_TYPE_OPTIONS),
        "nosniff"
    );
    assert!(res.headers.get(header::CONTENT_SECURITY_POLICY).is_none());

    // Dangerous MIME types are forced back to attachment even when inline is requested.
    for id in [&html_id, &svg_id] {
        let res = capture(
            send(
                &app,
                json_request(
                    Method::GET,
                    &format!("/api/v1/files/{id}/content?disposition=inline"),
                    &token,
                    None,
                ),
            )
            .await,
        )
        .await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(header_text(&res.headers, header::CONTENT_DISPOSITION).starts_with("attachment;"));
        assert_eq!(
            header_text(&res.headers, header::X_CONTENT_TYPE_OPTIONS),
            "nosniff"
        );
        assert!(res.headers.get(header::CONTENT_SECURITY_POLICY).is_none());
    }

    // Invalid disposition is rejected with 400.
    let res = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/files/{pdf_id}/content?disposition=bogus"),
            &token,
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn access_audit_separates_preview_and_deduplicates_ranges(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "dedupe.admin",
        "dedupe-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice-dedupe").await;
    let bob = create_user(&pool, admin.tenant_id, "bob-dedupe").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-rw", &["spaces:read", "spaces:write"]).await;
    let bob_token = token_for(&pool, bob, "bob-r", &["spaces:read"]).await;
    let storage = storage_from_env();
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let audio_bytes = vec![0x41u8; 200];
    let audio_id = upload_file(
        &app,
        &alice_token,
        alice_space,
        "track.mp3",
        "audio/mpeg",
        &audio_bytes,
    )
    .await;
    let readme_id = upload_file(
        &app,
        &alice_token,
        alice_space,
        "readme.txt",
        "text/plain",
        b"hello dedupe window",
    )
    .await;

    let inline_uri = format!("/api/v1/files/{audio_id}/content?disposition=inline");
    for range in ["bytes=0-1", "bytes=0-99", "bytes=100-199", "bytes=0-"] {
        let res = send(&app, range_request(&inline_uri, &alice_token, range)).await;
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    }

    let preview_rows: Vec<(Option<Uuid>, Value)> = sqlx::query_as(
        "SELECT actor_user_id, metadata FROM audit_log \
         WHERE target_type = 'file' AND target_id = $1 AND action = 'file.previewed'",
    )
    .bind(Uuid::parse_str(&audio_id).expect("audio uuid"))
    .fetch_all(&pool)
    .await
    .expect("preview audit rows");
    assert_eq!(preview_rows.len(), 1, "expected 1 preview row for Alice");
    assert_eq!(preview_rows[0].0, Some(alice));
    assert_eq!(preview_rows[0].1["intent"], "preview");

    let download_rows: Vec<(Option<Uuid>, Value)> = sqlx::query_as(
        "SELECT actor_user_id, metadata FROM audit_log \
         WHERE target_type = 'file' AND target_id = $1 AND action = 'file.downloaded'",
    )
    .bind(Uuid::parse_str(&audio_id).expect("audio uuid"))
    .fetch_all(&pool)
    .await
    .expect("download audit rows");
    assert!(
        download_rows.is_empty(),
        "inline preview must not record file.downloaded"
    );

    // Attachment download + ranged chunks produce exactly one file.downloaded row.
    let content_uri = format!("/api/v1/files/{audio_id}/content");
    let res = send(
        &app,
        json_request(Method::GET, &content_uri, &alice_token, None),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    for range in ["bytes=0-10", "bytes=50-99"] {
        let res = send(&app, range_request(&content_uri, &alice_token, range)).await;
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    }
    let download_rows: Vec<(Option<Uuid>, Value)> = sqlx::query_as(
        "SELECT actor_user_id, metadata FROM audit_log \
         WHERE target_type = 'file' AND target_id = $1 AND action = 'file.downloaded'",
    )
    .bind(Uuid::parse_str(&audio_id).expect("audio uuid"))
    .fetch_all(&pool)
    .await
    .expect("download audit rows");
    assert_eq!(download_rows.len(), 1);
    assert_eq!(download_rows[0].0, Some(alice));
    assert_eq!(download_rows[0].1["intent"], "download");

    // Distinct actor (Bob) receives his own preview audit entry.
    let res = send(
        &app,
        json_request(
            Method::PUT,
            &format!("/api/v1/nodes/{audio_id}/grants/user/{bob}"),
            &alice_token,
            Some(json!({ "permission": "viewer" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = send(
        &app,
        json_request(Method::GET, &inline_uri, &bob_token, None),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let preview_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log \
         WHERE target_type = 'file' AND target_id = $1 AND action = 'file.previewed'",
    )
    .bind(Uuid::parse_str(&audio_id).expect("audio uuid"))
    .fetch_one(&pool)
    .await
    .expect("preview count");
    assert_eq!(preview_count, 2);

    // Direct ticket on a separate file records mode=direct, and a short dedupe
    // window allows re-recording once expired.
    let short_app = router(
        AppState::with_dependencies(pool.clone(), storage)
            .with_access_audit_dedupe_window(std::time::Duration::from_millis(50)),
    );
    let res = send(
        &short_app,
        json_request(
            Method::POST,
            &format!("/api/v1/files/{readme_id}/download"),
            &alice_token,
            Some(json!({ "preferredMode": "direct", "allowFallback": false })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    let res = send(
        &short_app,
        json_request(
            Method::GET,
            &format!("/api/v1/files/{readme_id}/content"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let readme_rows: Vec<(Value,)> = sqlx::query_as(
        "SELECT metadata FROM audit_log \
         WHERE target_type = 'file' AND target_id = $1 AND action = 'file.downloaded' \
         ORDER BY created_at ASC",
    )
    .bind(Uuid::parse_str(&readme_id).expect("readme uuid"))
    .fetch_all(&pool)
    .await
    .expect("readme audit rows");
    assert_eq!(readme_rows.len(), 2);
    assert_eq!(readme_rows[0].0["mode"], "direct");
    assert_eq!(readme_rows[0].0["intent"], "download");
    assert_eq!(readme_rows[1].0["mode"], "proxy");
    assert_eq!(readme_rows[1].0["intent"], "download");
}
