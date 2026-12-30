use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, Method, Request, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    metadata, router,
    spaces::ensure_personal_space,
    state::AppState,
    upload::{self, CreateUpload, UploadSettings},
    worker::{TaskOutcome, Worker, WorkerConfig},
};
use cloudfile_storage::{S3Config, S3Storage};
use http_body_util::{BodyExt, Full};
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

#[allow(clippy::too_many_arguments)]
async fn upload_file(
    pool: &PgPool,
    storage: &S3Storage,
    actor: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    content_type: &str,
    bytes: &'static [u8],
) -> Uuid {
    let settings = UploadSettings::default();
    let session = upload::create_upload(
        pool,
        storage,
        actor,
        CreateUpload {
            space_id,
            parent_id,
            name: name.to_owned(),
            content_type: Some(content_type.to_owned()),
            size_bytes: bytes.len() as i64,
            preferred_mode: Some("proxy".to_owned()),
            allow_fallback: false,
            target_file_id: None,
        },
        settings,
    )
    .await
    .expect("create upload");
    upload::upload_single_stream(
        pool,
        storage,
        actor,
        session.id,
        Full::new(bytes::Bytes::from(bytes.to_vec())),
        bytes.len() as u64,
        settings,
    )
    .await
    .expect("upload bytes");
    upload::complete_upload(pool, storage, actor, session.id)
        .await
        .expect("complete upload")
        .file
        .id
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
    builder.body(body).expect("request")
}

fn worker(pool: &PgPool, storage: &S3Storage, queues: &[&str]) -> Worker {
    Worker::new(
        pool.clone(),
        storage.clone(),
        WorkerConfig {
            worker_id: format!("m10-worker-{}", Uuid::now_v7()),
            queues: queues.iter().map(|queue| (*queue).to_owned()).collect(),
            lease: std::time::Duration::from_secs(30),
            retry_base_delay: std::time::Duration::from_millis(1),
            retry_max_delay: std::time::Duration::from_millis(5),
            sweep_batch: 100,
            webhook_allow_private_networks: true,
        },
    )
}

