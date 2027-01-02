use axum::{
    Router,
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use chrono::Duration;
use cloudfile::{
    identity::{bootstrap_local_admin, create_oidc_session},
    router,
    state::AppState,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const USERNAME: &str = "root.admin";
const PASSWORD: &str = "stage1-admin-password";

async fn send(app: &Router, request: Request<Body>) -> Response<Body> {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

async fn json_body(response: Response<Body>) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body can be collected")
        .to_bytes();
    serde_json::from_slice(&body).expect("response is JSON")
}

fn cookie_from_set_cookie(response: &Response<Body>) -> String {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| {
            let token = value.split(';').next()?.trim();
            token
                .strip_prefix("cloudfile_session=")
                .filter(|token| !token.is_empty())
                .map(|token| format!("cloudfile_session={token}"))
        })
        .expect("session cookie is set")
}

async fn login(app: &Router) -> String {
    let response = send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/local/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": USERNAME, "password": PASSWORD }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    cookie_from_set_cookie(&response)
}

async fn get_with_cookie(app: &Router, uri: &str, cookie: &str) -> Response<Body> {
    send(
        app,
        Request::builder()
            .uri(uri)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn sessions_list_revoke_and_revoke_others(pool: PgPool) {
    bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool));
    let first = login(&app).await;
    let second = login(&app).await;

    let response = get_with_cookie(&app, "/api/v1/auth/sessions", &first).await;
    assert_eq!(response.status(), StatusCode::OK);
    let sessions = json_body(response).await;
    let sessions = sessions.as_array().expect("sessions array");
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        sessions
            .iter()
            .filter(|item| item["current"] == true)
            .count(),
        1
    );
    assert!(
        sessions
            .iter()
            .all(|item| item["authMethod"] == "local_admin")
    );
    let other_id = sessions
        .iter()
        .find(|item| item["current"] == false)
        .and_then(|item| item["id"].as_str())
        .expect("other session id")
        .to_owned();

    let response = send(
        &app,
        Request::builder()
            .method(Method::DELETE)
            .uri(format!("/api/v1/auth/sessions/{other_id}"))
            .header(header::COOKIE, &first)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = get_with_cookie(&app, "/api/v1/auth/me", &second).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Revoking an unknown/foreign session is 404.
    let response = send(
        &app,
        Request::builder()
            .method(Method::DELETE)
            .uri(format!("/api/v1/auth/sessions/{}", Uuid::now_v7()))
            .header(header::COOKIE, &first)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let third = login(&app).await;
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/sessions/revoke-others")
            .header(header::COOKIE, &third)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = json_body(response).await;
    assert_eq!(value["revokedCount"], 1);
    let response = get_with_cookie(&app, "/api/v1/auth/me", &first).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = get_with_cookie(&app, "/api/v1/auth/me", &third).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn audit_export_requires_platform_admin_and_supports_json_csv(pool: PgPool) {
    let admin = bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool.clone()));
    let admin_cookie = login(&app).await;

    // Create a regular active user with an OIDC-style browser session.
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app_user (id, tenant_id, display_name, email, status) \
         VALUES ($1, $2, 'Regular User', 'regular@example.test', 'active')",
    )
    .bind(user_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .unwrap();
    let regular = create_oidc_session(&pool, user_id, Duration::hours(1))
        .await
        .unwrap();
    let regular_cookie = format!("cloudfile_session={}", regular.token);

    let response = get_with_cookie(
        &app,
        "/api/v1/admin/audit/export?format=json",
        &regular_cookie,
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = get_with_cookie(
        &app,
        "/api/v1/admin/audit/export?format=json&limit=20",
        &admin_cookie,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let export = json_body(response).await;
    assert!(export["exportedAt"].is_string());
    let events = export["events"].as_array().expect("events");
    assert!(!events.is_empty());
    assert!(
        events
            .iter()
            .any(|event| event["action"] == "auth.session_created")
    );

    let response = get_with_cookie(
        &app,
        "/api/v1/admin/audit/export?format=csv&action=auth.session_created&limit=20",
        &admin_cookie,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/csv"))
    );
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let csv = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        csv.starts_with("id,createdAt,action,actorUserId,actorName,targetType,targetId,metadata\n")
    );
    assert!(csv.contains("auth.session_created"));

    let response =
        get_with_cookie(&app, "/api/v1/admin/audit/export?format=xml", &admin_cookie).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn admin_audit_list_is_read_only_paginated_and_admin_only(pool: PgPool) {
    let admin = bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool.clone()));
    let admin_cookie = login(&app).await;

    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app_user (id, tenant_id, display_name, email, status) \
         VALUES ($1, $2, 'Regular User', 'regular-audit@example.test', 'active')",
    )
    .bind(user_id)
    .bind(admin.tenant_id)
    .execute(&pool)
    .await
    .unwrap();
    let regular = create_oidc_session(&pool, user_id, Duration::hours(1))
        .await
        .unwrap();
    let regular_cookie = format!("cloudfile_session={}", regular.token);

    // Regular users cannot access admin audit list.
    let response = get_with_cookie(&app, "/api/v1/admin/audit", &regular_cookie).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // Paginated read succeeds with exact shape.
    let response =
        get_with_cookie(&app, "/api/v1/admin/audit?limit=1&offset=0", &admin_cookie).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["limit"], 1);
    assert_eq!(body["offset"], 0);
    assert_eq!(body["items"].as_array().expect("items").len(), 1);
    assert!(body["total"].as_i64().expect("total") >= 1);

    // Filter by action and actorUserId.
    let response = get_with_cookie(
        &app,
        &format!(
            "/api/v1/admin/audit?action=auth.session_created&actorUserId={}&limit=20",
            admin.id
        ),
        &admin_cookie,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let filtered = json_body(response).await;
    let items = filtered["items"].as_array().expect("filtered items");
    assert!(!items.is_empty());
    assert!(items.iter().all(|item| {
        item["action"] == "auth.session_created" && item["actorUserId"] == admin.id.to_string()
    }));

    // Read-only listing must not write audit.exported records.
    let exported_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action = 'audit.exported'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(exported_count, 0);

    // Invalid time range returns 400.
    let response = get_with_cookie(
        &app,
        "/api/v1/admin/audit?from=2027-01-02T00:00:00Z&to=2027-01-01T00:00:00Z",
        &admin_cookie,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
