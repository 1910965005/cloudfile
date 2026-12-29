use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    router,
    spaces::ensure_personal_space,
    state::AppState,
    upload::UploadSettings,
    version::{self, VersionSettings},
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

async fn upload_bytes(
    app: &Router,
    token: &str,
    space_id: Uuid,
    name: &str,
    bytes: &'static [u8],
    target_file_id: Option<Uuid>,
) -> (Value, Uuid) {
    let mut body = json!({
        "name": name,
        "contentType": "text/plain",
        "sizeBytes": bytes.len(),
    });
    if let Some(target) = target_file_id {
        body["targetFileId"] = json!(target);
    }
    let response = send(
        app,
        request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/uploads"),
            token,
            Some(body),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED, "create upload");
    let created = json_body(response).await;
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let blob_id: Uuid = created["blobId"]
        .as_str()
        .expect("blob")
        .parse()
        .expect("blob uuid");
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
            token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK, "complete upload");
    let completed = json_body(response).await;
    (completed["file"].clone(), blob_id)
}

#[sqlx::test(migrations = "./migrations")]
async fn file_versions_upload_restore_delete_quota_permissions_and_prune(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-versions").await;
    let bob_token = token_for(&pool, bob, "bob-versions").await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let (file, blob1) = upload_bytes(&app, &alice_token, space_id, "doc.txt", b"v1", None).await;
    let file_id: Uuid = file["id"].as_str().expect("file id").parse().expect("uuid");
    assert_eq!(file["sizeBytes"], 2);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/versions"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let versions = json_body(response).await;
    let items = versions.as_array().expect("versions");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["versionNo"], 1);
    assert_eq!(items[0]["isCurrent"], true);
    let v1_id = items[0]["id"].as_str().expect("v1").to_owned();

    // Upload a new version targeting the existing file.
    let (file2, blob2) = upload_bytes(
        &app,
        &alice_token,
        space_id,
        "ignored-name.txt",
        b"version two body",
        Some(file_id),
    )
    .await;
    assert_eq!(file2["name"], "doc.txt");
    assert_eq!(file2["sizeBytes"], 16);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/versions"),
            &alice_token,
            None,
        ),
    )
    .await;
    let versions = json_body(response).await;
    let items = versions.as_array().expect("versions");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["versionNo"], 2);
    assert_eq!(items[0]["isCurrent"], true);
    assert_eq!(items[1]["versionNo"], 1);
    assert_eq!(items[1]["isCurrent"], false);
    let v2_id = items[0]["id"].as_str().expect("v2").to_owned();
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used");
    assert_eq!(used, 18);

    // Version download returns historical bytes.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/versions/{v1_id}/download"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_body(response).await, b"v1");

    // Foreign user cannot see versions or upload a new version.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/versions"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/uploads"),
            &bob_token,
            Some(json!({
                "name": "steal.txt",
                "contentType": "text/plain",
                "sizeBytes": 1,
                "targetFileId": file_id,
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Restore v1 => new current v3 with old content, history retained.
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/files/{file_id}/versions/{v1_id}/restore"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let restored_file = json_body(response).await;
    assert_eq!(restored_file["sizeBytes"], 2);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/versions"),
            &alice_token,
            None,
        ),
    )
    .await;
    let versions = json_body(response).await;
    let items = versions.as_array().expect("versions");
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["versionNo"], 3);
    assert_eq!(items[0]["isCurrent"], true);
    assert_eq!(items[0]["source"], "restore");
    assert_eq!(items[0]["restoredFromVersionId"], v1_id);
    let v3_id = items[0]["id"].as_str().expect("v3").to_owned();
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used");
    assert_eq!(used, 20);

    // Current version cannot be deleted.
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/files/{file_id}/versions/{v3_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // Delete historical v2: releases its quota and queues blob cleanup.
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/files/{file_id}/versions/{v2_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used after delete");
    assert_eq!(used, 4);
    let blob2_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(blob2)
        .fetch_one(&pool)
        .await
        .expect("blob2");
    assert_eq!(blob2_status, "deleted");
    let cleanup_task: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'file.cleanup' AND reference_id = $1",
    )
    .bind(blob2)
    .fetch_one(&pool)
    .await
    .expect("cleanup");
    assert_eq!(cleanup_task, 1);
    let blob1_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(blob1)
        .fetch_one(&pool)
        .await
        .expect("blob1");
    assert_eq!(blob1_status, "committed");

    // Add more versions and prune by policy: top 2 remain, rest pruned.
    let (_, blob4) = upload_bytes(
        &app,
        &alice_token,
        space_id,
        "doc.txt",
        b"version four",
        Some(file_id),
    )
    .await;
    let (_, blob5) = upload_bytes(
        &app,
        &alice_token,
        space_id,
        "doc.txt",
        b"version five!",
        Some(file_id),
    )
    .await;
    let settings = VersionSettings {
        enabled: true,
        max_versions_per_file: 2,
        retention_days: 90,
    };
    let pruned = version::prune_versions(
        &pool,
        settings,
        UploadSettings::default().default_space_quota_bytes,
        100,
    )
    .await
    .expect("prune");
    assert!(pruned >= 2);
    let remaining: Vec<(i32, bool)> = sqlx::query_as(
        "SELECT version_no, (id = (SELECT current_version_id FROM node WHERE id = $1 AND kind = 'file')) \
         FROM file_version WHERE node_id = $1 ORDER BY version_no DESC",
    )
    .bind(file_id)
    .fetch_all(&pool)
    .await
    .expect("remaining");
    assert_eq!(remaining.len(), 2);
    assert!(remaining[0].0 == 5 && remaining[0].1);
    assert_eq!(remaining[1].0, 4);
    // Quota matches the remaining versions (version four = 12 bytes + version five = 13 bytes).
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used after prune");
    assert_eq!(used, 25);
    let _ = blob4;
    let _ = blob5;

    // Audit records exist for version lifecycle.
    let audits: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log WHERE action LIKE 'file.version_%' ORDER BY created_at",
    )
    .fetch_all(&pool)
    .await
    .expect("audits");
    assert!(audits.contains(&"file.version_created".to_owned()));
    assert!(audits.contains(&"file.version_restored".to_owned()));
    assert!(audits.contains(&"file.version_deleted".to_owned()));
    assert!(audits.contains(&"file.version_pruned".to_owned()));
    let _ = storage.delete_object(&format!("blobs/{blob1}")).await;
    let _ = storage.delete_object(&format!("blobs/{blob2}")).await;
    let _ = storage.delete_object(&format!("blobs/{blob4}")).await;
    let _ = storage.delete_object(&format!("blobs/{blob5}")).await;
}
