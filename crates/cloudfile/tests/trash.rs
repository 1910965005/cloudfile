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
    trash,
};
use cloudfile_storage::{S3Config, S3Storage};
use http_body_util::BodyExt;
use serde_json::Value;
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

fn api_request(method: Method, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .expect("valid request")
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
    .expect("blob row inserted");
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
async fn trash_restores_purges_permissions_and_retention(pool: PgPool) {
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
    let alice_token = token_for(
        &pool,
        alice,
        "alice-trash",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let bob_token = token_for(&pool, bob, "bob-trash", &["spaces:read", "spaces:write"]).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes, used_bytes) \
         VALUES ($1, $2, 10000, 0)",
    )
    .bind(space_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .expect("quota row");

    let (file, blob_id) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        None,
        "report.txt",
        b"hello",
    )
    .await;
    sqlx::query("UPDATE space_quota SET used_bytes = 5 WHERE space_id = $1")
        .bind(space_id)
        .execute(&pool)
        .await
        .expect("used set");

    // Delete moves to trash without releasing quota or deleting the blob.
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/files/{}", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let trashed: (Option<chrono::DateTime<chrono::Utc>>, Option<Uuid>) =
        sqlx::query_as("SELECT deleted_at, trash_batch FROM node WHERE kind = 'file' AND id = $1")
            .bind(file.id)
            .fetch_one(&pool)
            .await
            .expect("trashed row");
    assert!(trashed.0.is_some());
    assert!(trashed.1.is_some());
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used");
    assert_eq!(used, 5);
    let blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob status");
    assert_eq!(blob_status, "committed");
    assert!(matches!(
        metadata::get_file(&pool, alice, file.id).await,
        Err(metadata::MetadataError::NotFound)
    ));

    // Trash list is visible only to space members.
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/trash", &alice_token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    let list = entries.as_array().expect("trash list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["kind"], "file");
    assert_eq!(list[0]["nodeId"], file.id.to_string());
    assert_eq!(list[0]["name"], "report.txt");
    assert!(list[0]["purgeAfter"].is_string());

    let response = send(&app, api_request(Method::GET, "/api/v1/trash", &bob_token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_body(response)
            .await
            .as_array()
            .expect("bob list")
            .len(),
        0
    );

    // Restore brings the file back and keeps quota untouched.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/trash/{}/restore", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let restored = metadata::get_file(&pool, alice, file.id)
        .await
        .expect("file restored");
    assert_eq!(restored.name, "report.txt");

    // Trash again and permanently purge: quota released, blob cleanup queued.
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/files/{}", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/trash/{}", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node WHERE kind = 'file' AND id = $1")
            .bind(file.id)
            .fetch_one(&pool)
            .await
            .expect("file count");
    assert_eq!(remaining, 0);
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used after purge");
    assert_eq!(used, 0);
    let blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob status after purge");
    assert_eq!(blob_status, "deleted");
    let cleanup_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'file.cleanup' AND reference_id = $1",
    )
    .bind(blob_id)
    .fetch_one(&pool)
    .await
    .expect("cleanup task");
    assert_eq!(cleanup_count, 1);
    let audits: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log WHERE action IN \
         ('file.trashed', 'file.restored', 'file.purged') ORDER BY created_at",
    )
    .fetch_all(&pool)
    .await
    .expect("audits");
    assert_eq!(audits.first().map(String::as_str), Some("file.trashed"));
    assert!(audits.contains(&"file.restored".to_owned()));
    assert!(audits.contains(&"file.purged".to_owned()));

    // Folder subtree trash/restore/purge in one batch.
    let folder = metadata::create_folder(&pool, alice, space_id, None, "Docs")
        .await
        .expect("folder");
    let child = metadata::create_folder(&pool, alice, space_id, Some(folder.id), "Child")
        .await
        .expect("child folder");
    let (child_file, child_blob) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        Some(child.id),
        "inside.txt",
        b"inside",
    )
    .await;
    sqlx::query("UPDATE space_quota SET used_bytes = 6 WHERE space_id = $1")
        .bind(space_id)
        .execute(&pool)
        .await
        .expect("used set folder");

    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/folders/{}", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let batches: Vec<Option<Uuid>> = sqlx::query_scalar(
        "SELECT trash_batch FROM node WHERE kind = 'folder' AND id = ANY($1) \
         UNION ALL SELECT trash_batch FROM node WHERE kind = 'file' AND id = $2",
    )
    .bind(vec![folder.id, child.id])
    .bind(child_file.id)
    .fetch_all(&pool)
    .await
    .expect("batches");
    assert_eq!(batches.len(), 3);
    assert!(
        batches
            .iter()
            .all(|batch| *batch == batches[0] && batch.is_some())
    );
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/trash", &alice_token),
    )
    .await;
    let list = json_body(response).await;
    assert_eq!(list.as_array().expect("list").len(), 1);
    assert_eq!(list[0]["kind"], "folder");
    assert_eq!(list[0]["name"], "Docs");

    // Trash details and read-only folder children are available to space members.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/{}", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let detail = json_body(response).await;
    assert_eq!(detail["kind"], "folder");
    assert_eq!(detail["originalPath"], "/Docs");
    assert_eq!(detail["deletedBy"], alice.to_string());
    assert_eq!(detail["deletedByName"], "alice");
    assert_eq!(detail["ancestors"][0]["nodeId"], folder.id.to_string());
    assert_eq!(detail["ancestors"][0]["name"], "Docs");

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/{}/entries", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let children = json_body(response).await;
    let children = children.as_array().expect("children");
    assert_eq!(children.len(), 1);
    assert_eq!(children[0]["name"], "Child");
    assert_eq!(children[0]["kind"], "folder");

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/{}/entries", child.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let grandchildren = json_body(response).await;
    assert_eq!(
        grandchildren.as_array().expect("grandchildren")[0]["name"],
        "inside.txt"
    );

    // Trash read-only preview endpoint is routed and enforces membership.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/{}/preview/sm/status", child_file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/{}/preview/sm/status", child_file.id),
            &bob_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/{}", folder.id),
            &bob_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/trash/{}/restore", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(metadata::get_folder(&pool, alice, child.id).await.is_ok());
    assert!(
        metadata::get_file(&pool, alice, child_file.id)
            .await
            .is_ok()
    );

    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/folders/{}", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/trash/{}", folder.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let folder_count: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM node WHERE kind = 'folder' AND id = ANY($1)) + \
                (SELECT count(*) FROM node WHERE kind = 'file' AND id = $2)",
    )
    .bind(vec![folder.id, child.id])
    .bind(child_file.id)
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(folder_count, 0);
    let used: i64 = sqlx::query_scalar("SELECT used_bytes FROM space_quota WHERE space_id = $1")
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .expect("used after folder purge");
    assert_eq!(used, 0);
    let child_blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(child_blob)
        .fetch_one(&pool)
        .await
        .expect("blob");
    assert_eq!(child_blob_status, "deleted");

    // Retention sweep purges expired trash.
    let (old_file, old_blob) =
        create_file_with_blob(&pool, &storage, alice, space_id, None, "old.txt", b"old").await;
    sqlx::query("UPDATE space_quota SET used_bytes = 3 WHERE space_id = $1")
        .bind(space_id)
        .execute(&pool)
        .await
        .expect("used old");
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/files/{}", old_file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    sqlx::query(
        "UPDATE node SET deleted_at = now() - interval '31 days' WHERE kind = 'file' AND id = $1",
    )
    .bind(old_file.id)
    .execute(&pool)
    .await
    .expect("age trash");
    let purged = trash::purge_expired_trash(&pool, 30, 10)
        .await
        .expect("expired purge");
    assert_eq!(purged, 1);
    let old_exists: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node WHERE kind = 'file' AND id = $1")
            .bind(old_file.id)
            .fetch_one(&pool)
            .await
            .expect("old exists");
    assert_eq!(old_exists, 0);
    let old_blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(old_blob)
        .fetch_one(&pool)
        .await
        .expect("old blob");
    assert_eq!(old_blob_status, "deleted");

    let _ = storage.delete_object(&format!("blobs/{blob_id}")).await;
    let _ = storage.delete_object(&format!("blobs/{child_blob}")).await;
    let _ = storage.delete_object(&format!("blobs/{old_blob}")).await;
}

#[sqlx::test(migrations = "./migrations")]
async fn trash_rejects_cross_user_mutation_and_reports_empty(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice", &["spaces:read", "spaces:write"]).await;
    let bob_token = token_for(&pool, bob, "bob", &["spaces:read", "spaces:write"]).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));
    let (file, blob_id) = create_file_with_blob(
        &pool,
        &storage,
        alice,
        space_id,
        None,
        "private.txt",
        b"secret",
    )
    .await;

    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/files/{}", file.id),
            &bob_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/files/{}", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/trash/{}/restore", file.id),
            &bob_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/trash/{}", file.id),
            &bob_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let _ = storage.delete_object(&format!("blobs/{blob_id}")).await;
}
