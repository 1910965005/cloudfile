use axum::{
    Router,
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    router,
    spaces::ensure_personal_space,
    state::AppState,
    upload::UploadSettings,
};
use cloudfile_storage::{S3Config, S3Storage};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const MIB: i64 = 1024 * 1024;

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

async fn create_upload(
    app: &Router,
    token: &str,
    space_id: Uuid,
    payload: Value,
) -> Response<Body> {
    send(
        app,
        json_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/uploads"),
            token,
            Some(payload),
        ),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn single_upload_flow_quota_abort_and_permissions(pool: PgPool) {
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
    let alice_readonly = token_for(&pool, alice, "alice-readonly", &["spaces:read"]).await;
    let bob_token = token_for(&pool, bob, "bob-full", &["spaces:read", "spaces:write"]).await;

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let settings = UploadSettings {
        single_threshold_bytes: 100 * MIB,
        default_space_quota_bytes: MIB,
        direct_upload_enabled: false,
        ..UploadSettings::default()
    };
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_upload_settings(settings),
    );

    // Validation, permission and mode fallback paths.
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({ "name": "too-big.bin", "sizeBytes": 2 * MIB }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "quota_exceeded");
    let response = create_upload(
        &app,
        &alice_readonly,
        alice_space,
        json!({ "name": "readonly.bin", "sizeBytes": 3 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "insufficient_scope"
    );
    let response = create_upload(
        &app,
        &bob_token,
        alice_space,
        json!({ "name": "foreign.bin", "sizeBytes": 3 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({
            "name": "direct-denied.bin",
            "sizeBytes": 3,
            "preferredMode": "direct",
            "allowFallback": false
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({
            "name": "fallback.bin",
            "sizeBytes": 3,
            "preferredMode": "direct",
            "allowFallback": true
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let fallback = json_body(response).await;
    assert_eq!(fallback["mode"], "proxy");
    assert_eq!(fallback["requestedMode"], "direct");
    assert_eq!(fallback["fallbackUsed"], true);
    let fallback_id = fallback["id"].as_str().expect("upload id");
    let response = send(
        &app,
        json_request(
            Method::DELETE,
            &format!("/api/v1/uploads/{fallback_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Create a single-PUT session with a reserved quota entry.
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({
            "name": "hello.txt",
            "contentType": "text/plain",
            "sizeBytes": 11
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    assert_eq!(created["status"], "created");
    assert_eq!(created["mode"], "proxy");
    assert_eq!(created["strategy"], "single");
    assert_eq!(created["partCount"], 0);
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");
    let object_key: String = sqlx::query_scalar("SELECT object_key FROM blob WHERE id = $1")
        .bind(blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob row");
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (11, 0));

    // Only the owner can read or write the session.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/content"),
            &bob_token,
            b"hello world".to_vec(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &alice_readonly,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    // Size mismatch is rejected and leaves the session active.
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/content"),
            &alice_token,
            b"hello worl".to_vec(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(json_body(response).await["status"], "created");

    // Completing before content is stored is rejected.
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // Stream the exact object content.
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/content"),
            &alice_token,
            b"hello world".to_vec(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "verifying");
    let stored = storage
        .get_object(&object_key)
        .await
        .expect("stored object exists");
    assert_eq!(&stored[..], b"hello world");

    // Complete commits metadata and settles quota; retry is idempotent.
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = json_body(response).await;
    assert_eq!(completed["upload"]["status"], "committed");
    assert!(completed["upload"]["completedAt"].is_string());
    assert_eq!(completed["file"]["name"], "hello.txt");
    assert_eq!(completed["file"]["sizeBytes"], 11);
    assert_eq!(completed["file"]["contentType"], "text/plain");
    assert_eq!(completed["file"]["blobId"], blob_id.to_string());
    let file_id = completed["file"]["id"]
        .as_str()
        .expect("file id")
        .to_owned();

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["file"]["id"], file_id);

    let (blob_status, checksum_value): (String, Option<String>) =
        sqlx::query_as("SELECT status, checksum_value FROM blob WHERE id = $1")
            .bind(blob_id)
            .fetch_one(&pool)
            .await
            .expect("blob row");
    assert_eq!(blob_status, "committed");
    assert!(
        checksum_value.is_some(),
        "committed blob records the storage checksum"
    );
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, 11));
    let actions: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit_log WHERE target_id = $1 ORDER BY created_at")
            .bind(Uuid::parse_str(&upload_id).expect("upload uuid"))
            .fetch_all(&pool)
            .await
            .expect("audit rows");
    assert!(actions.contains(&"upload.created".to_owned()));
    assert!(actions.contains(&"upload.committed".to_owned()));

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/spaces/{alice_space}/entries"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    assert!(
        entries
            .as_array()
            .expect("entries array")
            .iter()
            .any(|entry| entry["name"] == "hello.txt")
    );

    // Aborting is idempotent, releases quota and enqueues cleanup.
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({ "name": "aborted.bin", "sizeBytes": 4096 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let aborted = json_body(response).await;
    let abort_id = aborted["id"].as_str().expect("abort upload id").to_owned();
    let abort_blob: Uuid = aborted["blobId"]
        .as_str()
        .expect("abort blob id")
        .parse()
        .expect("abort blob uuid");
    let response = send(
        &app,
        json_request(
            Method::DELETE,
            &format!("/api/v1/uploads/{abort_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        json_request(
            Method::DELETE,
            &format!("/api/v1/uploads/{abort_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{abort_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "aborted");
    let blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(abort_blob)
        .fetch_one(&pool)
        .await
        .expect("abort blob row");
    assert_eq!(blob_status, "deleted");
    let cleanup_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'upload.cleanup' AND reference_id = $1",
    )
    .bind(Uuid::parse_str(&abort_id).expect("abort uuid"))
    .fetch_one(&pool)
    .await
    .expect("cleanup task count");
    assert_eq!(cleanup_tasks, 1);
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, 11));
    let release_entries: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM quota_ledger WHERE upload_session_id = $1 AND kind = 'release'",
    )
    .bind(Uuid::parse_str(&abort_id).expect("abort uuid"))
    .fetch_one(&pool)
    .await
    .expect("release ledger count");
    assert_eq!(release_entries, 1);

    // Best-effort cleanup removed the committed test object at the end.
    storage
        .delete_object(&object_key)
        .await
        .expect("test object deleted");
}

fn payload(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut data = Vec::with_capacity(len);
    for _ in 0..len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        data.push((state >> 33) as u8);
    }
    data
}

fn crc64_nvme(data: &[u8]) -> String {
    let mut digest = crc64fast_nvme::Digest::new();
    digest.write(data);
    BASE64.encode(digest.sum64().to_be_bytes())
}

fn curl_put(signed: &Value, body: &[u8]) -> u16 {
    use std::{
        io::Write as _,
        process::{Command, Stdio},
    };

    let mut command = Command::new("curl");
    command.args([
        "-sS",
        "-o",
        "/dev/null",
        "-w",
        "%{http_code}",
        "-X",
        "PUT",
        "-H",
        "Content-Type:",
        "--data-binary",
        "@-",
    ]);
    let headers = signed["headers"]
        .as_object()
        .expect("presigned headers are an object");
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("host") {
            continue;
        }
        command.args([
            "-H",
            &format!(
                "{name}: {}",
                value.as_str().expect("header value is a string")
            ),
        ]);
    }
    command.arg(signed["url"].as_str().expect("presigned URL"));
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .expect("curl is available in the test container");
    child
        .stdin
        .take()
        .expect("curl stdin is piped")
        .write_all(body)
        .expect("request body is written");
    let output = child.wait_with_output().expect("curl completes");
    assert!(
        output.status.success(),
        "curl PUT failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u16>()
        .expect("curl returns an HTTP status")
}

#[sqlx::test(migrations = "./migrations")]
async fn multipart_upload_flow_resume_and_abort(pool: PgPool) {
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
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-full", &["spaces:read", "spaces:write"]).await;

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let settings = UploadSettings {
        single_threshold_bytes: 5 * MIB,
        default_space_quota_bytes: 64 * MIB,
        ..UploadSettings::default()
    };
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_upload_settings(settings),
    );

    let total_size = 17 * MIB;
    let data = payload(usize::try_from(total_size).expect("size fits usize"), 7);
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({
            "name": "big.bin",
            "contentType": "application/octet-stream",
            "sizeBytes": total_size
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    assert_eq!(created["strategy"], "multipart");
    assert_eq!(created["status"], "created");
    assert_eq!(created["partSizeBytes"], 16 * MIB);
    assert_eq!(created["partCount"], 2);
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");
    let (object_key, multipart_upload_id): (String, Option<String>) =
        sqlx::query_as("SELECT object_key, (SELECT multipart_upload_id FROM upload_session WHERE id = $2) FROM blob WHERE id = $1")
            .bind(blob_id)
            .bind(Uuid::parse_str(&upload_id).expect("upload uuid"))
            .fetch_one(&pool)
            .await
            .expect("blob row");
    assert!(multipart_upload_id.is_some());

    // Part 1: exact 16 MiB logical part.
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/parts/1"),
            &alice_token,
            data[..16 * 1024 * 1024].to_vec(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let part = json_body(response).await;
    assert_eq!(part["partNumber"], 1);
    assert_eq!(part["sizeBytes"], 16 * MIB);
    assert!(part["etag"].as_str().is_some_and(|etag| !etag.is_empty()));

    // Invalid part number and wrong part length are rejected without storage writes.
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/parts/3"),
            &alice_token,
            vec![0; 16],
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/parts/2"),
            &alice_token,
            vec![0; 99],
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Completing with a missing part fails but leaves the session resumable.
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert!(
        json_body(response).await["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("missing parts"))
    );
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(json_body(response).await["status"], "uploading");

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}/parts"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let listed = json_body(response).await;
    assert_eq!(listed["parts"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["parts"][0]["partNumber"], 1);

    // Part 2: final 1 MiB part completes the resume flow.
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/parts/2"),
            &alice_token,
            data[16 * 1024 * 1024..].to_vec(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["sizeBytes"], MIB);

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = json_body(response).await;
    assert_eq!(completed["upload"]["status"], "committed");
    assert_eq!(completed["file"]["name"], "big.bin");
    assert_eq!(completed["file"]["sizeBytes"], total_size);
    let file_id = completed["file"]["id"]
        .as_str()
        .expect("file id")
        .to_owned();
    let stored = storage
        .get_object(&object_key)
        .await
        .expect("multipart object exists");
    assert_eq!(&stored[..], &data[..]);

    let (blob_status, checksum_value): (String, Option<String>) =
        sqlx::query_as("SELECT status, checksum_value FROM blob WHERE id = $1")
            .bind(blob_id)
            .fetch_one(&pool)
            .await
            .expect("blob row");
    assert_eq!(blob_status, "committed");
    assert!(
        checksum_value.is_some(),
        "multipart blob records full-object checksum"
    );
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, total_size));
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["file"]["id"], file_id);

    // Abort a fresh multipart session and verify cleanup state.
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({ "name": "cancel.bin", "sizeBytes": total_size }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let cancel = json_body(response).await;
    let cancel_id = cancel["id"].as_str().expect("cancel id").to_owned();
    let cancel_blob: Uuid = cancel["blobId"]
        .as_str()
        .expect("cancel blob id")
        .parse()
        .expect("cancel blob uuid");
    let cancel_key: String = sqlx::query_scalar("SELECT object_key FROM blob WHERE id = $1")
        .bind(cancel_blob)
        .fetch_one(&pool)
        .await
        .expect("cancel blob row");
    let response = send(
        &app,
        json_request(
            Method::DELETE,
            &format!("/api/v1/uploads/{cancel_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cleanup_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'upload.cleanup' AND reference_id = $1",
    )
    .bind(Uuid::parse_str(&cancel_id).expect("cancel uuid"))
    .fetch_one(&pool)
    .await
    .expect("cleanup task count");
    assert_eq!(cleanup_tasks, 1);
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, total_size));
    assert!(storage.head_object(&cancel_key).await.is_err());
    storage
        .delete_object(&object_key)
        .await
        .expect("test object deleted");
}

#[sqlx::test(migrations = "./migrations")]
async fn expired_upload_releases_quota_and_blocks_completion(pool: PgPool) {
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
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-full", &["spaces:read", "spaces:write"]).await;

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let settings = UploadSettings {
        single_threshold_bytes: 100 * MIB,
        default_space_quota_bytes: 1024,
        ..UploadSettings::default()
    };
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_upload_settings(settings),
    );

    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({ "name": "stale.txt", "sizeBytes": 128 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");

    sqlx::query(
        "UPDATE upload_session \
         SET idle_expires_at = now() - interval '1 minute' \
         WHERE id = $1",
    )
    .bind(Uuid::parse_str(&upload_id).expect("upload uuid"))
    .execute(&pool)
    .await
    .expect("session expired in test");

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let expired = json_body(response).await;
    assert_eq!(expired["status"], "expired");
    assert!(expired["lastError"].is_string());

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/content"),
            &alice_token,
            vec![b'x'; 128],
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, 0));
    let blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob row");
    assert_eq!(blob_status, "deleted");
    let cleanup_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'upload.cleanup' AND reference_id = $1",
    )
    .bind(Uuid::parse_str(&upload_id).expect("upload uuid"))
    .fetch_one(&pool)
    .await
    .expect("cleanup task count");
    assert_eq!(cleanup_tasks, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn upload_respects_inherited_folder_editor_grant(pool: PgPool) {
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
    let bob_token = token_for(&pool, bob, "bob-full", &["spaces:read", "spaces:write"]).await;

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_upload_settings(
            UploadSettings {
                default_space_quota_bytes: MIB,
                ..UploadSettings::default()
            },
        ),
    );

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            &alice_token,
            Some(json!({ "name": "Shared" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let folder = json_body(response).await;
    let folder_id = folder["id"].as_str().expect("folder id").to_owned();

    // Without a grant Bob cannot create an upload in Alice's folder.
    let response = create_upload(
        &app,
        &bob_token,
        alice_space,
        json!({ "parentId": folder_id, "name": "note.txt", "sizeBytes": 5 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // An inherited editor grant permits uploads into the folder.
    let response = send(
        &app,
        json_request(
            Method::PUT,
            &format!("/api/v1/grants/folder/{folder_id}/user/{bob}"),
            &alice_token,
            Some(json!({ "permission": "editor" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = create_upload(
        &app,
        &bob_token,
        alice_space,
        json!({ "parentId": folder_id, "name": "note.txt", "sizeBytes": 5 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");
    let object_key: String = sqlx::query_scalar("SELECT object_key FROM blob WHERE id = $1")
        .bind(blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob row");

    // The session itself remains private to its creator.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/content"),
            &bob_token,
            b"hello".to_vec(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = json_body(response).await;
    assert_eq!(completed["file"]["name"], "note.txt");
    assert_eq!(completed["file"]["parentId"], folder_id);
    assert_eq!(completed["file"]["createdBy"], bob.to_string());

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/folders/{folder_id}/entries"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    assert_eq!(entries[0]["name"], "note.txt");
    storage
        .delete_object(&object_key)
        .await
        .expect("test object deleted");
}

#[sqlx::test(migrations = "./migrations")]
async fn direct_single_upload_uses_presigned_put_and_checksum(pool: PgPool) {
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
    let alice_readonly = token_for(&pool, alice, "alice-readonly", &["spaces:read"]).await;
    let bob_token = token_for(&pool, bob, "bob-full", &["spaces:read", "spaces:write"]).await;

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let settings = UploadSettings {
        single_threshold_bytes: 100 * MIB,
        default_space_quota_bytes: MIB,
        direct_upload_enabled: true,
        ..UploadSettings::default()
    };
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_upload_settings(settings),
    );

    let body = b"hello world".to_vec();
    let checksum = crc64_nvme(&body);
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({
            "name": "direct.txt",
            "contentType": "text/plain",
            "sizeBytes": body.len(),
            "preferredMode": "direct",
            "allowFallback": false
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    assert_eq!(created["mode"], "direct");
    assert_eq!(created["requestedMode"], "direct");
    assert_eq!(created["fallbackUsed"], false);
    assert_eq!(created["status"], "created");
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");

    // Direct sessions cannot be streamed through the proxy endpoint.
    let response = send(
        &app,
        content_request(
            &format!("/api/v1/uploads/{upload_id}/content"),
            &alice_token,
            body.clone(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let presign_uri = format!("/api/v1/uploads/{upload_id}/content/presign");
    let response = send(
        &app,
        json_request(Method::POST, &presign_uri, &alice_readonly, Some(json!({}))),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = send(
        &app,
        json_request(
            Method::POST,
            &presign_uri,
            &bob_token,
            Some(json!({ "checksumValue": checksum })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        &app,
        json_request(
            Method::POST,
            &presign_uri,
            &alice_token,
            Some(json!({ "checksumValue": "not a checksum!" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = send(
        &app,
        json_request(
            Method::POST,
            &presign_uri,
            &alice_token,
            Some(json!({ "checksumValue": checksum })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let signed = json_body(response).await;
    assert_eq!(signed["method"], "PUT");
    assert!(signed["expiresAt"].is_string());
    assert_eq!(signed["headers"]["x-amz-checksum-crc64nvme"], checksum);
    assert!(
        signed["url"]
            .as_str()
            .is_some_and(|url| url.starts_with("http://"))
    );
    assert_eq!(curl_put(&signed, &body), 200);

    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "uploading");

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = json_body(response).await;
    assert_eq!(completed["upload"]["status"], "committed");
    assert_eq!(completed["file"]["name"], "direct.txt");
    assert_eq!(completed["file"]["sizeBytes"], body.len());
    let (blob_status, checksum_value, object_key): (String, Option<String>, String) =
        sqlx::query_as("SELECT status, checksum_value, object_key FROM blob WHERE id = $1")
            .bind(blob_id)
            .fetch_one(&pool)
            .await
            .expect("blob row");
    assert_eq!(blob_status, "committed");
    assert_eq!(checksum_value.as_deref(), Some(checksum.as_str()));
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, body.len() as i64));
    assert_eq!(storage.get_object(&object_key).await.expect("object"), body);
    storage
        .delete_object(&object_key)
        .await
        .expect("test object deleted");

    // Checksums are optional for a single direct PUT; size is still verified.
    let unchecked_body = b"plain".to_vec();
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({
            "name": "unchecked.txt",
            "sizeBytes": unchecked_body.len(),
            "preferredMode": "direct",
            "allowFallback": false
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let unchecked_id = created["id"].as_str().expect("upload id").to_owned();
    let unchecked_blob: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{unchecked_id}/content/presign"),
            &alice_token,
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let signed = json_body(response).await;
    assert_eq!(curl_put(&signed, &unchecked_body), 200);
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{unchecked_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["upload"]["status"], "committed");
    let unchecked_key: String = sqlx::query_scalar("SELECT object_key FROM blob WHERE id = $1")
        .bind(unchecked_blob)
        .fetch_one(&pool)
        .await
        .expect("blob row");
    assert_eq!(
        storage.get_object(&unchecked_key).await.expect("object"),
        unchecked_body
    );
    storage
        .delete_object(&unchecked_key)
        .await
        .expect("test object deleted");
}

#[sqlx::test(migrations = "./migrations")]
async fn direct_multipart_upload_presigns_parts_and_resumes(pool: PgPool) {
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
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-full", &["spaces:read", "spaces:write"]).await;

    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let settings = UploadSettings {
        single_threshold_bytes: 5 * MIB,
        default_space_quota_bytes: 64 * MIB,
        direct_upload_enabled: true,
        ..UploadSettings::default()
    };
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_upload_settings(settings),
    );

    let total_size = 17 * MIB;
    let data = payload(usize::try_from(total_size).expect("size fits usize"), 11);
    let whole_checksum = crc64_nvme(&data);
    let response = create_upload(
        &app,
        &alice_token,
        alice_space,
        json!({
            "name": "direct-big.bin",
            "contentType": "application/octet-stream",
            "sizeBytes": total_size,
            "preferredMode": "direct",
            "allowFallback": false
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    assert_eq!(created["mode"], "direct");
    assert_eq!(created["strategy"], "multipart");
    assert_eq!(created["partSizeBytes"], 16 * MIB);
    assert_eq!(created["partCount"], 2);
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");

    let part_1 = &data[..16 * 1024 * 1024];
    let part_2 = &data[16 * 1024 * 1024..];
    let part_1_checksum = crc64_nvme(part_1);
    let part_2_checksum = crc64_nvme(part_2);
    let presign_uri = format!("/api/v1/uploads/{upload_id}/parts/1/presign");

    let response = send(
        &app,
        json_request(
            Method::POST,
            &presign_uri,
            &alice_token,
            Some(json!({ "checksumValue": "" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/parts/3/presign"),
            &alice_token,
            Some(json!({ "checksumValue": part_1_checksum })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = send(
        &app,
        json_request(
            Method::POST,
            &presign_uri,
            &alice_token,
            Some(json!({ "checksumValue": part_1_checksum })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let signed = json_body(response).await;
    assert_eq!(
        signed["headers"]["x-amz-checksum-crc64nvme"],
        part_1_checksum
    );
    assert_eq!(curl_put(&signed, part_1), 200);

    // Resume status comes from ListParts and shows only the completed part.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}/parts"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let listed = json_body(response).await;
    assert_eq!(listed["upload"]["status"], "uploading");
    assert_eq!(listed["parts"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["parts"][0]["partNumber"], 1);
    assert_eq!(listed["parts"][0]["checksumCrc64Nvme"], part_1_checksum);

    // Missing part 2 is a retryable conflict, not a terminal failure.
    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert!(
        json_body(response).await["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("missing parts"))
    );
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/uploads/{upload_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(json_body(response).await["status"], "uploading");

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/parts/2/presign"),
            &alice_token,
            Some(json!({ "checksumValue": part_2_checksum })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let signed = json_body(response).await;
    assert_eq!(
        signed["headers"]["x-amz-checksum-crc64nvme"],
        part_2_checksum
    );
    assert_eq!(curl_put(&signed, part_2), 200);

    let response = send(
        &app,
        json_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = json_body(response).await;
    assert_eq!(completed["upload"]["status"], "committed");
    assert_eq!(completed["file"]["name"], "direct-big.bin");
    assert_eq!(completed["file"]["sizeBytes"], total_size);
    let (blob_status, checksum_value, object_key): (String, Option<String>, String) =
        sqlx::query_as("SELECT status, checksum_value, object_key FROM blob WHERE id = $1")
            .bind(blob_id)
            .fetch_one(&pool)
            .await
            .expect("blob row");
    assert_eq!(blob_status, "committed");
    assert_eq!(checksum_value.as_deref(), Some(whole_checksum.as_str()));
    assert_eq!(
        &storage.get_object(&object_key).await.expect("object")[..],
        &data[..]
    );
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(alice_space)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, total_size));
    storage
        .delete_object(&object_key)
        .await
        .expect("test object deleted");
}
