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
    upload::{self, CreateUpload, UploadSettings},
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

async fn request(router: &Router, token: Option<&str>) -> axum::response::Response {
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/admin/ops/summary");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    router
        .clone()
        .oneshot(builder.body(Body::empty()).expect("valid request"))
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

#[sqlx::test(migrations = "./migrations")]
async fn ops_summary_reports_queues_dead_letters_and_stale_uploads(pool: PgPool) {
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
    let admin_token = token_for(&pool, admin.id, "admin-ops", &["spaces:read"]).await;
    let alice_token = token_for(&pool, alice, "alice-ops", &["spaces:read"]).await;
    let admin_space = personal_space(&pool, admin.id).await;
    let storage = S3Storage::new(S3Config::from_env().expect("S3 env is configured"));
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    for name in ["active.txt", "stale.txt"] {
        upload::create_upload(
            &pool,
            &storage,
            admin.id,
            CreateUpload {
                space_id: admin_space,
                parent_id: None,
                name: name.to_owned(),
                content_type: Some("text/plain".to_owned()),
                size_bytes: 10,
                preferred_mode: None,
                allow_fallback: false,
                target_file_id: None,
            },
            UploadSettings::default(),
        )
        .await
        .expect("upload session created");
    }
    sqlx::query(
        "UPDATE upload_session SET idle_expires_at = now() - interval '1 minute' \
         WHERE name = 'stale.txt'",
    )
    .execute(&pool)
    .await
    .expect("session made stale");
    let dead_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO task \
         (id, kind, queue, payload, reference_type, reference_id, status, attempts, \
          max_attempts, last_error, completed_at) \
         VALUES ($1, 'unsupported.test', 'cleanup', $2, 'upload_session', $3, \
                 'dead', 1, 1, 'boom', now())",
    )
    .bind(dead_id)
    .bind(json!({ "reason": "test" }))
    .bind(Uuid::now_v7())
    .execute(&pool)
    .await
    .expect("dead task inserted");

    let response = request(&app, None).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = request(&app, Some(&alice_token)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(response).await["error"]["code"], "forbidden");

    let response = request(&app, Some(&admin_token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let summary = json_body(response).await;
    assert!(
        summary["tasks"]["dead"]
            .as_i64()
            .is_some_and(|count| count >= 1)
    );
    assert!(
        summary["deadTasks"]
            .as_array()
            .expect("dead task list")
            .iter()
            .any(|task| task["id"] == dead_id.to_string()
                && task["kind"] == "unsupported.test"
                && task["lastError"] == "boom")
    );
    assert!(
        summary["activeUploadSessions"]
            .as_i64()
            .is_some_and(|count| count >= 2)
    );
    assert!(
        summary["staleUploadSessions"]
            .as_i64()
            .is_some_and(|count| count >= 1)
    );
    assert!(summary["generatedAt"].is_string());
}
