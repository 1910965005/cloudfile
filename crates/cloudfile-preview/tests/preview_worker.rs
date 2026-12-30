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
use image::{DynamicImage, GenericImageView, ImageFormat, Rgb, RgbImage};
use sqlx::PgPool;
use uuid::Uuid;

type PackAssetRow = (
    Uuid,
    Option<String>,
    Option<Uuid>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
);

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
            pack_settings: preview::PreviewPackSettings::default(),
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

#[sqlx::test(migrations = "../cloudfile/migrations")]
async fn preview_pack_seals_ranges_reads_and_garbage_collects(pool: PgPool) {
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

    let mut files = Vec::new();
    let mut source_keys = Vec::new();
    for (name, width, height) in [("first.png", 512, 256), ("second.png", 300, 200)] {
        let source = png_fixture(width, height);
        let blob_id = Uuid::now_v7();
        let source_key = format!("blobs/{blob_id}");
        storage
            .put_object(&source_key, bytes::Bytes::from(source.clone()))
            .await
            .expect("source object stored");
        source_keys.push(source_key.clone());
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
            name,
            Some("image/png"),
            source.len() as i64,
            Some(blob_id),
        )
        .await
        .expect("file created");
        preview::get_preview_for_file(&pool, alice, file.id, PreviewVariant::Sm, false)
            .await
            .expect("sm asset enqueued");
        files.push(file);
    }

    let pack_worker = PreviewWorker::new(
        pool.clone(),
        storage.clone(),
        PreviewWorkerConfig {
            worker_id: "pack-test-worker".to_owned(),
            lease: Duration::from_secs(60),
            retry_base_delay: Duration::ZERO,
            retry_max_delay: Duration::ZERO,
            pack_settings: preview::PreviewPackSettings {
                min_assets: 2,
                max_assets: 8,
                max_bytes: 1024 * 1024,
            },
        },
    );

    // Two image generations plus the automatically enqueued pack seal task.
    assert_eq!(pack_worker.run_until_idle().await.expect("worker runs"), 3);

    let pack: (Uuid, String, String, String, i64, Option<String>) = sqlx::query_as(
        "SELECT id, bucket, object_key, status, size_bytes, checksum_value \
         FROM preview_pack LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("pack row exists");
    assert_eq!(pack.3, "sealed");
    assert_eq!(pack.1, storage.bucket());
    assert!(pack.2.ends_with(".pack"));
    assert!(pack.4 > 0);
    assert!(pack.5.is_some());

    let assets: Vec<PackAssetRow> = sqlx::query_as(
        "SELECT id, storage_key, pack_id, pack_offset, pack_length, byte_length \
             FROM preview_asset ORDER BY pack_offset",
    )
    .fetch_all(&pool)
    .await
    .expect("assets");
    assert_eq!(assets.len(), 2);
    assert!(assets.iter().all(|asset| asset.1.is_none()));
    assert!(assets.iter().all(|asset| asset.2 == Some(pack.0)));
    assert_eq!(assets[0].3, Some(0));
    let first_length = assets[0].4.expect("first pack length");
    assert_eq!(assets[0].5, Some(first_length));
    assert_eq!(assets[1].3, Some(first_length));
    assert_eq!(
        assets[0].4.expect("first length") + assets[1].4.expect("second length"),
        pack.4
    );

    let first_preview = preview::preview_bytes(
        &pool,
        &storage,
        None,
        alice,
        files[0].id,
        PreviewVariant::Sm,
    )
    .await
    .expect("first packed preview readable");
    let second_preview = preview::preview_bytes(
        &pool,
        &storage,
        None,
        alice,
        files[1].id,
        PreviewVariant::Sm,
    )
    .await
    .expect("second packed preview readable");
    assert_eq!(
        image::guess_format(&first_preview.bytes).expect("format"),
        ImageFormat::WebP
    );
    assert_eq!(
        image::guess_format(&second_preview.bytes).expect("format"),
        ImageFormat::WebP
    );
    assert_ne!(first_preview.bytes, second_preview.bytes);
    let first_dims = image::load_from_memory(&first_preview.bytes)
        .expect("first decodes")
        .dimensions();
    let second_dims = image::load_from_memory(&second_preview.bytes)
        .expect("second decodes")
        .dimensions();
    assert_eq!(first_dims, (256, 128));
    assert_eq!(second_dims, (256, 171));

    for (_, storage_key, _, _, _, _) in &assets {
        assert!(storage_key.is_none());
    }
    let single_key = preview::preview_object_key(
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM preview_asset LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("asset id"),
        PreviewVariant::Sm,
        "webp",
    );
    assert!(matches!(
        storage.head_object(&single_key).await,
        Err(StorageError::NotFound(_))
    ));

    // Deleting the files removes both packed assets and garbage-collects the
    // now-empty pack row and object.
    for file in &files {
        metadata::delete_file(&pool, alice, file.id)
            .await
            .expect("file deleted");
    }
    assert_eq!(pack_worker.run_until_idle().await.expect("cleanup runs"), 2);
    let remaining_assets: i64 = sqlx::query_scalar("SELECT count(*) FROM preview_asset")
        .fetch_one(&pool)
        .await
        .expect("asset count");
    let remaining_packs: i64 = sqlx::query_scalar("SELECT count(*) FROM preview_pack")
        .fetch_one(&pool)
        .await
        .expect("pack count");
    assert_eq!(remaining_assets, 0);
    assert_eq!(remaining_packs, 0);
    assert!(matches!(
        storage.head_object(&pack.2).await,
        Err(StorageError::NotFound(_))
    ));
    for key in source_keys {
        let _ = storage.delete_object(&key).await;
    }
}

