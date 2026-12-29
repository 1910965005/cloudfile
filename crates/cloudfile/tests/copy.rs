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

fn post_json(uri: &str, token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request")
}

#[sqlx::test(migrations = "./migrations")]
async fn file_copy_duplicates_blob_quota_checks_permissions_and_conflicts(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-copy", &["spaces:read", "spaces:write"]).await;
    let bob_token = token_for(&pool, bob, "bob-copy", &["spaces:read", "spaces:write"]).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let blob_id = Uuid::now_v7();
    let key = format!("blobs/{blob_id}");
    storage
        .put_object(&key, bytes::Bytes::from_static(b"copy me"))
        .await
        .expect("object");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, 7, 'CRC64NVME', 'text/plain', 'committed', $5)",
    )
    .bind(blob_id)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&key)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("blob row");
    let source = metadata::create_file(
        &pool,
        alice,
        space_id,
        None,
        "source.txt",
        Some("text/plain"),
        7,
        Some(blob_id),
    )
    .await
    .expect("source");
    let folder = metadata::create_folder(&pool, alice, space_id, None, "Target")
        .await
        .expect("folder");
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes, used_bytes) VALUES ($1, $2, 100, 7)",
    )
    .bind(space_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .expect("quota");

    let response = send(
        &app,
        post_json(
            &format!("/api/v1/files/{}/copy", source.id),
            &alice_token,
            json!({ "targetParentId": folder.id, "name": "copy.txt" }),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let copied = json_body(response).await;
    let copied_id: Uuid = copied["id"].as_str().expect("id").parse().expect("uuid");
    assert_eq!(copied["name"], "copy.txt");
    assert_eq!(copied["parentId"], folder.id.to_string());
    let copied_blob: Uuid =
        sqlx::query_scalar("SELECT blob_id FROM node WHERE kind = 'file' AND id = $1")
            .bind(copied_id)
            .fetch_one(&pool)
            .await
            .expect("blob id");
    assert_ne!(copied_blob, blob_id);
    let copied_key: String = sqlx::query_scalar("SELECT object_key FROM blob WHERE id = $1")
        .bind(copied_blob)
        .fetch_one(&pool)
        .await
        .expect("key");
    let copied_bytes = storage
        .get_object(&copied_key)
        .await
        .expect("copied object");
    assert_eq!(copied_bytes.as_ref(), b"copy me");
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used");
    assert_eq!(used, 14);
    let ledger_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM quota_ledger WHERE space_id = $1 AND kind = 'settle' AND delta_bytes = 7",
    )
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .expect("ledger");
    assert_eq!(ledger_count, 1);

    // Name conflict raises 409.
    let response = send(
        &app,
        post_json(
            &format!("/api/v1/files/{}/copy", source.id),
            &alice_token,
            json!({ "targetParentId": folder.id, "name": "copy.txt" }),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // Foreign user cannot copy into alice's space.
    let response = send(
        &app,
        post_json(
            &format!("/api/v1/files/{}/copy", source.id),
            &bob_token,
            json!({ "targetParentId": folder.id, "name": "stolen.txt" }),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Quota exceeded rejects copy and leaves no extra metadata or object.
    sqlx::query("UPDATE space_quota SET quota_bytes = 14 WHERE space_id = $1")
        .bind(space_id)
        .execute(&pool)
        .await
        .expect("quota full");
    let response = send(
        &app,
        post_json(
            &format!("/api/v1/files/{}/copy", source.id),
            &alice_token,
            json!({ "targetParentId": folder.id, "name": "over.txt" }),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "quota_exceeded");
    let file_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node WHERE kind = 'file' AND space_id = $1")
            .bind(space_id)
            .fetch_one(&pool)
            .await
            .expect("count");
    assert_eq!(file_count, 2);
    let blob_count: i64 = sqlx::query_scalar("SELECT count(*) FROM blob WHERE tenant_id = $1")
        .bind(admin.tenant_id)
        .fetch_one(&pool)
        .await
        .expect("blob count");
    assert_eq!(blob_count, 2);

    let _ = storage.delete_object(&key).await;
    let _ = storage.delete_object(&copied_key).await;
}
