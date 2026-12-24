use std::io::Cursor;
use std::time::Duration;

use cloudfile::{
    identity::bootstrap_local_admin,
    metadata,
    preview::{self, PreviewVariant},
    spaces::ensure_personal_space,
};
use cloudfile_preview::{PreviewWorker, PreviewWorkerConfig};
use cloudfile_storage::{S3Config, S3Storage, StorageError};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use sqlx::PgPool;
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

fn storage_from_env() -> S3Storage {
    S3Storage::new(S3Config::from_env().expect("S3 env is configured"))
}

fn worker(pool: &PgPool, storage: &S3Storage) -> PreviewWorker {
    PreviewWorker::new(
        pool.clone(),
        storage.clone(),
        PreviewWorkerConfig {
            worker_id: "test-preview-worker".to_owned(),
            lease: Duration::from_secs(60),
            retry_base_delay: Duration::ZERO,
            retry_max_delay: Duration::ZERO,
        },
    )
}

fn png_fixture(width: u32, height: u32) -> Vec<u8> {
    let mut image = RgbImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        *pixel = Rgb([
            ((x * 255) / width.max(1)) as u8,
            ((y * 255) / height.max(1)) as u8,
            80,
        ]);
    }
    let mut bytes = Vec::new();
    DynamicImage::ImageRgb8(image)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("png encodes");
    bytes
}

#[sqlx::test(migrations = "../cloudfile/migrations")]
async fn preview_worker_generates_webp_variants_idempotently_and_cleans_up(pool: PgPool) {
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

    let source = png_fixture(512, 256);
    let blob_id = Uuid::now_v7();
    let source_key = format!("blobs/{blob_id}");
    storage
        .put_object(&source_key, bytes::Bytes::from(source.clone()))
        .await
        .expect("source object stored");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, $5, 'CRC64NVME', 'image/png', 'committed', $6)",
    )
    .bind(blob_id)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&source_key)
    .bind(source.len() as i64)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("blob inserted");
    let file = metadata::create_file(
        &pool,
        alice,
        space_id,
        None,
        "photo.png",
        Some("image/png"),
        source.len() as i64,
        Some(blob_id),
    )
    .await
    .expect("file created");

    let (_, sm_asset) =
        preview::get_preview_for_file(&pool, alice, file.id, PreviewVariant::Sm, false)
            .await
            .expect("sm asset enqueued");
    assert_eq!(sm_asset.status, "pending");
    let preview_worker = worker(&pool, &storage);
    assert_eq!(
        preview_worker.run_until_idle().await.expect("worker runs"),
        1
    );

    let sm: (
        String,
        Option<String>,
        Option<i32>,
        Option<i32>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT status, content_type, width, height, storage_key \
             FROM preview_asset WHERE id = $1",
    )
    .bind(sm_asset.id)
    .fetch_one(&pool)
    .await
    .expect("sm asset row");
    assert_eq!(sm.0, "ready");
    assert_eq!(sm.1.as_deref(), Some("image/webp"));
    assert_eq!((sm.2, sm.3), (Some(256), Some(128)));
    let sm_key = sm.4.expect("sm storage key");
    assert_eq!(
        sm_key,
        preview::preview_object_key(blob_id, PreviewVariant::Sm, "webp")
    );
    let sm_bytes = storage
        .get_object(&sm_key)
        .await
        .expect("sm preview stored");
    assert_eq!(
        image::guess_format(&sm_bytes).expect("format"),
        ImageFormat::WebP
    );
    let decoded = image::load_from_memory(&sm_bytes).expect("sm decodes");
    assert_eq!((decoded.width(), decoded.height()), (256, 128));
    let sm_checksum: Option<String> =
        sqlx::query_scalar("SELECT checksum_value FROM preview_asset WHERE id = $1")
            .bind(sm_asset.id)
            .fetch_one(&pool)
            .await
            .expect("sm checksum");
    assert!(sm_checksum.is_some());

    // Already-ready variant does not enqueue duplicate work.
    let (_, ready) =
        preview::get_preview_for_file(&pool, alice, file.id, PreviewVariant::Sm, false)
            .await
            .expect("ready asset returned");
    assert_eq!(ready.status, "ready");
    assert!(matches!(
        preview_worker.process_one().await.expect("idle"),
        cloudfile_preview::TaskOutcome::Idle
    ));

    // md is generated on demand and never upscaled beyond source dimensions.
    let (_, md_asset) =
        preview::get_preview_for_file(&pool, alice, file.id, PreviewVariant::Md, false)
            .await
            .expect("md asset enqueued");
    assert_eq!(md_asset.status, "pending");
    assert_eq!(preview_worker.run_until_idle().await.expect("md runs"), 1);
    let md: (String, Option<i32>, Option<i32>, String) = sqlx::query_as(
        "SELECT status, width, height, storage_key FROM preview_asset WHERE id = $1",
    )
    .bind(md_asset.id)
    .fetch_one(&pool)
    .await
    .expect("md asset row");
    assert_eq!(md.0, "ready");
    assert_eq!((md.1, md.2), (Some(512), Some(256)));
    assert!(storage.head_object(&md.3).await.is_ok());

    // Deleting the file queues preview.cleanup; preview worker removes both
    // variants and their index rows.
    metadata::delete_file(&pool, alice, file.id)
        .await
        .expect("file deleted");
    let stale_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_asset WHERE source_blob_id = $1 AND status = 'stale'",
    )
    .bind(blob_id)
    .fetch_one(&pool)
    .await
    .expect("stale count");
    assert_eq!(stale_count, 2);
    assert_eq!(
        preview_worker.run_until_idle().await.expect("cleanup runs"),
        1
    );
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM preview_asset WHERE source_blob_id = $1")
            .bind(blob_id)
            .fetch_one(&pool)
            .await
            .expect("preview row count");
    assert_eq!(remaining, 0);
    for key in [&sm_key, &md.3] {
        assert!(matches!(
            storage.head_object(key).await,
            Err(StorageError::NotFound(_))
        ));
    }
    let _ = storage.delete_object(&source_key).await;
}

