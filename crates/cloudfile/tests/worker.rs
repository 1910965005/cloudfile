use std::time::Duration;

use cloudfile::{
    identity::bootstrap_local_admin,
    metadata, quota,
    spaces::ensure_personal_space,
    task::{NewTask, Task, TaskStatus, enqueue},
    upload::{self, CreateUpload, UploadSettings},
    worker::{TaskOutcome, Worker, WorkerConfig},
};
use cloudfile_storage::{S3Config, S3Storage, StorageError};
use serde_json::{Value, json};
use sqlx::PgPool;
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

fn storage_from_env() -> S3Storage {
    S3Storage::new(S3Config::from_env().expect("S3 env is configured"))
}

fn cleanup_worker(pool: &PgPool, storage: &S3Storage) -> Worker {
    Worker::new(
        pool.clone(),
        storage.clone(),
        WorkerConfig {
            worker_id: "test-worker".to_owned(),
            queues: vec!["cleanup".to_owned()],
            lease: Duration::from_secs(60),
            retry_base_delay: Duration::ZERO,
            retry_max_delay: Duration::ZERO,
            sweep_batch: 100,
            webhook_allow_private_networks: false,
        },
    )
}

async fn fetch_task(pool: &PgPool, id: Uuid) -> Task {
    sqlx::query_as::<_, Task>(
        "SELECT id, kind, queue, payload, reference_type, reference_id, priority, status, \
                idempotency_key, attempts, max_attempts, available_at, leased_by, \
                lease_expires_at, last_error, created_at, updated_at, completed_at \
         FROM task WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .expect("task exists")
}

#[sqlx::test(migrations = "./migrations")]
async fn worker_sweeps_expired_upload_and_cleans_multipart(pool: PgPool) {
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
    let space_id = personal_space(&pool, alice).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");

    let session = upload::create_upload(
        &pool,
        &storage,
        alice,
        CreateUpload {
            space_id,
            parent_id: None,
            name: "stale.bin".to_owned(),
            content_type: Some("application/octet-stream".to_owned()),
            size_bytes: 17 * MIB,
            preferred_mode: None,
            allow_fallback: false,
            target_file_id: None,
        },
        UploadSettings {
            single_threshold_bytes: 5 * MIB,
            ..UploadSettings::default()
        },
    )
    .await
    .expect("multipart upload session created");
    assert_eq!(session.strategy, "multipart");
    let multipart_upload_id = session
        .multipart_upload_id
        .clone()
        .expect("multipart upload ID");
    sqlx::query(
        "UPDATE upload_session SET idle_expires_at = now() - interval '1 minute' WHERE id = $1",
    )
    .bind(session.id)
    .execute(&pool)
    .await
    .expect("session made stale");

    let worker = cleanup_worker(&pool, &storage);
    let summary = worker.sweep().await.expect("sweep succeeds");
    assert_eq!(summary.expired_uploads, 1);
    assert_eq!(summary.quota_drifts, 0);

    let (status, last_error): (String, Option<String>) =
        sqlx::query_as("SELECT status, last_error FROM upload_session WHERE id = $1")
            .bind(session.id)
            .fetch_one(&pool)
            .await
            .expect("session row");
    assert_eq!(status, "expired");
    assert!(last_error.is_some());
    let blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(session.blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob row");
    assert_eq!(blob_status, "deleted");
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(space_id)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((reserved, used), (0, 0));

    let task: Task = sqlx::query_as(
        "SELECT id, kind, queue, payload, reference_type, reference_id, priority, status, \
                idempotency_key, attempts, max_attempts, available_at, leased_by, \
                lease_expires_at, last_error, created_at, updated_at, completed_at \
         FROM task WHERE kind = 'upload.cleanup' AND reference_id = $1",
    )
    .bind(session.id)
    .fetch_one(&pool)
    .await
    .expect("cleanup task enqueued");
    assert_eq!(task.status, TaskStatus::Available);
    assert_eq!(
        task.payload["multipartUploadId"].as_str(),
        Some(multipart_upload_id.as_str())
    );

    let processed = worker.run_until_idle().await.expect("worker drains queue");
    assert!(processed >= 1);
    let completed = fetch_task(&pool, task.id).await;
    assert_eq!(completed.status, TaskStatus::Completed);
    assert!(
        storage
            .list_parts(&session.object_key, &multipart_upload_id)
            .await
            .is_err(),
        "multipart upload is aborted"
    );
    assert!(matches!(
        storage.head_object(&session.object_key).await,
        Err(StorageError::NotFound(_))
    ));
    let expired_audit: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log \
         WHERE action = 'upload.expired' AND target_id = $1",
    )
    .bind(session.id)
    .fetch_one(&pool)
    .await
    .expect("expired audit count");
    assert_eq!(expired_audit, 1);
    let release_entries: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM quota_ledger WHERE upload_session_id = $1 AND kind = 'release'",
    )
    .bind(session.id)
    .fetch_one(&pool)
    .await
    .expect("release ledger count");
    assert_eq!(release_entries, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn cleanup_task_deletes_object_and_is_idempotent(pool: PgPool) {
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let run = Uuid::now_v7();
    let key = format!("cleanup-test/{run}/object.bin");
    storage
        .put_object(&key, bytes::Bytes::from_static(b"orphan"))
        .await
        .expect("object stored");
    let payload = json!({
        "bucket": storage.bucket(),
        "objectKey": key,
        "multipartUploadId": null,
        "reason": "test",
    });
    let first = enqueue(
        &pool,
        NewTask::new("upload.cleanup", payload.clone())
            .queue("cleanup")
            .idempotency_key(format!("test.cleanup.{run}.one")),
    )
    .await
    .expect("enqueue")
    .expect("task inserted");
    let second = enqueue(
        &pool,
        NewTask::new("upload.cleanup", payload)
            .queue("cleanup")
            .idempotency_key(format!("test.cleanup.{run}.two")),
    )
    .await
    .expect("enqueue")
    .expect("task inserted");

    let worker = cleanup_worker(&pool, &storage);
    assert!(matches!(
        worker.process_one().await.expect("process first"),
        TaskOutcome::Completed { task_id, .. } if task_id == first.id
    ));
    assert_eq!(
        fetch_task(&pool, first.id).await.status,
        TaskStatus::Completed
    );
    assert!(matches!(
        storage.head_object(&key).await,
        Err(StorageError::NotFound(_))
    ));

    assert!(matches!(
        worker.process_one().await.expect("process second"),
        TaskOutcome::Completed { task_id, .. } if task_id == second.id
    ));
    assert_eq!(
        fetch_task(&pool, second.id).await.status,
        TaskStatus::Completed
    );
    assert!(matches!(
        worker.process_one().await.expect("idle"),
        TaskOutcome::Idle
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn failed_task_backs_off_then_dead_letters(pool: PgPool) {
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let task = enqueue(
        &pool,
        NewTask::new("unsupported.test", json!({}))
            .queue("cleanup")
            .max_attempts(2)
            .idempotency_key(format!("unsupported.{}", Uuid::now_v7())),
    )
    .await
    .expect("enqueue")
    .expect("task inserted");
    let worker = cleanup_worker(&pool, &storage);

    assert_eq!(
        worker.process_one().await.expect("first failure"),
        TaskOutcome::Failed {
            task_id: task.id,
            kind: "unsupported.test".to_owned(),
            attempts: 1,
            dead: false,
        }
    );
    let retried = fetch_task(&pool, task.id).await;
    assert_eq!(retried.status, TaskStatus::Available);
    assert_eq!(retried.attempts, 1);
    assert!(
        retried
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("unsupported task kind"))
    );

    assert_eq!(
        worker.process_one().await.expect("second failure"),
        TaskOutcome::Failed {
            task_id: task.id,
            kind: "unsupported.test".to_owned(),
            attempts: 2,
            dead: true,
        }
    );
    let dead = fetch_task(&pool, task.id).await;
    assert_eq!(dead.status, TaskStatus::Dead);
    assert_eq!(dead.attempts, 2);
    assert!(dead.completed_at.is_some());
    let dead_tasks = worker
        .queue()
        .dead_tasks(10)
        .await
        .expect("dead tasks load");
    assert!(dead_tasks.iter().any(|found| found.id == task.id));
    assert!(matches!(
        worker.process_one().await.expect("idle"),
        TaskOutcome::Idle
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn deleting_file_releases_quota_and_worker_cleans_blob(pool: PgPool) {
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
    let space_id = personal_space(&pool, alice).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");
    let blob_id = Uuid::now_v7();
    let key = format!("blobs/{blob_id}");
    storage
        .put_object(&key, bytes::Bytes::from_static(b"hello"))
        .await
        .expect("object stored");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, 5, 'CRC64NVME', 'text/plain', 'committed', $5)",
    )
    .bind(blob_id)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&key)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("blob row inserted");
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes, used_bytes) \
         VALUES ($1, $2, 1024, 5)",
    )
    .bind(space_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .expect("quota row inserted");
    let file = metadata::create_file(
        &pool,
        alice,
        space_id,
        None,
        "delete.txt",
        Some("text/plain"),
        5,
        Some(blob_id),
    )
    .await
    .expect("file metadata created");

    metadata::delete_file(&pool, alice, file.id)
        .await
        .expect("file deleted");

    let (used, reserved): (i64, i64) =
        sqlx::query_as("SELECT used_bytes, reserved_bytes FROM space_quota WHERE space_id = $1")
            .bind(space_id)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((used, reserved), (0, 0));
    let ledger: Vec<(String, i64, Option<Uuid>)> = sqlx::query_as(
        "SELECT kind, delta_bytes, upload_session_id FROM quota_ledger \
         WHERE space_id = $1 ORDER BY created_at",
    )
    .bind(space_id)
    .fetch_all(&pool)
    .await
    .expect("ledger rows");
    assert_eq!(ledger, vec![("release".to_owned(), -5, None)]);
    let blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob row");
    assert_eq!(blob_status, "deleted");
    let deleted_at: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT deleted_at FROM node WHERE kind = 'file' AND id = $1")
            .bind(file.id)
            .fetch_one(&pool)
            .await
            .expect("file row");
    assert!(deleted_at.is_some());

    let task: Task = sqlx::query_as(
        "SELECT id, kind, queue, payload, reference_type, reference_id, priority, status, \
                idempotency_key, attempts, max_attempts, available_at, leased_by, \
                lease_expires_at, last_error, created_at, updated_at, completed_at \
         FROM task WHERE kind = 'file.cleanup' AND reference_id = $1",
    )
    .bind(blob_id)
    .fetch_one(&pool)
    .await
    .expect("file cleanup task");
    assert_eq!(task.status, TaskStatus::Available);
    assert_eq!(task.payload["objectKey"], key);

    let worker = cleanup_worker(&pool, &storage);
    assert!(worker.run_until_idle().await.expect("worker runs") >= 1);
    assert_eq!(
        fetch_task(&pool, task.id).await.status,
        TaskStatus::Completed
    );
    assert!(matches!(
        storage.head_object(&key).await,
        Err(StorageError::NotFound(_))
    ));
}

#[sqlx::test(migrations = "./migrations")]
async fn quota_reconciliation_repairs_drift_and_audits(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let space_id = personal_space(&pool, admin.id).await;
    sqlx::query(
        "INSERT INTO space_quota (space_id, tenant_id, quota_bytes, used_bytes, reserved_bytes) \
         VALUES ($1, $2, 10000, 777, 555)",
    )
    .bind(space_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .expect("drifted quota row inserted");

    let drifts = quota::reconcile_quotas(&pool)
        .await
        .expect("reconciliation runs");
    assert_eq!(drifts.len(), 1);
    assert_eq!(drifts[0].space_id, space_id);
    assert_eq!(drifts[0].previous_used_bytes, 777);
    assert_eq!(drifts[0].actual_used_bytes, 0);
    assert_eq!(drifts[0].previous_reserved_bytes, 555);
    assert_eq!(drifts[0].actual_reserved_bytes, 0);
    let (used, reserved): (i64, i64) =
        sqlx::query_as("SELECT used_bytes, reserved_bytes FROM space_quota WHERE space_id = $1")
            .bind(space_id)
            .fetch_one(&pool)
            .await
            .expect("quota row");
    assert_eq!((used, reserved), (0, 0));
    let audit: (Value,) = sqlx::query_as(
        "SELECT metadata FROM audit_log \
         WHERE action = 'quota.reconciled' AND target_id = $1",
    )
    .bind(space_id)
    .fetch_one(&pool)
    .await
    .expect("reconciliation audit");
    assert_eq!(audit.0["previousUsedBytes"], 777);
    assert_eq!(audit.0["actualUsedBytes"], 0);
    assert!(
        quota::reconcile_quotas(&pool)
            .await
            .expect("second reconciliation runs")
            .is_empty()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn worker_recovers_stale_preparing_multipart_and_aborts_orphan(pool: PgPool) {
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
    let space_id = personal_space(&pool, alice).await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");

    let session = upload::create_upload(
        &pool,
        &storage,
        alice,
        CreateUpload {
            space_id,
            parent_id: None,
            name: "orphan.bin".to_owned(),
            content_type: Some("application/octet-stream".to_owned()),
            size_bytes: 17 * MIB,
            preferred_mode: None,
            allow_fallback: false,
            target_file_id: None,
        },
        UploadSettings {
            single_threshold_bytes: 5 * MIB,
            ..UploadSettings::default()
        },
    )
    .await
    .expect("multipart session");
    let original_multipart = session
        .multipart_upload_id
        .clone()
        .expect("multipart upload id");
    // Simulate a crash after S3 CreateMultipartUpload succeeded but before the
    // database recorded the upload ID. The original upload is replaced by an
    // untracked orphan on the same object key.
    storage
        .abort_multipart_upload(&session.object_key, &original_multipart)
        .await
        .expect("abort original multipart");
    let orphan = storage
        .create_multipart_upload(&session.object_key)
        .await
        .expect("orphan multipart created");
    assert_eq!(
        storage
            .list_multipart_uploads_for_key(&session.object_key)
            .await
            .expect("list orphan multipart"),
        vec![orphan.clone()]
    );
    sqlx::query(
        "UPDATE upload_session \
         SET status = 'preparing', multipart_upload_id = NULL, control_token = $2, \
             control_started_at = now() - interval '1 hour', \
             control_lease_expires_at = now() - interval '1 minute' \
         WHERE id = $1",
    )
    .bind(session.id)
    .bind(Uuid::now_v7())
    .execute(&pool)
    .await
    .expect("prepare stale row");

    let worker = cleanup_worker(&pool, &storage);
    let summary = worker.sweep().await.expect("sweep succeeds");
    assert_eq!(summary.expired_uploads, 0);

    let (status, token, lease, multipart_id): (
        String,
        Option<Uuid>,
        Option<chrono::DateTime<chrono::Utc>>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT status, control_token, control_lease_expires_at, multipart_upload_id \
         FROM upload_session WHERE id = $1",
    )
    .bind(session.id)
    .fetch_one(&pool)
    .await
    .expect("session row");
    assert_eq!(status, "failed");
    assert!(token.is_none());
    assert!(lease.is_none());
    assert!(multipart_id.is_none());
    let blob_status: String = sqlx::query_scalar("SELECT status FROM blob WHERE id = $1")
        .bind(session.blob_id)
        .fetch_one(&pool)
        .await
        .expect("blob row");
    assert_eq!(blob_status, "deleted");
    let (reserved, used): (i64, i64) =
        sqlx::query_as("SELECT reserved_bytes, used_bytes FROM space_quota WHERE space_id = $1")
            .bind(space_id)
            .fetch_one(&pool)
            .await
            .expect("quota");
    assert_eq!((reserved, used), (0, 0));
    let releases: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM quota_ledger WHERE upload_session_id = $1 AND kind = 'release'",
    )
    .bind(session.id)
    .fetch_one(&pool)
    .await
    .expect("release ledger");
    assert_eq!(releases, 1);
    assert!(
        storage
            .list_multipart_uploads_for_key(&session.object_key)
            .await
            .expect("orphan list")
            .is_empty(),
        "orphan multipart upload is aborted"
    );
    assert!(matches!(
        storage.head_object(&session.object_key).await,
        Err(StorageError::NotFound(_))
    ));
}
