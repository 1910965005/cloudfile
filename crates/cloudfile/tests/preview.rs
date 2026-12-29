use axum::{
    Router,
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    preview::{self, PreviewVariant},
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

async fn upload_file(
    app: &Router,
    token: &str,
    space_id: Uuid,
    name: &str,
    content_type: &str,
    body: &[u8],
) -> (String, Uuid) {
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
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob id")
        .parse()
        .expect("blob uuid");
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
    (
        completed["file"]["id"]
            .as_str()
            .expect("file id")
            .to_owned(),
        blob_id,
    )
}

#[sqlx::test(migrations = "./migrations")]
async fn preview_status_permissions_content_headers_and_delete_lifecycle(pool: PgPool) {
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
    let space_id = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-full", &["spaces:read", "spaces:write"]).await;
    let bob_token = token_for(&pool, bob, "bob-full", &["spaces:read", "spaces:write"]).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let (file_id, blob_id) = upload_file(
        &app,
        &alice_token,
        space_id,
        "photo.png",
        "image/png",
        b"fake-png-content",
    )
    .await;

    // Upload commit enqueues an idempotent sm preview generation task.
    let asset_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM preview_asset WHERE source_blob_id = $1 AND variant = 'sm'",
    )
    .bind(blob_id)
    .fetch_one(&pool)
    .await
    .expect("preview asset enqueued");
    let asset_status: String = sqlx::query_scalar("SELECT status FROM preview_asset WHERE id = $1")
        .bind(asset_id)
        .fetch_one(&pool)
        .await
        .expect("preview asset row");
    assert_eq!(asset_status, "pending");
    let task: (String, String, Uuid, Value) = sqlx::query_as(
        "SELECT kind, queue, reference_id, payload FROM task \
         WHERE kind = 'preview.generate' AND reference_id = $1",
    )
    .bind(asset_id)
    .fetch_one(&pool)
    .await
    .expect("preview task enqueued");
    assert_eq!(task.0, "preview.generate");
    assert_eq!(task.1, "preview");
    assert_eq!(task.3["blobId"], blob_id.to_string());
    assert_eq!(task.3["variant"], "sm");
    assert_eq!(task.3["specVersion"], preview::PREVIEW_SPEC_VERSION);
    assert_eq!(
        task.3["generatorVersion"],
        preview::PREVIEW_GENERATOR_VERSION
    );

    let status_uri = format!("/api/v1/files/{file_id}/preview/sm/status");
    let content_uri = format!("/api/v1/files/{file_id}/preview/sm");
    let response = send(
        &app,
        json_request(Method::GET, &status_uri, &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let status = json_body(response).await;
    assert_eq!(status["fileId"], file_id);
    assert_eq!(status["variant"], "sm");
    assert_eq!(status["status"], "pending");

    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "preview_not_ready"
    );
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/preview/lg/status"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        json_request(Method::GET, &status_uri, &bob_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Simulate the preview worker producing the sm variant.
    let preview_key = preview::preview_object_key(blob_id, PreviewVariant::Sm, "webp");
    let stored = storage
        .put_object(&preview_key, bytes::Bytes::from_static(b"preview-bytes"))
        .await
        .expect("preview object stored");
    sqlx::query(
        "UPDATE preview_asset \
         SET status = 'ready', content_type = 'image/webp', width = 256, height = 128, \
             byte_length = 13, storage_bucket = $2, storage_key = $3, \
             checksum_algorithm = 'CRC64NVME', checksum_value = $4, generated_at = now(), \
             updated_at = now() \
         WHERE id = $1",
    )
    .bind(asset_id)
    .bind(storage.bucket())
    .bind(&preview_key)
    .bind(stored.checksum_crc64_nvme.as_deref())
    .execute(&pool)
    .await
    .expect("preview asset ready");

    let response = send(
        &app,
        json_request(Method::GET, &status_uri, &alice_token, None),
    )
    .await;
    let status = json_body(response).await;
    assert_eq!(status["status"], "ready");
    assert_eq!(status["contentType"], "image/webp");
    assert_eq!(status["width"], 256);
    assert_eq!(status["height"], 128);
    assert_eq!(status["byteLength"], 13);

    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("image/webp")
    );
    assert!(
        response
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("immutable"))
    );
    assert!(
        response
            .headers()
            .get(header::ETAG)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("\"preview-"))
    );
    assert_eq!(
        response
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes();
    assert_eq!(&body[..], b"preview-bytes");

    let response = send(
        &app,
        json_request(Method::GET, &content_uri, &bob_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // md is generated on demand and shares the same idempotent task queue.
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/preview/md/status"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "pending");
    let preview_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'preview.generate' AND queue = 'preview'",
    )
    .fetch_one(&pool)
    .await
    .expect("preview task count");
    assert_eq!(preview_tasks, 2);

    // Non-image files are unsupported and do not enqueue preview tasks.
    let (text_id, _) = upload_file(
        &app,
        &alice_token,
        space_id,
        "note.txt",
        "text/plain",
        b"hello",
    )
    .await;
    let response = send(
        &app,
        json_request(
            Method::GET,
            &format!("/api/v1/files/{text_id}/preview/sm/status"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "preview_unavailable"
    );
    let text_previews: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_asset a JOIN node f ON f.kind = 'file' AND f.blob_id = a.source_blob_id \
         WHERE f.id = $1",
    )
    .bind(Uuid::parse_str(&text_id).expect("text uuid"))
    .fetch_one(&pool)
    .await
    .expect("text preview count");
    assert_eq!(text_previews, 0);

    // Deleting the image file marks derived previews stale and queues cleanup.
    let response = send(
        &app,
        json_request(
            Method::DELETE,
            &format!("/api/v1/files/{file_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    // Stage 11: delete moves the file to trash while previews remain usable
    // for restoration; only permanent purge marks previews stale and queues cleanup.
    let stale_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_asset WHERE source_blob_id = $1 AND status = 'stale'",
    )
    .bind(blob_id)
    .fetch_one(&pool)
    .await
    .expect("stale preview count");
    assert_eq!(stale_count, 0);
    let response = send(
        &app,
        json_request(
            Method::DELETE,
            &format!("/api/v1/trash/{file_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let stale_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_asset WHERE source_blob_id = $1 AND status = 'stale'",
    )
    .bind(blob_id)
    .fetch_one(&pool)
    .await
    .expect("stale preview count after purge");
    assert_eq!(stale_count, 2);
    let cleanup_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'preview.cleanup' AND queue = 'preview' \
         AND reference_id = $1",
    )
    .bind(blob_id)
    .fetch_one(&pool)
    .await
    .expect("preview cleanup task count");
    assert_eq!(cleanup_tasks, 1);

    // Clean test objects from the shared RustFS bucket.
    let blob_key: String = sqlx::query_scalar("SELECT object_key FROM blob WHERE id = $1")
        .bind(blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob key");
    let _ = storage.delete_object(&preview_key).await;
    let _ = storage.delete_object(&blob_key).await;
}