#[sqlx::test(migrations = "./migrations")]
async fn file_request_public_upload_limits_revoke_and_audit(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-fr").await;
    let bob_token = token_for(&pool, bob, "bob-fr").await;
    let viewer_token = token_for(&pool, viewer, "viewer-fr").await;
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
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes, used_bytes) \
         VALUES ($1, $2, 100000, 0)",
    )
    .bind(space_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .expect("quota row");

    let folder = metadata::create_folder(&pool, alice, space_id, None, "Inbox")
        .await
        .expect("folder");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    // Viewer cannot create a file request; another user cannot target Alice's folder.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &viewer_token,
            Some(json!({ "folderId": folder.id, "title": "Nope" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &bob_token,
            Some(json!({ "folderId": folder.id, "title": "Nope" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &alice_token,
            Some(json!({
                "folderId": folder.id,
                "title": "收集报告",
                "description": "请提交文本文件",
                "maxFiles": 2,
                "maxTotalBytes": 9,
                "maxFileBytes": 8,
                "allowedContentTypes": ["text/plain"],
                "expiresAt": "2099-01-01T00:00:00Z"
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let token = created["token"].as_str().expect("token").to_owned();
    assert!(token.starts_with("fr_"));
    assert_eq!(created["path"], format!("/r/{token}"));
    let request_id = created["request"]["id"]
        .as_str()
        .expect("request id")
        .to_owned();
    assert_eq!(created["request"]["maxFiles"], 2);
    let stored_token_hash: String =
        sqlx::query_scalar("SELECT token_hash FROM file_request WHERE id = $1")
            .bind(request_id.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .expect("hash");
    assert_ne!(stored_token_hash, token);

    // Public metadata requires no auth and exposes no folder identity.
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/file-requests/{token}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let public = json_body(response).await;
    assert_eq!(public["title"], "收集报告");
    assert_eq!(public["maxFileBytes"], 8);
    assert_eq!(public["allowedContentTypes"], json!(["text/plain"]));
    assert!(public.get("folderId").is_none());
    assert!(public.get("spaceId").is_none());

    // Disallowed content type is rejected before creating an upload session.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "bad.pdf", "contentType": "application/pdf", "sizeBytes": 3 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Oversized file returns 413.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "big.txt", "contentType": "text/plain", "sizeBytes": 9 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Successful public upload.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "submission.txt", "contentType": "text/plain", "sizeBytes": 5 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let session = json_body(response).await;
    let upload_id = session["uploadId"].as_str().expect("upload id").to_owned();
    let response = send(
        &app,
        Request::builder()
            .method(Method::PUT)
            .uri(format!(
                "/api/v1/public/file-requests/{token}/uploads/{upload_id}/content"
            ))
            .header(header::CONTENT_LENGTH, "5")
            .body(Body::from("hello"))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let result = json_body(response).await;
    assert_eq!(result["name"], "submission.txt");
    assert_eq!(result["sizeBytes"], 5);
    assert_eq!(result["uploadedFiles"], 1);
    assert_eq!(result["uploadedBytes"], 5);
    let file_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node WHERE kind = 'file' AND parent_id = $1 AND name = 'submission.txt' \
         AND deleted_at IS NULL",
    )
    .bind(folder.id)
    .fetch_one(&pool)
    .await
    .expect("file count");
    assert_eq!(file_count, 1);
    let audit_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM audit_log WHERE action = 'file_request.uploaded')",
    )
    .fetch_one(&pool)
    .await
    .expect("audit");
    assert!(audit_exists);

    // Second upload of 4 bytes exceeds remaining maxTotalBytes (9 - 5 = 4? exactly 4 is allowed;
    // use 5 bytes to exceed).
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "too-total.txt", "contentType": "text/plain", "sizeBytes": 5 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Upload a second small file, then maxFiles is reached.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "two.txt", "contentType": "text/plain", "sizeBytes": 2 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let second = json_body(response).await;
    let second_id = second["uploadId"].as_str().expect("id").to_owned();
    let response = send(
        &app,
        Request::builder()
            .method(Method::PUT)
            .uri(format!(
                "/api/v1/public/file-requests/{token}/uploads/{second_id}/content"
            ))
            .header(header::CONTENT_LENGTH, "2")
            .body(Body::from("ok"))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "third.txt", "contentType": "text/plain", "sizeBytes": 1 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // List/get/revoke management API, then public access is uniformly unavailable.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let list = json_body(response).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["uploadedFiles"], 2);
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/file-requests/{request_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(json_body(response).await["revokedAt"].is_string());
    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/public/file-requests/{token}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "late.txt", "contentType": "text/plain", "sizeBytes": 1 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn search_activity_and_webhook_delivery(pool: PgPool) {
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
    let bob_space = personal_space(&pool, bob).await;
    let alice_token = token_for(&pool, alice, "alice-m10").await;
    let admin_token = token_for(&pool, admin.id, "admin-m10").await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket");

    let report_folder = metadata::create_folder(&pool, alice, alice_space, None, "Project Report")
        .await
        .expect("folder");
    let nested_report_folder =
        metadata::create_folder(&pool, alice, alice_space, Some(report_folder.id), "2026")
            .await
            .expect("nested folder");

    upload_file(
        &pool,
        &storage,
        alice,
        alice_space,
        Some(report_folder.id),
        "annual-report.txt",
        "text/plain",
        b"report",
    )
    .await;
    upload_file(
        &pool,
        &storage,
        alice,
        alice_space,
        None,
        "notes.md",
        "text/markdown",
        b"notes",
    )
    .await;
    upload_file(
        &pool,
        &storage,
        bob,
        bob_space,
        None,
        "alice-secret-report.txt",
        "text/plain",
        b"secret",
    )
    .await;
    let app = router(
        AppState::with_dependencies(pool.clone(), storage.clone())
            .with_webhook_allow_private_networks(true),
    );

    // Resolve a nested folder path for location quick jump.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!(
                "/api/v1/spaces/{alice_space}/folders/resolve?path=%2FProject%20Report%2F2026"
            ),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_body(response).await["id"],
        nested_report_folder.id.to_string()
    );
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/spaces/{alice_space}/folders/resolve?path=%2Fmissing"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Alice searches her accessible spaces only.
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/search?q=report", &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let search = json_body(response).await;
    let items = search["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|item| item["name"] == "Project Report"));
    assert!(items.iter().any(|item| item["name"] == "annual-report.txt"));
    assert!(
        !items
            .iter()
            .any(|item| item["name"] == "alice-secret-report.txt")
    );

    let response = send(
        &app,
        api_request(
            Method::GET,
            "/api/v1/search?q=report&kind=file",
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let search = json_body(response).await;
    assert_eq!(search["items"].as_array().unwrap().len(), 1);
    assert_eq!(search["items"][0]["kind"], "file");

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/search?q=report&spaceId={bob_space}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::GET,
            "/api/v1/search?q=report&minSize=5&maxSize=10",
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let search = json_body(response).await;
    assert_eq!(search["items"].as_array().unwrap().len(), 1);
    assert_eq!(search["items"][0]["name"], "annual-report.txt");
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/search?q=", &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Activity: Alice sees her own events but not Bob's folder creation; admin sees tenant events.
    let response = send(
        &app,
        api_request(
            Method::GET,
            "/api/v1/activity?limit=100",
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let activity = json_body(response).await;
    let events = activity.as_array().expect("events");
    assert!(
        events
            .iter()
            .any(|event| event["action"] == "folder.created")
    );
    assert!(
        events
            .iter()
            .all(|event| event["actorName"] != json!("bob"))
    );
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/activity?action=folder.created&spaceId={alice_space}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let filtered = json_body(response).await;
    assert!(!filtered.as_array().unwrap().is_empty());
    assert!(
        filtered
            .as_array()
            .unwrap()
            .iter()
            .all(|event| event["action"] == "folder.created")
    );
    let response = send(
        &app,
        api_request(
            Method::GET,
            "/api/v1/activity?limit=100",
            &admin_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let admin_activity = json_body(response).await;
    assert!(
        admin_activity
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["actorName"] == "bob")
    );

    // Webhook test receiver.
    type HookHits = Arc<Mutex<Vec<(HeaderMap, Vec<u8>)>>>;

    #[derive(Clone, Default)]
    struct ReceiverState {
        hits: HookHits,
    }
    async fn hook(
        State(state): State<ReceiverState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> impl IntoResponse {
        state
            .hits
            .lock()
            .expect("lock")
            .push((headers, body.to_vec()));
        StatusCode::OK
    }
    let receiver_state = ReceiverState::default();
    let receiver_app = Router::new()
        .route("/hook", post(hook))
        .with_state(receiver_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, receiver_app).await;
    });

    // Regular user cannot manage webhooks.
    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/webhooks",
            &alice_token,
            Some(json!({ "name": "not-admin", "url": format!("http://{address}/hook") })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/webhooks",
            &admin_token,
            Some(json!({
                "name": "folder-events",
                "url": format!("http://{address}/hook"),
                "events": ["folder.created"]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let webhook_id = created["webhook"]["id"]
        .as_str()
        .expect("webhook id")
        .to_owned();
    let secret = created["secret"].as_str().expect("secret").to_owned();
    assert!(created["webhook"].get("secret").is_none());

    // Trigger a folder creation event and deliver through a scan worker.
    metadata::create_folder(&pool, alice, alice_space, None, "Webhook Trigger")
        .await
        .expect("trigger folder");
    let worker = worker(&pool, &storage, &["scan"]);
    let outcome = worker.process_one().await.expect("deliver");
    assert!(matches!(
        outcome,
        TaskOutcome::Completed { kind, .. } if kind == "webhook.deliver"
    ));
    let hits = receiver_state.hits.lock().expect("lock").clone();
    assert_eq!(hits.len(), 1);
    let (headers, body) = &hits[0];
    assert_eq!(headers["x-cloudfile-event"], "folder.created");
    let signature = headers["x-cloudfile-signature"]
        .to_str()
        .expect("signature");
    assert!(signature.starts_with("sha256="));
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
    let expected: String = ring::hmac::sign(&key, body)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(signature, format!("sha256={expected}"));
    let payload: Value = serde_json::from_slice(body).expect("payload json");
    assert_eq!(payload["event"], "folder.created");
    let delivery_status: String = sqlx::query_scalar(
        "SELECT status FROM webhook_delivery WHERE webhook_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(webhook_id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .expect("delivery");
    assert_eq!(delivery_status, "delivered");
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/webhooks/{webhook_id}/deliveries"),
            &admin_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let deliveries = json_body(response).await;
    assert_eq!(deliveries[0]["status"], "delivered");
    assert_eq!(deliveries[0]["attempts"], 1);
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/webhooks", &admin_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await.as_array().unwrap().len(), 1);
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/webhooks/{webhook_id}"),
            &admin_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
async fn file_request_rejects_invalid_allowed_content_types(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-fr-types").await;
    let folder = metadata::create_folder(&pool, alice, space_id, None, "Inbox")
        .await
        .expect("folder");
    let storage = storage_from_env();
    let app = router(AppState::with_dependencies(pool.clone(), storage));

    for invalid in [
        json!([]),
        json!(["text"]),
        json!([""]),
        json!(["image/*/*"]),
    ] {
        let response = send(
            &app,
            api_request(
                Method::POST,
                &format!("/api/v1/spaces/{space_id}/file-requests"),
                &alice_token,
                Some(json!({
                    "folderId": folder.id,
                    "title": "Invalid types",
                    "allowedContentTypes": invalid
                })),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM file_request")
        .fetch_one(&pool)
        .await
        .expect("file request count");
    assert_eq!(count, 0);

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &alice_token,
            Some(json!({
                "folderId": folder.id,
                "title": "Valid types",
                "allowedContentTypes": ["text/*", "*/*"]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(
        json_body(response).await["request"]["allowedContentTypes"],
        json!(["text/*", "*"])
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn file_request_concurrent_uploads_reserve_capacity_and_commit_atomically(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-fr-concurrent").await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket");
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes) VALUES ($1, $2, 100000)",
    )
    .bind(space_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .expect("quota row");
    let folder = metadata::create_folder(&pool, alice, space_id, None, "Inbox")
        .await
        .expect("folder");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &alice_token,
            Some(json!({
                "folderId": folder.id,
                "title": "Concurrent",
                "maxFiles": 2,
                "maxTotalBytes": 10,
                "maxFileBytes": 10,
                "allowedContentTypes": ["text/plain"]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let token = created["token"].as_str().expect("token").to_owned();
    let request_id: Uuid = created["request"]["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("uuid");

    let public_upload_request = |name: &str, size: i64| {
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "name": name,
                    "contentType": "text/plain",
                    "sizeBytes": size
                })
                .to_string(),
            ))
            .expect("request")
    };
    let (first, second) = tokio::join!(
        send(&app, public_upload_request("one.txt", 5)),
        send(&app, public_upload_request("two.txt", 5)),
    );
    assert_eq!(first.status(), StatusCode::CREATED);
    assert_eq!(second.status(), StatusCode::CREATED);
    let first_id = json_body(first).await["uploadId"]
        .as_str()
        .expect("first id")
        .to_owned();
    let second_id = json_body(second).await["uploadId"]
        .as_str()
        .expect("second id")
        .to_owned();

    let content_request = |upload_id: &str, body: &'static str| {
        Request::builder()
            .method(Method::PUT)
            .uri(format!(
                "/api/v1/public/file-requests/{token}/uploads/{upload_id}/content"
            ))
            .header(header::CONTENT_LENGTH, body.len().to_string())
            .body(Body::from(body))
            .expect("request")
    };
    let (first_done, second_done) = tokio::join!(
        send(&app, content_request(&first_id, "hello")),
        send(&app, content_request(&second_id, "world")),
    );
    assert_eq!(first_done.status(), StatusCode::OK);
    assert_eq!(second_done.status(), StatusCode::OK);
    let (uploaded_files, uploaded_bytes): (i32, i64) =
        sqlx::query_as("SELECT uploaded_files, uploaded_bytes FROM file_request WHERE id = $1")
            .bind(request_id)
            .fetch_one(&pool)
            .await
            .expect("request counters");
    assert_eq!((uploaded_files, uploaded_bytes), (2, 10));
    let files: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node WHERE kind = 'file' AND parent_id = $1 AND deleted_at IS NULL",
    )
    .bind(folder.id)
    .fetch_one(&pool)
    .await
    .expect("file count");
    assert_eq!(files, 2);

    // A reserved-then-failed submission must release its capacity reservation.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &alice_token,
            Some(json!({
                "folderId": folder.id,
                "title": "Failure release",
                "maxFiles": 1,
                "maxTotalBytes": 10,
                "maxFileBytes": 10,
                "allowedContentTypes": ["text/plain"]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let fail_token = created["token"].as_str().expect("token").to_owned();
    let fail_id: Uuid = created["request"]["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("uuid");
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{fail_token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "dup.txt", "contentType": "text/plain", "sizeBytes": 5 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let failed_upload = json_body(response).await["uploadId"]
        .as_str()
        .expect("upload id")
        .to_owned();
    metadata::create_file(
        &pool,
        alice,
        space_id,
        Some(folder.id),
        "dup.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("existing name");
    let response = send(
        &app,
        Request::builder()
            .method(Method::PUT)
            .uri(format!(
                "/api/v1/public/file-requests/{fail_token}/uploads/{failed_upload}/content"
            ))
            .header(header::CONTENT_LENGTH, "5")
            .body(Body::from("dup!!"))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let (uploaded_files, uploaded_bytes): (i32, i64) =
        sqlx::query_as("SELECT uploaded_files, uploaded_bytes FROM file_request WHERE id = $1")
            .bind(fail_id)
            .fetch_one(&pool)
            .await
            .expect("failed request counters");
    assert_eq!((uploaded_files, uploaded_bytes), (0, 0));
    let failed_status: String =
        sqlx::query_scalar("SELECT status FROM upload_session WHERE id = $1")
            .bind(Uuid::parse_str(&failed_upload).expect("uuid"))
            .fetch_one(&pool)
            .await
            .expect("failed session status");
    assert_eq!(failed_status, "failed");

    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/public/file-requests/{fail_token}/uploads"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "fresh.txt", "contentType": "text/plain", "sizeBytes": 5 })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let fresh_upload = json_body(response).await["uploadId"]
        .as_str()
        .expect("upload id")
        .to_owned();
    let response = send(
        &app,
        Request::builder()
            .method(Method::PUT)
            .uri(format!(
                "/api/v1/public/file-requests/{fail_token}/uploads/{fresh_upload}/content"
            ))
            .header(header::CONTENT_LENGTH, "5")
            .body(Body::from("fresh"))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let completed = json_body(response).await;
    assert_eq!(completed["uploadedFiles"], 1);
    assert_eq!(completed["uploadedBytes"], 5);

    // Concurrent public upload creation cannot exceed maxFiles via a check-then-act race.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/file-requests"),
            &alice_token,
            Some(json!({
                "folderId": folder.id,
                "title": "Concurrent limit",
                "maxFiles": 1,
                "maxTotalBytes": 10,
                "maxFileBytes": 10,
                "allowedContentTypes": ["text/plain"]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let limit_token = created["token"].as_str().expect("token").to_owned();
    let limit_id: Uuid = created["request"]["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("uuid");
    let limit_request = |name: &str| {
        Request::builder()
            .method(Method::POST)
            .uri(format!(
                "/api/v1/public/file-requests/{limit_token}/uploads"
            ))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": name, "contentType": "text/plain", "sizeBytes": 5 }).to_string(),
            ))
            .expect("request")
    };
    let (left, right) = tokio::join!(
        send(&app, limit_request("left.txt")),
        send(&app, limit_request("right.txt")),
    );
    let mut statuses = vec![left.status(), right.status()];
    statuses.sort_by_key(|status| status.as_u16());
    assert_eq!(statuses, vec![StatusCode::CREATED, StatusCode::CONFLICT]);
    let active_links: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_request_upload fru          JOIN upload_session s ON s.id = fru.upload_id          WHERE fru.request_id = $1            AND s.status IN ('preparing', 'created', 'uploading', 'verifying', 'committing')",
    )
    .bind(limit_id)
    .fetch_one(&pool)
    .await
    .expect("active reservation count");
    assert_eq!(active_links, 1);

    let keys: Vec<String> =
        sqlx::query_scalar("SELECT object_key FROM blob WHERE tenant_id = $1 AND object_key <> ''")
            .bind(admin.tenant_id)
            .fetch_all(&pool)
            .await
            .expect("blob keys");
    for key in keys {
        let _ = storage.delete_object(&key).await;
    }
}
