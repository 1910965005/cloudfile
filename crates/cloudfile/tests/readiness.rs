use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use cloudfile::{router, state::AppState};
use cloudfile_storage::{S3Config, S3Storage};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

#[sqlx::test(migrations = "./migrations")]
async fn readyz_reports_ok_with_database_and_storage(pool: PgPool) {
    let storage = S3Storage::new(S3Config::from_env().expect("storage env is configured"));
    storage.ensure_bucket().await.expect("bucket exists");

    let response = router(AppState::with_dependencies(pool, storage))
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .body(Body::empty())
                .expect("valid request"),
        )
        .await
        .expect("request succeeds");

    assert_eq!(response.status(), StatusCode::OK);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body can be collected")
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).expect("response is JSON");
    assert_eq!(json["status"], "ready");
    assert_eq!(json["database"], "ok");
    assert_eq!(json["storage"], "ok");
}

#[sqlx::test(migrations = "./migrations")]
async fn readyz_requires_storage_configuration(pool: PgPool) {
    let response = router(AppState::with_db(pool))
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .body(Body::empty())
                .expect("valid request"),
        )
        .await
        .expect("request succeeds");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body can be collected")
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).expect("response is JSON");
    assert_eq!(json["status"], "not_ready");
    assert_eq!(json["database"], "ok");
    assert_eq!(json["storage"], "not_configured");
}
