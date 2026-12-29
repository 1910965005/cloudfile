//! Security regression suite: authentication, CSRF, tenant isolation, share
//! archive traversal, webhook SSRF, rate-limit keying and injection defenses.

use std::net::SocketAddr;

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, Response, StatusCode, header},
};
use chrono::Duration as ChronoDuration;
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token, create_oidc_session},
    rate_limit::RateLimitSettings,
    router,
    spaces::ensure_personal_space,
    state::AppState,
};
use cloudfile_storage::{S3Config, S3Storage};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN_USERNAME: &str = "root.admin";
const ADMIN_PASSWORD: &str = "stage1-admin-password";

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
    .expect("user inserts");
    ensure_personal_space(pool, user_id)
        .await
        .expect("personal space initializes");
    user_id
}

async fn create_tenant(pool: &PgPool, slug: &str, name: &str) -> Uuid {
    let tenant_id = Uuid::now_v7();
    sqlx::query("INSERT INTO tenant (id, slug, name) VALUES ($1, $2, $3)")
        .bind(tenant_id)
        .bind(slug)
        .bind(name)
        .execute(pool)
        .await
        .expect("tenant inserts");
    tenant_id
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

fn storage_from_env() -> S3Storage {
    S3Storage::new(S3Config::from_env().expect("S3 env"))
}

async fn send(app: &Router, request: Request<Body>) -> Response<Body> {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

async fn json_body(response: Response<Body>) -> Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("response is JSON")
}

async fn body_bytes(response: Response<Body>) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes()
        .to_vec()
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
    builder.body(body).expect("request builds")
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

async fn login_local(app: &Router, username: &str, password: &str) -> Response<Body> {
    send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/local/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "username": username, "password": password }).to_string(),
            ))
            .expect("login request"),
    )
    .await
}

async fn login_cookie(app: &Router, username: &str, password: &str) -> String {
    let response = login_local(app, username, password).await;
    assert_eq!(response.status(), StatusCode::OK);
    cookie_from_set_cookie(&response)
}

async fn create_folder(
    app: &Router,
    token: &str,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
) -> Value {
    let mut body = json!({ "name": name });
    if let Some(parent_id) = parent_id {
        body["parentId"] = json!(parent_id);
    }
    let response = send(
        app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/folders"),
            Some(token),
            Some(body),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED, "create folder");
    json_body(response).await
}

