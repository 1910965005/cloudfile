use axum::{
    Router,
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use chrono::{Duration, Utc};
use cloudfile::{identity::bootstrap_local_admin, router, state::AppState};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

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

fn session_cookie(response: &Response<Body>) -> String {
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

async fn login_cookie(app: &Router) -> String {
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
    session_cookie(&response)
}

async fn authorize(app: &Router, body: Value) -> Value {
    let response = send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/authorize")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

async fn device_token(app: &Router, device_code: &str) -> Response<Body> {
    send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "deviceCode": device_code }).to_string()))
            .unwrap(),
    )
    .await
}

#[sqlx::test(migrations = "./migrations")]
async fn device_authorization_approve_exchange_and_security(pool: PgPool) {
    bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool.clone()));
    let cookie = login_cookie(&app).await;

    let authorized = authorize(&app, json!({ "clientName": "cloudfile-cli (test-host)" })).await;
    let device_code = authorized["deviceCode"]
        .as_str()
        .expect("device code")
        .to_owned();
    let user_code = authorized["userCode"]
        .as_str()
        .expect("user code")
        .to_owned();
    assert!(user_code.len() == 9 && user_code.contains('-'));
    assert_eq!(authorized["expiresIn"], 600);
    assert_eq!(authorized["interval"], 5);
    assert!(
        authorized["verificationUri"]
            .as_str()
            .unwrap()
            .ends_with("/device")
    );
    assert!(
        authorized["verificationUriComplete"]
            .as_str()
            .unwrap()
            .contains(&user_code)
    );
    let device_row: (String, String, Vec<String>, String) = sqlx::query_as(
        "SELECT device_code_hash, user_code_hash, scopes, status \
         FROM cli_device_auth WHERE client_name = $1",
    )
    .bind("cloudfile-cli (test-host)")
    .fetch_one(&pool)
    .await
    .expect("device row");
    assert_ne!(device_row.0, device_code, "device code must be hashed");
    assert!(!device_row.0.contains(&device_code));
    assert_eq!(device_row.2, vec!["spaces:read", "spaces:write"]);
    assert_eq!(device_row.3, "pending");

    // Unauthenticated and API-token callers cannot inspect the browser page.
    let response = send(
        &app,
        Request::builder()
            .uri(format!("/api/v1/auth/device?user_code={user_code}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = send(
        &app,
        Request::builder()
            .uri(format!("/api/v1/auth/device?user_code={user_code}"))
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let lookup = json_body(response).await;
    assert_eq!(lookup["clientName"], "cloudfile-cli (test-host)");
    assert_eq!(lookup["status"], "pending");

    // Cross-origin cookie requests are rejected by session origin checking.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/approve")
            .header(header::COOKIE, &cookie)
            .header(header::ORIGIN, "http://evil.example")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "userCode": user_code }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // Polling before approval is pending, then slow_down within the interval.
    let response = device_token(&app, &device_code).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "authorization_pending"
    );
    let response = device_token(&app, &device_code).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "slow_down");

    // Move the poll timestamp back to emulate a normal interval.
    sqlx::query("UPDATE cli_device_auth SET last_polled_at = now() - interval '10 seconds'")
        .execute(&pool)
        .await
        .unwrap();

    // Approve as the signed-in user; a second decision conflicts.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/approve")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "userCode": user_code }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "approved");

    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/deny")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "userCode": user_code }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "conflict");

    // Exchange once: plaintext token, 30-day expiry, expected metadata.
    let before = Utc::now();
    let response = device_token(&app, &device_code).await;
    assert_eq!(response.status(), StatusCode::OK);
    let issued = json_body(response).await;
    let token = issued["token"].as_str().expect("token").to_owned();
    assert!(token.starts_with("cf_"));
    assert_eq!(issued["tokenType"], "Bearer");
    assert_eq!(issued["name"], "cloudfile-cli (test-host)");
    assert_eq!(issued["scopes"], json!(["spaces:read", "spaces:write"]));
    let expires_at: chrono::DateTime<Utc> = issued["expiresAt"].as_str().unwrap().parse().unwrap();
    let delta = expires_at - before;
    assert!(
        delta >= Duration::days(29) && delta <= Duration::days(31),
        "delta={delta}"
    );
    let stored_prefix: (String, String) =
        sqlx::query_as("SELECT token_prefix, token_hash FROM api_token WHERE name = $1")
            .bind("cloudfile-cli (test-host)")
            .fetch_one(&pool)
            .await
            .expect("stored api token");
    assert_ne!(stored_prefix.1, token, "plaintext token must not be stored");

    // Device code is single-use.
    let response = device_token(&app, &device_code).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_grant");

    // Token authenticates and /auth/me exposes expiry + scopes.
    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/me")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let me = json_body(response).await;
    assert_eq!(me["method"], "api_token");
    assert_eq!(me["apiScopes"], json!(["spaces:read", "spaces:write"]));
    assert!(me["apiTokenExpiresAt"].is_string());

    // Audit trail records the approval and token issuance.
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log WHERE action IN ('device.authorized', 'api_token.created') \
         ORDER BY action",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(actions, vec!["api_token.created", "device.authorized"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn device_deny_expiry_and_validation(pool: PgPool) {
    bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool.clone()));
    let cookie = login_cookie(&app).await;

    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/authorize")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "scopes": ["admin:all"] }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let denied = authorize(
        &app,
        json!({ "clientName": "denied-client", "scopes": ["spaces:read"] }),
    )
    .await;
    let denied_code = denied["deviceCode"].as_str().unwrap().to_owned();
    let denied_user_code = denied["userCode"].as_str().unwrap().to_owned();
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/deny")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "userCode": denied_user_code }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "denied");
    let response = device_token(&app, &denied_code).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "access_denied");

    // Expired requests cannot be approved or exchanged.
    let expired = authorize(&app, json!({ "clientName": "expired-client" })).await;
    let expired_device = expired["deviceCode"].as_str().unwrap().to_owned();
    let expired_user = expired["userCode"].as_str().unwrap().to_owned();
    sqlx::query("UPDATE cli_device_auth SET expires_at = now() - interval '1 minute' WHERE client_name = 'expired-client'")
        .execute(&pool)
        .await
        .unwrap();
    let response = send(
        &app,
        Request::builder()
            .uri(format!("/api/v1/auth/device?user_code={expired_user}"))
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "expired");
    let response = device_token(&app, &expired_device).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "expired_token");
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/device/approve")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "userCode": expired_user }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "expired_token");
}
