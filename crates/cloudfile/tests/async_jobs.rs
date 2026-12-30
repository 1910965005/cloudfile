use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    copy_job,
    identity::{bootstrap_local_admin, create_api_token},
    metadata, router,
    spaces::ensure_personal_space,
    state::AppState,
    trash::{self, TrashSettings},
    trash_batch,
    upload::{self, CreateUpload, UploadSettings},
    worker::{TaskOutcome, Worker, WorkerConfig},
};
use cloudfile_storage::{S3Config, S3Storage, StorageError};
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

async fn upload_file(
    pool: &PgPool,
    storage: &S3Storage,
    actor: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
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
            content_type: Some("text/plain".to_owned()),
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

async fn worker(pool: &PgPool, storage: &S3Storage, queues: &[&str]) -> Worker {
    Worker::new(
        pool.clone(),
        storage.clone(),
        WorkerConfig {
            worker_id: format!("test-worker-{}", Uuid::now_v7()),
            queues: queues.iter().map(|queue| (*queue).to_owned()).collect(),
            lease: std::time::Duration::from_secs(30),
            retry_base_delay: std::time::Duration::from_millis(1),
            retry_max_delay: std::time::Duration::from_millis(10),
            sweep_batch: 100,
            webhook_allow_private_networks: false,
        },
    )
}

async fn drain(worker: &Worker) -> Vec<TaskOutcome> {
    let mut outcomes = Vec::new();
    for _ in 0..50 {
        let outcome = worker.process_one().await.expect("process task");
        if matches!(outcome, TaskOutcome::Idle) {
            break;
        }
        outcomes.push(outcome);
    }
    outcomes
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

async fn quota(pool: &PgPool, space_id: Uuid) -> (i64, i64) {
    sqlx::query_as::<_, (i64, i64)>(
        "SELECT used_bytes, reserved_bytes FROM space_quota WHERE space_id = $1",
    )
    .bind(space_id)
    .fetch_one(pool)
    .await
    .expect("quota")
}

#[sqlx::test(migrations = "./migrations")]
async fn folder_copy_job_copies_tree_progress_conflict_cancel_and_quota(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-copy").await;
    let bob_token = token_for(&pool, bob, "bob-copy").await;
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

    let source = metadata::create_folder(&pool, alice, space_id, None, "Source")
        .await
        .expect("folder");
    let nested = metadata::create_folder(&pool, alice, space_id, Some(source.id), "Nested")
        .await
        .expect("nested folder");
    upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(source.id),
        "a.txt",
        b"hello",
    )
    .await;
    upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(nested.id),
        "b.txt",
        b"world!",
    )
    .await;
    let (used, reserved) = quota(&pool, space_id).await;
    assert_eq!((used, reserved), (11, 0));

    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/folders/{}/copy", source.id),
            &alice_token,
            Some(json!({ "name": "Copy Root", "conflictPolicy": "fail" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let job = json_body(response).await;
    let job_id = job["id"].as_str().expect("job id").to_owned();
    assert_eq!(job["status"], "pending");
    assert_eq!(job["totalFiles"], 2);
    assert_eq!(job["totalBytes"], 11);
    assert_eq!(job["quotaReservedBytes"], 11);
    let (used, reserved) = quota(&pool, space_id).await;
    assert_eq!((used, reserved), (11, 11));

    // Staging rows are hidden and only appear after the worker finalizes.
    let job_uuid: Uuid = job_id.parse().expect("uuid");
    let staging_name: Option<String> =
        sqlx::query_scalar("SELECT name FROM node WHERE kind = 'folder' AND staging_job_id = $1")
            .bind(job_uuid)
            .fetch_optional(&pool)
            .await
            .expect("staging before worker");
    assert!(staging_name.is_none());

    let worker = worker(&pool, &storage, &["copy"]).await;
    let outcomes = drain(&worker).await;
    assert!(outcomes.iter().any(|outcome| matches!(
        outcome,
        TaskOutcome::Completed { kind, .. } if kind == "copy.tree"
    )));

    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/copy-jobs/{job_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let done = json_body(response).await;
    assert_eq!(done["status"], "succeeded");
    assert_eq!(done["copiedFiles"], 2);
    assert_eq!(done["copiedBytes"], 11);
    assert_eq!(done["quotaReservedBytes"], 0);
    let target_node_id: Uuid = done["targetNodeId"]
        .as_str()
        .expect("target node")
        .parse()
        .expect("uuid");
    let (used, reserved) = quota(&pool, space_id).await;
    assert_eq!((used, reserved), (22, 0));

    let copied_files: Vec<(String, i64)> = sqlx::query_as(
        "SELECT name, size_bytes FROM node \
         WHERE kind = 'file' AND (parent_id = $1 OR parent_id IN (SELECT id FROM node WHERE kind = 'folder' AND parent_id = $1)) \
         ORDER BY name",
    )
    .bind(target_node_id)
    .fetch_all(&pool)
    .await
    .expect("copied files");
    assert_eq!(
        copied_files,
        vec![("a.txt".to_owned(), 5), ("b.txt".to_owned(), 6)]
    );
    let version_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_version v JOIN node f ON f.id = v.node_id \
         WHERE f.parent_id = $1 OR f.parent_id IN (SELECT id FROM node WHERE kind = 'folder' AND parent_id = $1)",
    )
    .bind(target_node_id)
    .fetch_one(&pool)
    .await
    .expect("versions");
    assert_eq!(version_count, 2);
    let sync_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sync_change WHERE space_id = $1 AND payload::text LIKE '%Copy Root%'",
    )
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .expect("sync");
    assert!(sync_rows >= 1);
    let audit_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM audit_log WHERE action = 'folder.copied')")
            .fetch_one(&pool)
            .await
            .expect("audit");
    assert!(audit_exists);

    // Bob cannot see Alice's job or copy her folder.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/copy-jobs/{job_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/folders/{}/copy", source.id),
            &bob_token,
            Some(json!({ "name": "Stolen" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Existing target name with fail policy is rejected before reserving quota.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/folders/{}/copy", source.id),
            &alice_token,
            Some(json!({ "name": "Copy Root", "conflictPolicy": "fail" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(quota(&pool, space_id).await, (22, 0));

    // Rename policy picks a unique name.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/folders/{}/copy", source.id),
            &alice_token,
            Some(json!({ "name": "Copy Root", "conflictPolicy": "rename" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let renamed_job = json_body(response).await;
    assert_eq!(renamed_job["targetName"], "Copy Root (1)");
    drain(&worker).await;
    let renamed_status: String = sqlx::query_scalar("SELECT status FROM copy_job WHERE id = $1")
        .bind(renamed_job["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .expect("status");
    assert_eq!(renamed_status, "succeeded");
    assert_eq!(quota(&pool, space_id).await, (33, 0));

    // Quota exhaustion returns 409 quota_exceeded without reserving.
    sqlx::query(
        "UPDATE space_quota SET quota_bytes = used_bytes + reserved_bytes WHERE space_id = $1",
    )
    .bind(space_id)
    .execute(&pool)
    .await
    .expect("tight quota");
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/folders/{}/copy", source.id),
            &alice_token,
            Some(json!({ "name": "Over Quota" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], "quota_exceeded");
    assert_eq!(quota(&pool, space_id).await, (33, 0));
    sqlx::query("UPDATE space_quota SET quota_bytes = 100000 WHERE space_id = $1")
        .bind(space_id)
        .execute(&pool)
        .await
        .expect("restore quota");

    // Cancellation releases reserved quota and leaves no visible target.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/folders/{}/copy", source.id),
            &alice_token,
            Some(json!({ "name": "Cancelled Copy" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let cancelled_job = json_body(response).await;
    let cancel_id = cancelled_job["id"].as_str().unwrap();
    assert_eq!(quota(&pool, space_id).await, (33, 11));
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/copy-jobs/{cancel_id}/cancel"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "cancelled");
    drain(&worker).await;
    let status_row: (String, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as("SELECT status, finished_at FROM copy_job WHERE id = $1")
            .bind(cancel_id.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .expect("cancelled row");
    assert_eq!(status_row.0, "cancelled");
    assert!(status_row.1.is_some());
    assert_eq!(quota(&pool, space_id).await, (33, 0));
    let cancelled_folder: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node WHERE kind = 'folder' AND name = 'Cancelled Copy'",
    )
    .fetch_one(&pool)
    .await
    .expect("folders");
    assert_eq!(cancelled_folder, 0);

    // Cancelling a finished job is rejected.
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/copy-jobs/{job_id}/cancel"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let _ = copy_job::get_copy_job(&pool, alice, job_uuid)
        .await
        .expect("job");
}

#[sqlx::test(migrations = "./migrations")]
async fn trash_batch_purge_restore_clear_and_expired_scheduling(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-trash").await;
    let bob_token = token_for(&pool, bob, "bob-trash").await;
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

    let file1 = upload_file(&pool, &storage, alice, space_id, None, "one.txt", b"12345").await;
    let file2 = upload_file(
        &pool, &storage, alice, space_id, None, "two.txt", b"1234567",
    )
    .await;
    let folder = metadata::create_folder(&pool, alice, space_id, None, "Folder")
        .await
        .expect("folder");
    upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(folder.id),
        "inner.txt",
        b"abcd",
    )
    .await;
    let blob_keys: Vec<String> = sqlx::query_scalar(
        "SELECT b.object_key FROM blob b JOIN node f ON f.kind = 'file' AND f.blob_id = b.id \
         WHERE f.id = ANY($1)",
    )
    .bind(vec![file1, file2])
    .fetch_all(&pool)
    .await
    .expect("blob keys");
    assert_eq!(blob_keys.len(), 2);

    trash::trash_file(&pool, alice, file1)
        .await
        .expect("trash1");
    trash::trash_file(&pool, alice, file2)
        .await
        .expect("trash2");
    trash::trash_folder(&pool, alice, folder.id)
        .await
        .expect("trash folder");
    assert_eq!(quota(&pool, space_id).await, (16, 0));

    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));
    let worker = worker(&pool, &storage, &["cleanup"]).await;

    // Batch purge two roots asynchronously.
    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/trash/purge",
            &alice_token,
            Some(json!({
                "entries": [
                    { "kind": "file", "nodeId": file1 },
                    { "kind": "file", "nodeId": file2 },
                ]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let batch = json_body(response).await;
    let batch_id = batch["id"].as_str().unwrap().to_owned();
    assert_eq!(batch["kind"], "purge");
    assert_eq!(batch["items"].as_array().unwrap().len(), 2);
    let outcomes = drain(&worker).await;
    assert!(outcomes.iter().any(|outcome| matches!(
        outcome,
        TaskOutcome::Completed { kind, .. } if kind == "trash.purge_batch"
    )));
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/batches/{batch_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let detail = json_body(response).await;
    assert_eq!(detail["status"], "succeeded");
    assert_eq!(detail["succeeded"], 2);
    assert_eq!(detail["failed"], 0);
    assert_eq!(detail["releasedBytes"], 12);
    assert!(
        detail["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["status"] == "succeeded")
    );
    assert_eq!(quota(&pool, space_id).await, (4, 0));
    for key in &blob_keys {
        assert!(matches!(
            storage.head_object(key).await,
            Err(StorageError::NotFound(_))
        ));
    }
    let remaining_files: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node WHERE kind = 'file' AND id = ANY($1)")
            .bind(vec![file1, file2])
            .fetch_one(&pool)
            .await
            .expect("remaining");
    assert_eq!(remaining_files, 0);

    // Bob cannot create a batch for Alice's trash or inspect her batch.
    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/trash/purge",
            &bob_token,
            Some(json!({
                "entries": [{ "kind": "folder", "nodeId": folder.id }]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/batches/{batch_id}"),
            &bob_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Batch restore the trashed folder subtree.
    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/trash/restore",
            &alice_token,
            Some(json!({
                "entries": [{ "kind": "folder", "nodeId": folder.id }]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let restore_batch = json_body(response).await;
    let restore_id = restore_batch["id"].as_str().unwrap().to_owned();
    drain(&worker).await;
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/batches/{restore_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    let restored = json_body(response).await;
    assert_eq!(restored["status"], "succeeded");
    assert_eq!(restored["kind"], "restore");
    let active_inner: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node WHERE kind = 'file' AND parent_id = $1 AND deleted_at IS NULL",
    )
    .bind(folder.id)
    .fetch_one(&pool)
    .await
    .expect("inner restored");
    assert_eq!(active_inner, 1);

    // Clear all visible trash roots.
    let file3 = upload_file(&pool, &storage, alice, space_id, None, "three.txt", b"xyz").await;
    trash::trash_file(&pool, alice, file3)
        .await
        .expect("trash3");
    let before_clear = trash::list_trash(&pool, alice, TrashSettings::default().retention_days)
        .await
        .expect("trash list");
    assert_eq!(before_clear.len(), 1);
    let response = send(
        &app,
        api_request(Method::DELETE, "/api/v1/trash", &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let clear_batch = json_body(response).await;
    let clear_id = clear_batch["id"].as_str().unwrap().to_owned();
    assert_eq!(clear_batch["kind"], "clear");
    assert_eq!(clear_batch["total"], 1);
    drain(&worker).await;
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/batches/{clear_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(json_body(response).await["status"], "succeeded");
    assert!(
        trash::list_trash(&pool, alice, 30)
            .await
            .expect("empty trash")
            .is_empty()
    );
    assert_eq!(quota(&pool, space_id).await, (4, 0));

    // Empty clear is an idempotent succeeded batch.
    let response = send(
        &app,
        api_request(Method::DELETE, "/api/v1/trash", &alice_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let empty = json_body(response).await;
    assert_eq!(empty["total"], 0);
    assert_eq!(empty["status"], "succeeded");

    // Expired recycle-bin roots are scheduled by sweep, not purged inline.
    let file4 = upload_file(&pool, &storage, alice, space_id, None, "old.txt", b"old").await;
    trash::trash_file(&pool, alice, file4)
        .await
        .expect("trash4");
    sqlx::query(
        "UPDATE node SET deleted_at = now() - interval '60 days' WHERE kind = 'file' AND id = $1",
    )
    .bind(file4)
    .execute(&pool)
    .await
    .expect("age trash");
    let summary = worker.sweep().await.expect("sweep");
    assert_eq!(summary.trash_purge_scheduled, 1);
    let file_still_there: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node WHERE kind = 'file' AND id = $1")
            .bind(file4)
            .fetch_one(&pool)
            .await
            .expect("still present before worker");
    assert_eq!(file_still_there, 1);
    drain(&worker).await;
    let file_gone: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node WHERE kind = 'file' AND id = $1")
            .bind(file4)
            .fetch_one(&pool)
            .await
            .expect("gone after worker");
    assert_eq!(file_gone, 0);
    let _ = trash_batch::create_batch(&pool, alice, "purge", Vec::new(), 30)
        .await
        .expect_err("empty purge batch rejected");
}

#[sqlx::test(migrations = "./migrations")]
async fn folder_purge_detaches_upload_sessions_and_batch_purges(pool: PgPool) {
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
    let alice_token = token_for(&pool, alice, "alice-purge-folder").await;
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
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));
    let worker = worker(&pool, &storage, &["cleanup"]).await;

    // Single purge: folder contains a file whose completed upload_session still
    // references the folder via parent_id (ON DELETE RESTRICT).
    let folder = metadata::create_folder(&pool, alice, space_id, None, "UploadedFolder")
        .await
        .expect("folder");
    let file_id = upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(folder.id),
        "file.txt",
        b"hello",
    )
    .await;
    trash::trash_folder(&pool, alice, folder.id)
        .await
        .expect("trash folder");
    trash::purge_trash(&pool, alice, "folder", folder.id)
        .await
        .expect("purge folder with uploaded file");
    let file_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node WHERE kind = 'file' AND id = $1")
            .bind(file_id)
            .fetch_one(&pool)
            .await
            .expect("file gone");
    assert_eq!(file_left, 0);
    let dangling: i64 =
        sqlx::query_scalar("SELECT count(*) FROM upload_session WHERE parent_id = $1")
            .bind(folder.id)
            .fetch_one(&pool)
            .await
            .expect("sessions detached");
    assert_eq!(dangling, 0);
    assert_eq!(quota(&pool, space_id).await, (0, 0));

    // Batch purge of another folder with an uploaded file.
    let folder2 = metadata::create_folder(&pool, alice, space_id, None, "UploadedFolder2")
        .await
        .expect("folder2");
    upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(folder2.id),
        "file2.txt",
        b"world!",
    )
    .await;
    trash::trash_folder(&pool, alice, folder2.id)
        .await
        .expect("trash folder2");
    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/trash/purge",
            &alice_token,
            Some(json!({
                "entries": [{ "kind": "folder", "nodeId": folder2.id }]
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let batch = json_body(response).await;
    let batch_id = batch["id"].as_str().unwrap().to_owned();
    drain(&worker).await;
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/trash/batches/{batch_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    let detail = json_body(response).await;
    assert_eq!(detail["status"], "succeeded");
    assert_eq!(detail["failed"], 0);
    assert_eq!(detail["releasedBytes"], 6);
    assert_eq!(quota(&pool, space_id).await, (0, 0));
}

#[sqlx::test(migrations = "./migrations")]
async fn failed_copy_job_uses_fresh_counters_to_release_quota_and_staging(pool: PgPool) {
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

    let source = metadata::create_folder(&pool, alice, space_id, None, "Source")
        .await
        .expect("source folder");
    upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(source.id),
        "a-good.txt",
        b"hello",
    )
    .await;
    let bad_blob = Uuid::now_v7();
    let bad_key = format!("blobs/{bad_blob}");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, 5, 'CRC64NVME', 'text/plain', 'committed', $5)",
    )
    .bind(bad_blob)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&bad_key)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("bad blob");
    metadata::create_file(
        &pool,
        alice,
        space_id,
        Some(source.id),
        "z-bad.txt",
        Some("text/plain"),
        5,
        Some(bad_blob),
    )
    .await
    .expect("bad file node");
    assert_eq!(quota(&pool, space_id).await, (5, 0));

    let job = copy_job::create_copy_job(
        &pool,
        alice,
        source.id,
        copy_job::CreateCopyJobInput {
            target_space_id: Some(space_id),
            target_parent_id: None,
            name: Some("Failed Copy".to_owned()),
            conflict_policy: Some("fail".to_owned()),
        },
        100,
        100000,
    )
    .await
    .expect("copy job created");
    assert_eq!(job.total_bytes, 10);
    assert_eq!(quota(&pool, space_id).await, (5, 10));

    copy_job::execute_copy_job(&pool, &storage, job.id)
        .await
        .expect("failed copy job is recorded");

    let (status, copied_files, copied_bytes, reserved_bytes, staging_node_id): (
        String,
        i64,
        i64,
        i64,
        Option<Uuid>,
    ) = sqlx::query_as(
        "SELECT status, copied_files, copied_bytes, quota_reserved_bytes, staging_node_id \
         FROM copy_job WHERE id = $1",
    )
    .bind(job.id)
    .fetch_one(&pool)
    .await
    .expect("job row");
    assert_eq!(status, "failed");
    assert_eq!(copied_files, 0);
    assert_eq!(copied_bytes, 0);
    assert_eq!(reserved_bytes, 0);
    assert!(staging_node_id.is_none());
    // The stale snapshot bug left used_bytes inflated by the already-copied
    // first file; the fresh cleanup restores the pre-job baseline exactly.
    assert_eq!(quota(&pool, space_id).await, (5, 0));
    let staging_nodes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node WHERE kind = 'folder' AND staging_job_id = $1",
    )
    .bind(job.id)
    .fetch_one(&pool)
    .await
    .expect("staging folders");
    assert_eq!(staging_nodes, 0);
    let release_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(delta_bytes), 0)::bigint FROM quota_ledger \
         WHERE tenant_id = $1 AND space_id = $2 AND upload_session_id IS NULL \
           AND kind = 'release'",
    )
    .bind(admin.tenant_id)
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .expect("release sum");
    assert_eq!(release_sum, -10);
    let release_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM quota_ledger \
         WHERE tenant_id = $1 AND space_id = $2 AND upload_session_id IS NULL \
           AND kind = 'release'",
    )
    .bind(admin.tenant_id)
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .expect("release rows");
    assert_eq!(release_rows, 2);

    let source_key: String = sqlx::query_scalar("SELECT object_key FROM blob WHERE id = $1")
        .bind(bad_blob)
        .fetch_one(&pool)
        .await
        .expect("bad key");
    assert_eq!(source_key, bad_key);
    let good_key: String = sqlx::query_scalar(
        "SELECT b.object_key FROM blob b JOIN node n ON n.blob_id = b.id \
         WHERE n.kind = 'file' AND n.parent_id = $1 AND n.name = 'a-good.txt'",
    )
    .bind(source.id)
    .fetch_one(&pool)
    .await
    .expect("good key");
    storage.delete_object(&good_key).await.expect("cleanup");
}

#[sqlx::test(migrations = "./migrations")]
async fn cancelled_copy_job_cleans_partial_progress_with_fresh_counters(pool: PgPool) {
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
    let source = metadata::create_folder(&pool, alice, space_id, None, "Source")
        .await
        .expect("source folder");
    upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(source.id),
        "a.txt",
        b"hello",
    )
    .await;
    upload_file(
        &pool,
        &storage,
        alice,
        space_id,
        Some(source.id),
        "b.txt",
        b"world",
    )
    .await;
    assert_eq!(quota(&pool, space_id).await, (10, 0));

    let job = copy_job::create_copy_job(
        &pool,
        alice,
        source.id,
        copy_job::CreateCopyJobInput {
            target_space_id: Some(space_id),
            target_parent_id: None,
            name: Some("Cancelled Partial".to_owned()),
            conflict_policy: Some("fail".to_owned()),
        },
        100,
        100000,
    )
    .await
    .expect("copy job");
    assert_eq!(quota(&pool, space_id).await, (10, 10));

    let staging_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO node (id, tenant_id, space_id, parent_id, kind, name, created_by) \
         VALUES ($1, $2, $3, NULL, 'folder', '.__partial_cancel', $4)",
    )
    .bind(staging_id)
    .bind(admin.tenant_id)
    .bind(space_id)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("staging folder");
    let copied_blob = Uuid::now_v7();
    let copied_key = format!("blobs/{copied_blob}");
    storage
        .put_object(&copied_key, bytes::Bytes::from_static(b"hello"))
        .await
        .expect("copied object");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, 5, 'CRC64NVME', 'text/plain', 'committed', $5)",
    )
    .bind(copied_blob)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&copied_key)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("copied blob");
    metadata::create_file(
        &pool,
        alice,
        space_id,
        Some(staging_id),
        "a.txt",
        Some("text/plain"),
        5,
        Some(copied_blob),
    )
    .await
    .expect("copied node");

    // Simulate a cancelled job after one file was settled and counters moved.
    sqlx::query(
        "UPDATE space_quota \
         SET used_bytes = used_bytes + 5, reserved_bytes = reserved_bytes - 5, updated_at = now() \
         WHERE space_id = $1",
    )
    .bind(space_id)
    .execute(&pool)
    .await
    .expect("settle partial");
    sqlx::query(
        "UPDATE copy_job \
         SET status = 'cancelled', staging_node_id = $2, copied_files = 1, \
             copied_bytes = 5, quota_reserved_bytes = 5, updated_at = now() \
         WHERE id = $1",
    )
    .bind(job.id)
    .bind(staging_id)
    .execute(&pool)
    .await
    .expect("partial cancelled row");
    assert_eq!(quota(&pool, space_id).await, (15, 5));

    copy_job::execute_copy_job(&pool, &storage, job.id)
        .await
        .expect("cancelled cleanup");
    let (status, copied_files, copied_bytes, reserved, staging_node_id, finished_at): (
        String,
        i64,
        i64,
        i64,
        Option<Uuid>,
        Option<chrono::DateTime<chrono::Utc>>,
    ) = sqlx::query_as(
        "SELECT status, copied_files, copied_bytes, quota_reserved_bytes, staging_node_id, \
                finished_at FROM copy_job WHERE id = $1",
    )
    .bind(job.id)
    .fetch_one(&pool)
    .await
    .expect("job row");
    assert_eq!(status, "cancelled");
    assert_eq!(copied_files, 0);
    assert_eq!(copied_bytes, 0);
    assert_eq!(reserved, 0);
    assert!(staging_node_id.is_none());
    assert!(finished_at.is_some());
    assert_eq!(quota(&pool, space_id).await, (10, 0));
    let staging_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM node WHERE id = $1)")
            .bind(staging_id)
            .fetch_one(&pool)
            .await
            .expect("staging exists");
    assert!(!staging_exists);
    assert!(matches!(
        storage.head_object(&copied_key).await,
        Err(StorageError::NotFound(_))
    ));

    let source_keys: Vec<String> = sqlx::query_scalar(
        "SELECT b.object_key FROM blob b JOIN node n ON n.blob_id = b.id \
         WHERE n.parent_id = $1 AND n.kind = 'file'",
    )
    .bind(source.id)
    .fetch_all(&pool)
    .await
    .expect("source keys");
    for key in source_keys {
        let _ = storage.delete_object(&key).await;
    }
}
