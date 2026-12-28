use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header},
};
use chrono::Utc;
use cloudfile::{
    config::{Config, ServiceRole},
    identity::bootstrap_local_admin,
    router,
    state::AppState,
    totp,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const USERNAME: &str = "totp.admin";
const PASSWORD: &str = "totp-admin-password";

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

fn cookie_header(response: &Response<Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| {
            let token = value.split(';').next()?.trim();
            token
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('='))
                .filter(|token| !token.is_empty())
                .map(|token| format!("{name}={token}"))
        })
}

fn post_json(uri: &str, body: Value, cookie: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    builder
        .body(Body::from(body.to_string()))
        .expect("valid request")
}

async fn login(app: &Router) -> Response<Body> {
    send(
        app,
        post_json(
            "/api/v1/auth/local/login",
            json!({ "username": USERNAME, "password": PASSWORD }),
            None,
        ),
    )
    .await
}

async fn bootstrap_and_enable_totp(app: &Router) -> (String, Vec<String>) {
    let response = login(app).await;
    assert_eq!(response.status(), StatusCode::OK);
    let session = cookie_header(&response, "cloudfile_session").expect("session cookie");
    let response = send(
        app,
        post_json("/api/v1/auth/totp/setup", json!({}), Some(&session)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let setup = json_body(response).await;
    let secret = setup["secret"].as_str().expect("secret").to_owned();
    let code = totp::current_code_for_test(&secret, Utc::now().timestamp());
    let response = send(
        app,
        post_json(
            "/api/v1/auth/totp/enable",
            json!({ "code": code }),
            Some(&session),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let enabled = json_body(response).await;
    let codes = enabled["recoveryCodes"]
        .as_array()
        .expect("recovery codes")
        .iter()
        .map(|value| value.as_str().expect("recovery code").to_owned())
        .collect::<Vec<_>>();
    (secret, codes)
}

fn wrong_code(secret: &str) -> String {
    let correct = totp::current_code_for_test(secret, Utc::now().timestamp());
    if correct == "000000" {
        "111111".to_owned()
    } else {
        "000000".to_owned()
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn totp_enable_login_replay_recovery_and_disable_flow(pool: PgPool) {
    let admin = bootstrap_local_admin(&pool, "default", "Default", USERNAME, PASSWORD)
        .await
        .expect("bootstrap");
    let app = router(AppState::with_db(pool));
    let (secret, codes) = bootstrap_and_enable_totp(&app).await;
    assert_eq!(codes.len(), 10);
    assert_eq!(
        codes.iter().collect::<std::collections::HashSet<_>>().len(),
        10
    );
    assert!(codes.iter().all(|code| code.len() == 32));

    let response = login(&app).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(cookie_header(&response, "cloudfile_session").is_none());
    let mfa_cookie = cookie_header(&response, "cloudfile_mfa").expect("mfa cookie");
    let body = json_body(response).await;
    assert_eq!(body["mfaRequired"], true);

    let code = totp::current_code_for_test(&secret, Utc::now().timestamp() + 30);
    let response = send(
        &app,
        post_json(
            "/api/v1/auth/mfa/verify",
            json!({ "code": code }),
            Some(&mfa_cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let session = cookie_header(&response, "cloudfile_session").expect("session cookie");
    let me = json_body(response).await;
    assert_eq!(me["user"]["id"], admin.id.to_string());

    // The same TOTP step cannot be replayed through a new challenge.
    let response = login(&app).await;
    let mfa_cookie = cookie_header(&response, "cloudfile_mfa").expect("mfa cookie");
    let response = send(
        &app,
        post_json(
            "/api/v1/auth/mfa/verify",
            json!({ "code": code }),
            Some(&mfa_cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Recovery codes are one-time.
    let response = login(&app).await;
    let mfa_cookie = cookie_header(&response, "cloudfile_mfa").expect("mfa cookie");
    let response = send(
        &app,
        post_json(
            "/api/v1/auth/mfa/verify",
            json!({ "code": codes[0] }),
            Some(&mfa_cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = login(&app).await;
    let mfa_cookie = cookie_header(&response, "cloudfile_mfa").expect("mfa cookie");
    let response = send(
        &app,
        post_json(
            "/api/v1/auth/mfa/verify",
            json!({ "code": codes[0] }),
            Some(&mfa_cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // Disable requires a valid second factor and clears the enrollment.
    let response = send(
        &app,
        post_json(
            "/api/v1/auth/totp/disable",
            json!({ "code": codes[1] }),
            Some(&session),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = login(&app).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert!(body["mfaRequired"].is_null());
    assert_eq!(body["user"]["id"], admin.id.to_string());
}

#[sqlx::test(migrations = "./migrations")]
async fn mfa_challenge_locks_after_five_failed_attempts(pool: PgPool) {
    let _admin = bootstrap_local_admin(&pool, "default", "Default", USERNAME, PASSWORD)
        .await
        .expect("bootstrap");
    let app = router(AppState::with_db(pool));
    let (secret, _codes) = bootstrap_and_enable_totp(&app).await;
    let response = login(&app).await;
    let mfa_cookie = cookie_header(&response, "cloudfile_mfa").expect("mfa cookie");
    let wrong = wrong_code(&secret);

    for _ in 0..4 {
        let response = send(
            &app,
            post_json(
                "/api/v1/auth/mfa/verify",
                json!({ "code": wrong }),
                Some(&mfa_cookie),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let response = send(
        &app,
        post_json(
            "/api/v1/auth/mfa/verify",
            json!({ "code": wrong }),
            Some(&mfa_cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(response.headers().get(header::RETRY_AFTER).is_some());
    assert_eq!(
        json_body(response).await["error"]["code"],
        "mfa_challenge_rate_limited"
    );

    let response = send(
        &app,
        post_json(
            "/api/v1/auth/mfa/verify",
            json!({ "code": wrong }),
            Some(&mfa_cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrations = "./migrations")]
async fn expired_totp_setup_cannot_be_enabled(pool: PgPool) {
    let _admin = bootstrap_local_admin(&pool, "default", "Default", USERNAME, PASSWORD)
        .await
        .expect("bootstrap");
    let app = router(AppState::with_db(pool.clone()));
    let response = login(&app).await;
    let session = cookie_header(&response, "cloudfile_session").expect("session cookie");
    let response = send(
        &app,
        post_json("/api/v1/auth/totp/setup", json!({}), Some(&session)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let setup = json_body(response).await;
    let secret = setup["secret"].as_str().expect("secret").to_owned();
    sqlx::query("UPDATE user_totp SET setup_started_at = now() - interval '10 minutes'")
        .execute(&pool)
        .await
        .expect("expire setup");
    let code = totp::current_code_for_test(&secret, Utc::now().timestamp());
    let response = send(
        &app,
        post_json(
            "/api/v1/auth/totp/enable",
            json!({ "code": code }),
            Some(&session),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "totp_setup_expired"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn concurrent_challenges_cannot_reuse_one_totp_step(pool: PgPool) {
    let admin = bootstrap_local_admin(&pool, "default", "Default", USERNAME, PASSWORD)
        .await
        .expect("bootstrap");
    let app = router(AppState::with_db(pool.clone()));
    let (secret, _codes) = bootstrap_and_enable_totp(&app).await;
    let code = totp::current_code_for_test(&secret, Utc::now().timestamp() + 30);
    let (token_a, _) = totp::create_challenge(&pool, admin.id, admin.tenant_id, "local_admin")
        .await
        .expect("first challenge");
    let (token_b, _) = totp::create_challenge(&pool, admin.id, admin.tenant_id, "local_admin")
        .await
        .expect("second challenge");

    let settings = Config::test_default(ServiceRole::Api).auth.totp;
    let (first, second) = tokio::join!(
        totp::complete_challenge(&pool, &token_a, &code, &settings),
        totp::complete_challenge(&pool, &token_b, &code, &settings)
    );
    assert!(
        first.is_ok() ^ second.is_ok(),
        "exactly one challenge must succeed"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn break_glass_reset_audits_without_user_actor_and_clears_mfa(pool: PgPool) {
    let admin = bootstrap_local_admin(&pool, "default", "Default", USERNAME, PASSWORD)
        .await
        .expect("bootstrap");
    let app = router(AppState::with_db(pool.clone()));
    let _ = bootstrap_and_enable_totp(&app).await;

    totp::break_glass_reset(&pool, "default", USERNAME, "lost device")
        .await
        .expect("break glass reset");
    let audit: (Option<uuid::Uuid>, Value) = sqlx::query_as(
        "SELECT actor_user_id, metadata FROM audit_log \
         WHERE action = 'user.totp_reset' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("audit row");
    assert!(audit.0.is_none());
    assert_eq!(audit.1["source"], "break_glass");
    assert_eq!(audit.1["reason"], "lost device");

    let response = login(&app).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["user"]["id"], admin.id.to_string());
    assert!(body["mfaRequired"].is_null());

    let other = bootstrap_local_admin(&pool, "other", "Other", "other.admin", "other-password")
        .await
        .expect("other tenant");
    let error = totp::admin_reset(&pool, admin.id, other.tenant_id, admin.id, "cross tenant")
        .await
        .expect_err("cross-tenant reset must fail");
    assert!(matches!(error, totp::TotpError::NotFound));
}
