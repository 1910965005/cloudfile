use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    rate_limit::RateLimitSettings,
    router,
    spaces::ensure_personal_space,
    state::AppState,
};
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

async fn send(app: &Router, request: Request<Body>) -> axum::response::Response {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

async fn body_text(response: axum::response::Response) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("utf8 body")
}

async fn json_body(response: axum::response::Response) -> Value {
    serde_json::from_str(&body_text(response).await).expect("response is JSON")
}

fn api_request(
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    builder.body(body).expect("valid request")
}

#[tokio::test]
async fn request_ids_are_propagated_or_generated_and_rate_limits_return_429() {
    let state = AppState::new().with_rate_limit_settings(RateLimitSettings {
        enabled: true,
        api_per_minute: 2,
        auth_per_minute: 2,
        upload_per_minute: 2,
        download_per_minute: 2,
        preview_per_minute: 2,
        max_concurrent_requests: 16,
    });
    let app = router(state);

    let mut first = api_request(Method::GET, "/api/v1/system/info", None, None);
    first.headers_mut().insert(
        "x-request-id",
        "req-test-123".parse().expect("valid header"),
    );
    first.headers_mut().insert(
        "x-forwarded-for",
        "203.0.113.10".parse().expect("valid header"),
    );
    let response = send(&app, first).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok()),
        Some("req-test-123")
    );

    let second = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/system/info")
        .header("x-forwarded-for", "203.0.113.10")
        .body(Body::empty())
        .expect("valid request");
    let response = send(&app, second).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| !value.is_empty())
    );

    let third = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/system/info")
        .header("x-forwarded-for", "203.0.113.10")
        .body(Body::empty())
        .expect("valid request");
    let response = send(&app, third).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(response.headers().get(header::RETRY_AFTER).is_some());
    let error = json_body(response).await;
    assert_eq!(error["error"]["code"], "rate_limited");

    // A different client has an independent bucket.
    let other = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/system/info")
        .header("x-forwarded-for", "203.0.113.11")
        .body(Body::empty())
        .expect("valid request");
    let response = send(&app, other).await;
    assert_eq!(response.status(), StatusCode::OK);

    // Health endpoints stay reachable even when the client's limiter is full.
    let health = Request::builder()
        .method(Method::GET)
        .uri("/healthz")
        .header("x-forwarded-for", "203.0.113.10")
        .body(Body::empty())
        .expect("valid request");
    assert_eq!(send(&app, health).await.status(), StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn metrics_endpoint_exposes_db_gauges_and_quota_admin_api_enforces_permissions(pool: PgPool) {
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
    let admin_token = token_for(&pool, admin.id, "admin-metrics", &["spaces:read"]).await;
    let alice_token = token_for(&pool, alice, "alice-metrics", &["spaces:read"]).await;
    let app = router(AppState::with_db(pool.clone()));

    let quota_uri = format!("/api/v1/admin/spaces/{space_id}/quota");
    let response = send(
        &app,
        api_request(Method::GET, &quota_uri, Some(&alice_token), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = send(
        &app,
        api_request(Method::GET, &quota_uri, Some(&admin_token), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let initial = json_body(response).await;
    assert_eq!(initial["spaceId"], space_id.to_string());
    assert_eq!(initial["usedBytes"], 0);
    assert_eq!(initial["reservedBytes"], 0);
    assert!(initial["quotaBytes"].as_i64().expect("quota") > 0);

    let response = send(
        &app,
        api_request(
            Method::PUT,
            &quota_uri,
            Some(&admin_token),
            Some(json!({ "quotaBytes": 12345 })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["quotaBytes"], 12345);

    let response = send(
        &app,
        api_request(
            Method::PUT,
            &quota_uri,
            Some(&admin_token),
            Some(json!({ "quotaBytes": -1 })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "invalid_request"
    );

    let missing_uri = format!("/api/v1/admin/spaces/{}/quota", Uuid::now_v7());
    let response = send(
        &app,
        api_request(
            Method::PUT,
            &missing_uri,
            Some(&admin_token),
            Some(json!({ "quotaBytes": 100 })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let audit_count: i64 =
        sqlx::query_scalar("SELECT count(*)::bigint FROM audit_log WHERE action = 'quota.updated'")
            .fetch_one(&pool)
            .await
            .expect("audit count");
    assert_eq!(audit_count, 1);

    let response = send(
        &app,
        api_request(
            Method::GET,
            "/api/v1/admin/spaces?q=alice&limit=10",
            Some(&admin_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let spaces = json_body(response).await;
    let items = spaces.as_array().expect("space list");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["spaceId"], space_id.to_string());
    assert_eq!(items[0]["quotaBytes"], 12345);

    let response = send(
        &app,
        api_request(
            Method::GET,
            "/api/v1/admin/spaces",
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = send(&app, api_request(Method::GET, "/metrics", None, None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/plain"))
    );
    let metrics = body_text(response).await;
    assert!(metrics.contains("cloudfile_db_available 1"));
    assert!(metrics.contains("cloudfile_http_requests_total{"));
    assert!(metrics.contains("cloudfile_quota_bytes_total 12345"));
    assert!(metrics.contains("cloudfile_quota_updates_total 1"));
    assert!(metrics.contains("cloudfile_quota_used_bytes_total 0"));
    assert!(metrics.contains("# TYPE cloudfile_tasks gauge"));
    assert!(metrics.contains("# TYPE cloudfile_upload_sessions gauge"));
    assert!(metrics.contains("# TYPE cloudfile_preview_assets gauge"));
    assert!(metrics.contains("cloudfile_sync_changes 0"));
}