async fn upload_bytes(
    app: &Router,
    token: &str,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    bytes: &[u8],
) -> Value {
    let mut body = json!({
        "name": name,
        "contentType": "text/plain",
        "sizeBytes": bytes.len(),
    });
    if let Some(parent_id) = parent_id {
        body["parentId"] = json!(parent_id);
    }
    let response = send(
        app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{space_id}/uploads"),
            Some(token),
            Some(body),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED, "create upload");
    let created = json_body(response).await;
    let upload_id = created["id"].as_str().expect("upload id").to_owned();
    let response = send(
        app,
        Request::builder()
            .method(Method::PUT)
            .uri(format!("/api/v1/uploads/{upload_id}/content"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_LENGTH, bytes.len().to_string())
            .body(Body::from(bytes.to_vec()))
            .expect("content request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK, "upload content");
    let response = send(
        app,
        api_request(
            Method::POST,
            &format!("/api/v1/uploads/{upload_id}/complete"),
            Some(token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK, "complete upload");
    json_body(response).await
}

fn error_code(value: &Value) -> &str {
    value["error"]["code"].as_str().unwrap_or_default()
}

async fn request_with_peer(
    app: &Router,
    peer: Option<SocketAddr>,
    headers: &[(&str, &str)],
) -> Response<Body> {
    let mut request = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/auth/config")
        .body(Body::empty())
        .expect("request builds");
    if let Some(peer) = peer {
        request.extensions_mut().insert(ConnectInfo(peer));
    }
    for (name, value) in headers {
        request.headers_mut().insert(
            header::HeaderName::from_bytes(name.as_bytes()).expect("header name"),
            header::HeaderValue::from_str(value).expect("header value"),
        );
    }
    send(app, request).await
}

#[sqlx::test(migrations = "./migrations")]
async fn auth_csrf_sessions_token_scopes_and_login_hardening(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(
        &pool,
        alice,
        "alice-security",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let admin_token = token_for(
        &pool,
        admin.id,
        "admin-security",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let app = router(AppState::with_db(pool.clone()));

    // Session cookie flags and double-submit/origin CSRF rejection.
    let first_login = login_local(&app, ADMIN_USERNAME, ADMIN_PASSWORD).await;
    assert_eq!(first_login.status(), StatusCode::OK);
    let cookie_header = first_login
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie");
    assert!(cookie_header.contains("HttpOnly"));
    assert!(cookie_header.contains("SameSite=Lax"));
    assert!(cookie_header.contains("Path=/"));
    let admin_cookie = cookie_from_set_cookie(&first_login);
    let second_cookie = login_cookie(&app, ADMIN_USERNAME, ADMIN_PASSWORD).await;

    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/sessions")
            .header(header::COOKIE, &admin_cookie)
            .header(header::ORIGIN, "http://evil.example")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(&json_body(response).await), "forbidden");

    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/sessions")
            .header(header::COOKIE, &admin_cookie)
            .header(header::HOST, "app.example.test")
            .header(header::ORIGIN, "http://app.example.test")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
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

    // API tokens cannot use browser-session-only endpoints.
    let response = send(
        &app,
        api_request(
            Method::GET,
            "/api/v1/auth/sessions",
            Some(&admin_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(&json_body(response).await), "forbidden");

    // Session revocation is scoped to the owner: another user cannot revoke Bob.
    let bob_session = create_oidc_session(&pool, bob, ChronoDuration::hours(1))
        .await
        .expect("bob session");
    let bob_cookie = format!("cloudfile_session={}", bob_session.token);
    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/sessions")
            .header(header::COOKIE, &bob_cookie)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let bob_sessions = json_body(response).await;
    let bob_session_id = bob_sessions[0]["id"]
        .as_str()
        .expect("bob session id")
        .to_owned();
    let response = send(
        &app,
        Request::builder()
            .method(Method::DELETE)
            .uri(format!("/api/v1/auth/sessions/{bob_session_id}"))
            .header(header::COOKIE, &admin_cookie)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/me")
            .header(header::COOKIE, &bob_cookie)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    // Token scopes are least-privilege and revocation/expiry fail closed.
    let read_only = token_for(&pool, alice, "alice-read", &["spaces:read"]).await;
    let write_only = token_for(&pool, alice, "alice-write", &["spaces:write"]).await;
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/spaces", Some(&read_only), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            Some(&read_only),
            Some(json!({ "name": "denied" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(&json_body(response).await), "insufficient_scope");
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/spaces", Some(&write_only), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(&json_body(response).await), "insufficient_scope");

    let revoked = create_api_token(
        &pool,
        alice,
        "alice-revoked",
        &["spaces:read".to_owned()],
        None,
    )
    .await
    .expect("revoked token");
    sqlx::query("UPDATE api_token SET revoked_at = now() WHERE id = $1")
        .bind(revoked.record.id)
        .execute(&pool)
        .await
        .unwrap();
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/auth/me", Some(&revoked.token), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let expired = create_api_token(
        &pool,
        alice,
        "alice-expired",
        &["spaces:read".to_owned()],
        None,
    )
    .await
    .expect("expired token");
    sqlx::query("UPDATE api_token SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(expired.record.id)
        .execute(&pool)
        .await
        .unwrap();
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/auth/me", Some(&expired.token), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Login failures are uniform, injection-safe and reject oversized input.
    let unknown = login_local(&app, "no-such-admin", "wrong-password-123").await;
    assert_eq!(unknown.status(), StatusCode::UNAUTHORIZED);
    let unknown_body = json_body(unknown).await;
    assert_eq!(error_code(&unknown_body), "invalid_credentials");
    let wrong = login_local(&app, ADMIN_USERNAME, "wrong-password-123").await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_body(wrong).await, unknown_body);

    let injected = login_local(&app, "root.admin' OR '1'='1", "x").await;
    assert_eq!(injected.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        error_code(&json_body(injected).await),
        "invalid_credentials"
    );

    let oversized = format!("A{}", "b".repeat(2048));
    let response = login_local(&app, ADMIN_USERNAME, &oversized).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        error_code(&json_body(response).await),
        "invalid_credentials"
    );

    // Existing bearer session works, and second cookie is independent.
    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/auth/me")
            .header(header::COOKIE, &second_cookie)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/auth/me", Some(&alice_token), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = pool;
}

#[sqlx::test(migrations = "./migrations")]
async fn rate_limit_ignores_spoofed_forwarding_headers(pool: PgPool) {
    let app = router(
        AppState::with_db(pool).with_rate_limit_settings(RateLimitSettings {
            enabled: true,
            api_per_minute: 2,
            auth_per_minute: 2,
            upload_per_minute: 2,
            download_per_minute: 2,
            preview_per_minute: 2,
            max_concurrent_requests: 16,
        }),
    );

    // A direct public peer cannot rotate X-Forwarded-For to escape its bucket.
    let public_peer: SocketAddr = "198.51.100.10:40000".parse().unwrap();
    for spoof in ["198.51.100.1", "198.51.100.2"] {
        let response =
            request_with_peer(&app, Some(public_peer), &[("x-forwarded-for", spoof)]).await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = request_with_peer(
        &app,
        Some(public_peer),
        &[("x-forwarded-for", "198.51.100.3")],
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error_code(&json_body(response).await), "rate_limited");

    // From a trusted proxy peer, the proxy-overwritten X-Real-IP is keyed.
    let proxy_peer: SocketAddr = "172.18.0.2:50000".parse().unwrap();
    for left in ["1.1.1.1", "2.2.2.2"] {
        let response = request_with_peer(
            &app,
            Some(proxy_peer),
            &[
                ("x-real-ip", "203.0.113.50"),
                ("x-forwarded-for", &format!("{left}, 203.0.113.50")),
            ],
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = request_with_peer(
        &app,
        Some(proxy_peer),
        &[
            ("x-real-ip", "203.0.113.50"),
            ("x-forwarded-for", "3.3.3.3, 203.0.113.50"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);

    // Another real client behind the same proxy has its own bucket.
    let response = request_with_peer(
        &app,
        Some(proxy_peer),
        &[
            ("x-real-ip", "203.0.113.51"),
            ("x-forwarded-for", "203.0.113.51"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    // Without X-Real-IP, only the right-most X-Forwarded-For hop is trusted.
    for left in ["4.4.4.4", "5.5.5.5"] {
        let response = request_with_peer(
            &app,
            Some(proxy_peer),
            &[("x-forwarded-for", &format!("{left}, 203.0.113.60"))],
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = request_with_peer(
        &app,
        Some(proxy_peer),
        &[("x-forwarded-for", "6.6.6.6, 203.0.113.60")],
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrations = "./migrations")]
async fn cross_tenant_and_cross_user_object_access_is_denied(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let charlie = create_user(&pool, admin.tenant_id, "charlie").await;
    let other_tenant = create_tenant(&pool, "other-tenant", "Other tenant").await;
    let bob = create_user(&pool, other_tenant, "bob").await;

    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(
        &pool,
        alice,
        "alice-owner",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let charlie_token = token_for(
        &pool,
        charlie,
        "charlie-other",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let bob_token = token_for(
        &pool,
        bob,
        "bob-other-tenant",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket ready");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let folder = create_folder(&app, &alice_token, alice_space, None, "private-docs").await;
    let folder_id = folder["id"].as_str().expect("folder id").to_owned();
    let file = upload_bytes(
        &app,
        &alice_token,
        alice_space,
        None,
        "secret-plan.txt",
        b"TOP SECRET PLAN",
    )
    .await;
    let file_id = file["file"]["id"].as_str().expect("file id").to_owned();

    for attacker in [&charlie_token, &bob_token] {
        let checks = [
            (Method::GET, format!("/api/v1/files/{file_id}"), None),
            (Method::GET, format!("/api/v1/folders/{folder_id}"), None),
            (
                Method::PATCH,
                format!("/api/v1/files/{file_id}"),
                Some(json!({ "name": "pwned.txt" })),
            ),
            (Method::DELETE, format!("/api/v1/files/{file_id}"), None),
            (
                Method::GET,
                format!("/api/v1/spaces/{alice_space}/entries"),
                None,
            ),
            (
                Method::GET,
                format!("/api/v1/folders/{folder_id}/entries"),
                None,
            ),
            (
                Method::POST,
                format!("/api/v1/folders/{folder_id}/move"),
                Some(json!({ "parentId": null })),
            ),
            (
                Method::POST,
                format!("/api/v1/files/{file_id}/download"),
                Some(json!({ "preferredMode": "proxy" })),
            ),
            (
                Method::GET,
                format!("/api/v1/files/{file_id}/content"),
                None,
            ),
            (
                Method::GET,
                format!("/api/v1/files/{file_id}/versions"),
                None,
            ),
            (
                Method::GET,
                format!("/api/v1/files/{file_id}/preview/sm/status"),
                None,
            ),
            (
                Method::POST,
                format!("/api/v1/spaces/{alice_space}/uploads"),
                Some(json!({
                    "name": "intrude.txt",
                    "contentType": "text/plain",
                    "sizeBytes": 1
                })),
            ),
            (
                Method::POST,
                format!("/api/v1/nodes/{file_id}/share-links"),
                Some(json!({})),
            ),
            (
                Method::GET,
                format!("/api/v1/spaces/{alice_space}/sync/snapshot"),
                None,
            ),
            (Method::GET, format!("/api/v1/nodes/{file_id}/grants"), None),
        ];
        for (method, uri, body) in checks {
            let response = send(
                &app,
                api_request(method.clone(), &uri, Some(attacker), body),
            )
            .await;
            assert_eq!(
                response.status(),
                StatusCode::NOT_FOUND,
                "{method} {uri} must hide foreign resources"
            );
            assert_eq!(error_code(&json_body(response).await), "not_found");
        }

        // Search and activity must not leak the existence of foreign nodes.
        let response = send(
            &app,
            api_request(
                Method::GET,
                "/api/v1/search?q=secret-plan",
                Some(attacker),
                None,
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let hits = json_body(response).await;
        let hits = hits["items"].as_array().expect("items");
        assert!(!hits.iter().any(|hit| hit["nodeId"] == file_id));

        let response = send(
            &app,
            api_request(
                Method::GET,
                "/api/v1/activity?limit=200",
                Some(attacker),
                None,
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let events = json_body(response).await;
        let events = events.as_array().expect("events");
        assert!(
            !events
                .iter()
                .any(|event| event["targetId"] == file_id || event["targetId"] == folder_id)
        );
    }

    // Owner still has intact access and content after all denied attempts.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/files/{file_id}"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let metadata = json_body(response).await;
    assert_eq!(metadata["name"], "secret-plan.txt");
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/files/{file_id}/content"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_bytes(response).await, b"TOP SECRET PLAN");
}

#[sqlx::test(migrations = "./migrations")]
async fn share_archive_traversal_names_and_password_rate_limits(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(
        &pool,
        alice,
        "alice-share",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let storage = storage_from_env();
    storage.ensure_bucket().await.expect("bucket ready");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));

    let docs = create_folder(&app, &alice_token, alice_space, None, "docs").await;
    let docs_id = docs["id"].as_str().expect("folder id").to_owned();
    let _visible = upload_bytes(
        &app,
        &alice_token,
        alice_space,
        Some(Uuid::parse_str(&docs_id).unwrap()),
        "visible.txt",
        b"VISIBLE",
    )
    .await;
    let secret_file = upload_bytes(
        &app,
        &alice_token,
        alice_space,
        None,
        "secret.txt",
        b"TOPSECRET",
    )
    .await;
    let secret_id = secret_file["file"]["id"]
        .as_str()
        .expect("secret id")
        .to_owned();

    // Names must reject separators, traversal, control chars and backslashes.
    for bad_name in [
        "a/b",
        "a\\b",
        "..",
        "line\nbreak",
        "nul\u{0000}byte",
        " padded ",
    ] {
        let response = send(
            &app,
            api_request(
                Method::POST,
                &format!("/api/v1/spaces/{alice_space}/uploads"),
                Some(&alice_token),
                Some(json!({
                    "name": bad_name,
                    "contentType": "text/plain",
                    "sizeBytes": 1
                })),
            ),
        )
        .await;
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "name={bad_name:?}"
        );
    }
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/folders"),
            Some(&alice_token),
            Some(json!({ "name": "..\\escape" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Content-Type cannot inject response headers (CR/LF rejected).
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/spaces/{alice_space}/uploads"),
            Some(&alice_token),
            Some(json!({
                "name": "header.txt",
                "contentType": "text/plain\r\nX-Injected: 1",
                "sizeBytes": 1
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Simulate a legacy row with a backslash name; archive entries are sanitized.
    sqlx::query("UPDATE node SET name = $2 WHERE kind = 'file' AND id = $1")
        .bind(Uuid::parse_str(&secret_id).unwrap())
        .bind("legacy\\..\\secret.txt")
        .execute(&pool)
        .await
        .unwrap();

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/nodes/{docs_id}/share-links"),
            Some(&alice_token),
            Some(json!({ "password": "correct-horse" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let share = json_body(response).await;
    let token = share["token"].as_str().expect("share token").to_owned();
    let link_id = share["link"]["id"].as_str().expect("link id").to_owned();

    // Locked share metadata refuses anonymous access and wrong passwords.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("/api/v1/public/shares/{token}"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        error_code(&json_body(response).await),
        "share_password_required"
    );
    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/public/shares/{token}/unlock"),
            None,
            Some(json!({ "password": "wrong-password" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        error_code(&json_body(response).await),
        "invalid_share_password"
    );

    // Brute force is throttled with Retry-After on the download category.
    let limited_app = router(
        AppState::with_dependencies(pool.clone(), storage.clone()).with_rate_limit_settings(
            RateLimitSettings {
                enabled: true,
                api_per_minute: 10,
                auth_per_minute: 10,
                upload_per_minute: 10,
                download_per_minute: 2,
                preview_per_minute: 10,
                max_concurrent_requests: 8,
            },
        ),
    );
    for attempt in 0..2 {
        let response = send(
            &limited_app,
            api_request(
                Method::POST,
                &format!("/api/v1/public/shares/{token}/unlock"),
                None,
                Some(json!({ "password": format!("wrong-{attempt}") })),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let response = send(
        &limited_app,
        api_request(
            Method::POST,
            &format!("/api/v1/public/shares/{token}/unlock"),
            None,
            Some(json!({ "password": "wrong-again" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(response.headers().contains_key(header::RETRY_AFTER));

    let response = send(
        &app,
        api_request(
            Method::POST,
            &format!("/api/v1/public/shares/{token}/unlock"),
            None,
            Some(json!({ "password": "correct-horse" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let unlock_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .expect("share cookie");
    assert!(unlock_cookie.contains("HttpOnly"));
    assert!(unlock_cookie.contains("SameSite=Lax"));
    let unlocked = json_body(response).await;
    let access_token = unlocked["accessToken"]
        .as_str()
        .expect("access token")
        .to_owned();

    // Folder archive traversal and archive-entry path sanitization.
    for query in [
        "path=../secret.txt",
        "path=..%2Fsecret.txt",
        "path=docs/../../secret.txt",
        "path=%2e%2e%2fsecret.txt",
        "path=..%5Csecret.txt",
        "path=/etc/passwd",
        &format!("entry={secret_id}"),
    ] {
        let response = send(
            &app,
            Request::builder()
                .uri(format!("/api/v1/public/shares/{token}/download?{query}"))
                .header("x-share-access", &access_token)
                .body(Body::empty())
                .expect("request"),
        )
        .await;
        assert!(
            matches!(
                response.status(),
                StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND
            ),
            "query={query} status={}",
            response.status()
        );
        let bytes = body_bytes(response).await;
        assert!(
            !bytes
                .windows(b"TOPSECRET".len())
                .any(|window| window == b"TOPSECRET"),
            "query={query} leaked outside file"
        );
    }

    let response = send(
        &app,
        Request::builder()
            .uri(format!("/api/v1/public/shares/{token}/download"))
            .header("x-share-access", &access_token)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("private, no-store")
    );
    let zip = body_bytes(response).await;
    let has = |needle: &[u8]| zip.windows(needle.len()).any(|window| window == needle);
    assert!(has(b"docs/visible.txt"));
    assert!(!has(b"legacy\\"));
    assert!(!has(b"TOPSECRET"));

    // Downloading by an unrelated node id is always hidden, and revocation kills the token.
    let response = send(
        &app,
        Request::builder()
            .uri(format!(
                "/api/v1/public/shares/{token}/entries/{secret_id}/content"
            ))
            .header("x-share-access", &access_token)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::DELETE,
            &format!("/api/v1/share-links/{link_id}"),
            Some(&alice_token),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    for uri in [
        format!("/api/v1/public/shares/{token}"),
        format!("/api/v1/public/shares/{token}/content"),
    ] {
        let response = send(&app, api_request(Method::GET, &uri, None, None)).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn webhook_ssrf_guard_blocks_private_targets(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let admin_token = token_for(
        &pool,
        admin.id,
        "admin-webhook",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let alice_token = token_for(
        &pool,
        alice,
        "alice-webhook",
        &["spaces:read", "spaces:write"],
    )
    .await;
    let app = router(AppState::with_db(pool.clone()));

    let blocked_urls = [
        "http://127.0.0.1:8080/hook",
        "http://localhost:8080/hook",
        "http://[::1]:8080/hook",
        "http://169.254.169.254/latest/meta-data/",
        "http://10.0.0.5/hook",
        "http://172.16.0.5/hook",
        "http://192.168.1.5/hook",
        "http://100.64.0.5/hook",
        "http://0.0.0.0:8080/hook",
        "http://metadata.google.internal/computeMetadata/v1/",
        "http://user:pass@example.com/hook",
        "file:///etc/passwd",
        "gopher://127.0.0.1:6379/_PING",
    ];
    for url in blocked_urls {
        let response = send(
            &app,
            api_request(
                Method::POST,
                "/api/v1/webhooks",
                Some(&admin_token),
                Some(json!({ "name": "blocked", "url": url })),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "url={url}");
        let error = json_body(response).await;
        assert_eq!(error_code(&error), "invalid_request");
    }

    // Non-admin cannot create or inspect webhooks.
    let response = send(
        &app,
        api_request(
            Method::POST,
            "/api/v1/webhooks",
            Some(&alice_token),
            Some(json!({ "name": "nope", "url": "https://example.com/hook" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/webhooks", Some(&admin_token), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(json_body(response).await.as_array().unwrap().is_empty());

    // A pre-existing row (e.g. inserted before hardening) is also refused at delivery.
    let webhook_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO webhook (id, tenant_id, name, url, secret, events, created_by) \
         VALUES ($1, $2, 'legacy', 'http://127.0.0.1:9/hook', 'legacy-secret-123', ARRAY['*'], $3)",
    )
    .bind(webhook_id)
    .bind(admin.tenant_id)
    .bind(admin.id)
    .execute(&pool)
    .await
    .unwrap();
    let delivery_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO webhook_delivery (id, tenant_id, webhook_id, event_id, event_action, payload) \
         VALUES ($1, $2, $3, $4, 'file.created', '{}'::jsonb)",
    )
    .bind(delivery_id)
    .bind(admin.tenant_id)
    .bind(webhook_id)
    .bind(Uuid::now_v7())
    .execute(&pool)
    .await
    .unwrap();
    cloudfile::webhook::deliver(&pool, delivery_id, false)
        .await
        .expect("blocked delivery is handled");
    let row: (String, Option<String>) =
        sqlx::query_as("SELECT status, last_error FROM webhook_delivery WHERE id = $1")
            .bind(delivery_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row.0, "dead");
    assert!(
        row.1
            .as_deref()
            .is_some_and(|error| error.contains("blocked") && error.contains("private"))
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn audit_csv_export_neutralizes_formula_injection(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        ADMIN_USERNAME,
        ADMIN_PASSWORD,
    )
    .await
    .expect("bootstrap succeeds");
    // Attacker-controlled display name (e.g. OIDC preferred_username).
    let malicious_name = "=HYPERLINK(\"http://evil.invalid\",\"click\")";
    sqlx::query("UPDATE app_user SET display_name = $2 WHERE id = $1")
        .bind(admin.id)
        .bind(malicious_name)
        .execute(&pool)
        .await
        .unwrap();
    let app = router(AppState::with_db(pool.clone()));
    let cookie = login_cookie(&app, ADMIN_USERNAME, ADMIN_PASSWORD).await;

    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/admin/audit/export?format=csv&action=auth.session_created&limit=50")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let csv = String::from_utf8(body_bytes(response).await).expect("csv is UTF-8");
    assert!(
        csv.contains("'=HYPERLINK"),
        "formula must be prefixed: {csv}"
    );
    assert!(!csv.contains(",=HYPERLINK"), "raw formula leaked: {csv}");
    assert!(csv.contains("\"'=HYPERLINK(\"\"http://evil.invalid\"\",\"\"click\"\")\""));

    // SQL-like filter values are treated literally, not as query syntax.
    let response = send(
        &app,
        Request::builder()
            .uri("/api/v1/admin/audit/export?format=json&action=x%27%20OR%201%3D1%20--&limit=200")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let export = json_body(response).await;
    assert_eq!(export["count"], 0);
    assert!(export["events"].as_array().unwrap().is_empty());
}
