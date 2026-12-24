use axum::{
    Router,
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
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

fn get_with_cookie(uri: &str, cookie: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .expect("valid request")
}

#[sqlx::test(migrations = "./migrations")]
async fn local_login_session_and_logout_flow(pool: PgPool) {
    let admin = bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool));

    // Public auth config starts without emergency mode or OIDC providers.
    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/config")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let config = json_body(response).await;
    assert_eq!(config["localAdminEnabled"], true);
    assert_eq!(config["emergencyModeActive"], false);
    assert_eq!(config["oidcProviders"], json!([]));

    // Wrong credentials do not leak whether the username exists.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/local/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": USERNAME, "password": "wrong-password" }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let error = json_body(response).await;
    assert_eq!(error["error"]["code"], "invalid_credentials");

    // Successful login returns the profile and an HttpOnly session cookie.
    let response = send(
        &app,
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
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie header")
        .to_owned();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    let cookie = session_cookie(&response);
    let me = json_body(response).await;
    assert_eq!(me["user"]["id"], admin.id.to_string());
    assert_eq!(me["user"]["isPlatformAdmin"], true);
    assert_eq!(me["method"], "local_admin");
    assert!(me["sessionId"].is_string());

    // The session identifies the user through the cookie.
    let response = send(&app, get_with_cookie("/api/v1/auth/me", &cookie)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let me = json_body(response).await;
    assert_eq!(me["user"]["id"], admin.id.to_string());

    // Cross-origin browser requests carrying the cookie are rejected.
    let request = Request::builder()
        .uri("/api/v1/auth/me")
        .header(header::COOKIE, &cookie)
        .header(header::ORIGIN, "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let response = send(&app, request).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let error = json_body(response).await;
    assert_eq!(error["error"]["code"], "forbidden");

    // Logout clears the cookie and revokes the session server-side.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/logout")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let clear_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .expect("clear-cookie header");
    assert!(clear_cookie.contains("Max-Age=0"));

    let response = send(&app, get_with_cookie("/api/v1/auth/me", &cookie)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn api_tokens_use_bearer_auth_and_scope_management_to_sessions(pool: PgPool) {
    bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool));

    let response = send(
        &app,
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
    let cookie = session_cookie(&response);

    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/api-tokens")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "name": "automation",
                    "scopes": ["spaces:read"],
                    "expiresAt": null
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let token = created["token"]
        .as_str()
        .expect("plaintext token returned once")
        .to_owned();
    assert!(token.starts_with("cf_"));
    assert!(created["record"]["tokenPrefix"].is_string());
    assert_eq!(created["record"]["scopes"][0], "spaces:read");
    assert!(created.get("tokenHash").is_none());

    // Bearer token authenticates as an API token.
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

    // API tokens cannot create or list other tokens.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/api-tokens")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "name": "nested", "scopes": ["spaces:read"] }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let error = json_body(response).await;
    assert_eq!(error["error"]["code"], "forbidden");

    // The browser session lists metadata only, never the plaintext or hash.
    let response = send(&app, get_with_cookie("/api/v1/auth/api-tokens", &cookie)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let list = json_body(response).await;
    assert_eq!(list.as_array().map(Vec::len), Some(1));
    assert_eq!(list[0]["name"], "automation");

    let token_id = list[0]["id"].as_str().expect("token id").to_owned();
    let response = send(
        &app,
        Request::builder()
            .method(Method::DELETE)
            .uri(format!("/api/v1/auth/api-tokens/{token_id}"))
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/me")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn emergency_mode_endpoints_require_local_admin_session(pool: PgPool) {
    bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool));

    // Unauthenticated access is rejected.
    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/admin/emergency-mode")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = send(
        &app,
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
    let cookie = session_cookie(&response);

    // Out-of-range windows are rejected before touching the database.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/admin/emergency-mode")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "reason": "too short", "ttlMinutes": 1 }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/admin/emergency-mode")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "reason": "IdP outage drill", "ttlMinutes": 30 }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let mode = json_body(response).await;
    assert_eq!(mode["reason"], "IdP outage drill");
    let mode_id = mode["id"].as_str().expect("mode id").to_owned();

    let response = send(
        &app,
        get_with_cookie("/api/v1/admin/emergency-mode", &cookie),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let status = json_body(response).await;
    assert_eq!(status["active"], true);
    assert_eq!(status["mode"]["id"], mode_id);

    // A second activation conflicts with the open window.
    let response = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/admin/emergency-mode")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "reason": "second window", "ttlMinutes": 30 }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    let response = send(
        &app,
        Request::builder()
            .method(Method::DELETE)
            .uri("/api/v1/admin/emergency-mode")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let deactivated = json_body(response).await;
    assert!(deactivated["deactivatedAt"].is_string());

    let response = send(
        &app,
        get_with_cookie("/api/v1/admin/emergency-mode", &cookie),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let status = json_body(response).await;
    assert_eq!(status["active"], false);
    assert!(status["mode"].is_null());
}

#[sqlx::test(migrations = "./migrations")]
async fn oidc_login_without_configured_service_is_unavailable(pool: PgPool) {
    bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let app = router(AppState::with_db(pool));

    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/oidc/dex/login")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let error = json_body(response).await;
    assert_eq!(error["error"]["code"], "service_unavailable");
}