#[sqlx::test(migrations = "../cloudfile/migrations")]
async fn preview_pack_recovers_expired_claims_and_releases_failed_claims(pool: PgPool) {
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
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket exists");

    let blob_id = Uuid::now_v7();
    let source_key = format!("blobs/{blob_id}");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, 12, 'CRC64NVME', 'image/webp', 'committed', $5)",
    )
    .bind(blob_id)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&source_key)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("blob row");
    let asset_id = Uuid::now_v7();
    let single_key = format!("previews/{asset_id}/sm.webp");
    storage
        .put_object(&single_key, bytes::Bytes::from_static(b"ready-bytes"))
        .await
        .expect("preview object");
    sqlx::query(
        "INSERT INTO preview_asset \
         (id, tenant_id, source_blob_id, variant, spec_version, generator_version, \
          status, content_type, width, height, byte_length, storage_bucket, storage_key, \
          generated_at) \
         VALUES ($1, $2, $3, 'sm', 1, 1, 'ready', 'image/webp', 1, 1, 11, $4, $5, now())",
    )
    .bind(asset_id)
    .bind(admin.tenant_id)
    .bind(blob_id)
    .bind(storage.bucket())
    .bind(&single_key)
    .execute(&pool)
    .await
    .expect("asset row");

    // Simulate a crashed pack worker: an open pack row and asset claim whose
    // lease expired, plus an uploaded but uncommitted pack object.
    let stale_pack_id = Uuid::now_v7();
    let stale_key = format!("previews/packs/{}/{stale_pack_id}.pack", admin.tenant_id);
    storage
        .put_object(&stale_key, bytes::Bytes::from_static(b"partial-pack"))
        .await
        .expect("orphan pack object");
    let stale_token = Uuid::now_v7();
    sqlx::query(
        "UPDATE preview_asset SET pack_claim_token = $2, \
             pack_claim_lease_expires_at = now() - interval '1 minute' \
         WHERE id = $1",
    )
    .bind(asset_id)
    .bind(stale_token)
    .execute(&pool)
    .await
    .expect("expired asset claim");
    sqlx::query(
        "INSERT INTO preview_pack \
         (id, tenant_id, bucket, object_key, status, size_bytes, claim_token, \
          claim_lease_expires_at) \
         VALUES ($1, $2, $3, $4, 'open', 12, $5, now() - interval '1 minute')",
    )
    .bind(stale_pack_id)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&stale_key)
    .bind(stale_token)
    .execute(&pool)
    .await
    .expect("stale open pack");

    let settings = preview::PreviewPackSettings {
        min_assets: 1,
        max_assets: 8,
        max_bytes: 1024 * 1024,
    };
    let summary = preview::seal_ready_previews(&pool, &storage, admin.tenant_id, &settings)
        .await
        .expect("expired claim recovered and pack sealed");
    assert_eq!(summary.packs_sealed, 1);
    assert_eq!(summary.assets_packed, 1);
    let stale_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM preview_pack WHERE id = $1")
        .bind(stale_pack_id)
        .fetch_one(&pool)
        .await
        .expect("stale pack count");
    assert_eq!(stale_rows, 0);
    assert!(matches!(
        storage.head_object(&stale_key).await,
        Err(StorageError::NotFound(_))
    ));
    let (pack_id, pack_key): (Uuid, String) = sqlx::query_as(
        "SELECT id, object_key FROM preview_pack \
         WHERE tenant_id = $1 AND status = 'sealed' LIMIT 1",
    )
    .bind(admin.tenant_id)
    .fetch_one(&pool)
    .await
    .expect("sealed pack");
    let (packed_to, storage_key, claim_token, claim_lease_cleared): (
        Option<Uuid>,
        Option<String>,
        Option<Uuid>,
        bool,
    ) = sqlx::query_as(
        "SELECT pack_id, storage_key, pack_claim_token, \
                pack_claim_lease_expires_at IS NULL \
         FROM preview_asset WHERE id = $1",
    )
    .bind(asset_id)
    .fetch_one(&pool)
    .await
    .expect("asset state");
    assert_eq!(packed_to, Some(pack_id));
    assert!(storage_key.is_none());
    assert!(claim_token.is_none());
    assert!(claim_lease_cleared);
    assert!(matches!(
        storage.head_object(&single_key).await,
        Err(StorageError::NotFound(_))
    ));
    let packed = storage
        .get_object_range(&pack_key, 0, 10)
        .await
        .expect("pack range");
    assert_eq!(&packed[..], b"ready-bytes");
    storage
        .delete_object(&pack_key)
        .await
        .expect("cleanup pack");

    // A data-plane failure releases the claim and creates no open pack row.
    let missing_blob = Uuid::now_v7();
    let missing_source_key = format!("blobs/{missing_blob}");
    sqlx::query(
        "INSERT INTO blob \
         (id, tenant_id, bucket, object_key, size_bytes, checksum_algorithm, \
          content_type, status, created_by) \
         VALUES ($1, $2, $3, $4, 3, 'CRC64NVME', 'image/webp', 'committed', $5)",
    )
    .bind(missing_blob)
    .bind(admin.tenant_id)
    .bind(storage.bucket())
    .bind(&missing_source_key)
    .bind(alice)
    .execute(&pool)
    .await
    .expect("missing blob");
    let missing_asset = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO preview_asset \
         (id, tenant_id, source_blob_id, variant, spec_version, generator_version, \
          status, content_type, width, height, byte_length, storage_bucket, storage_key, \
          generated_at) \
         VALUES ($1, $2, $3, 'sm', 1, 1, 'ready', 'image/webp', 1, 1, 3, $4, $5, now())",
    )
    .bind(missing_asset)
    .bind(admin.tenant_id)
    .bind(missing_blob)
    .bind(storage.bucket())
    .bind(format!("previews/missing/{missing_asset}.webp"))
    .execute(&pool)
    .await
    .expect("missing asset");
    let error = preview::seal_ready_previews(&pool, &storage, admin.tenant_id, &settings)
        .await
        .expect_err("missing object fails pack build");
    assert!(error.to_string().contains("storage") || error.to_string().contains("not found"));
    let (claim_token, claim_lease_cleared): (Option<Uuid>, bool) = sqlx::query_as(
        "SELECT pack_claim_token, pack_claim_lease_expires_at IS NULL \
         FROM preview_asset WHERE id = $1",
    )
    .bind(missing_asset)
    .fetch_one(&pool)
    .await
    .expect("missing asset claim");
    assert!(claim_token.is_none());
    assert!(claim_lease_cleared);
    let open_packs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_pack WHERE tenant_id = $1 AND status = 'open'",
    )
    .bind(admin.tenant_id)
    .fetch_one(&pool)
    .await
    .expect("open pack count");
    assert_eq!(open_packs, 0);
}