#[sqlx::test(migrations = "../cloudfile/migrations")]
async fn invalid_image_marks_preview_failed_and_returns_retryable_error(pool: PgPool) {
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
    let source_key = format!("blobs/{blob_id}");
    storage
        .put_object(&source_key, bytes::Bytes::from_static(b"not an image"))
        .await
        .expect("source object stored");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, 12, 'CRC64NVME', 'image/png', 'committed', $5)",
    )
    .bind(blob_id)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&source_key)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("blob inserted");
    let file = metadata::create_file(
        &pool,
        alice,
        space_id,
        None,
        "broken.png",
        Some("image/png"),
        12,
        Some(blob_id),
    )
    .await
    .expect("file created");
    let (_, asset) =
        preview::get_preview_for_file(&pool, alice, file.id, PreviewVariant::Sm, false)
            .await
            .expect("task enqueued");

    let preview_worker = worker(&pool, &storage);
    let outcome = preview_worker.process_one().await.expect("process one");
    assert!(matches!(
        outcome,
        cloudfile_preview::TaskOutcome::Failed {
            attempts: 1,
            dead: false,
            ..
        }
    ));
    let (status, error, revision): (String, Option<String>, i32) =
        sqlx::query_as("SELECT status, error, revision FROM preview_asset WHERE id = $1")
            .bind(asset.id)
            .fetch_one(&pool)
            .await
            .expect("asset row");
    assert_eq!(status, "failed");
    assert!(error.is_some_and(|message| message.contains("image")));
    assert_eq!(revision, 0);
    let task_status: String = sqlx::query_scalar(
        "SELECT status FROM task WHERE kind = 'preview.generate' AND reference_id = $1",
    )
    .bind(asset.id)
    .fetch_one(&pool)
    .await
    .expect("preview task row");
    assert_eq!(task_status, "available");

    // Explicit retry resets failed preview and creates a new revision task key.
    let (_, retried) =
        preview::get_preview_for_file(&pool, alice, file.id, PreviewVariant::Sm, true)
            .await
            .expect("retry enqueued");
    assert_eq!(retried.status, "pending");
    assert_eq!(retried.revision, 1);
    let task_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task WHERE kind = 'preview.generate' AND reference_id = $1",
    )
    .bind(asset.id)
    .fetch_one(&pool)
    .await
    .expect("preview task count");
    assert_eq!(task_count, 2);
    let _ = storage.delete_object(&source_key).await;
}
