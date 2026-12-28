use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use chrono::Utc;
use cloudfile::{identity::bootstrap_local_admin, router, state::AppState, totp};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const VALID_KEY: &str = "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=";
const OTHER_KEY: &str = "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDI=";

#[sqlx::test(migrations = "./migrations")]
async fn startup_key_validation_and_disabled_bypass(pool: PgPool) {
    // This file intentionally has one test because it mutates process env.
    unsafe {
        std::env::set_var("CLOUDFILE_TOTP_ENABLED", "true");
        std::env::remove_var("CLOUDFILE_TOTP_ENCRYPTION_KEY");
    }
    let missing = totp::validate_startup(&pool)
        .await
        .expect_err("missing key must fail startup");
    assert!(missing.contains("CLOUDFILE_TOTP_ENCRYPTION_KEY"));
    assert!(!totp::configured());

    unsafe {
        std::env::set_var("CLOUDFILE_TOTP_ENCRYPTION_KEY", VALID_KEY);
    }
    assert!(totp::configured());
    totp::validate_startup(&pool)
        .await
        .expect("valid key must pass startup");

    let admin = bootstrap_local_admin(&pool, "default", "Default", "config.admin", "password-123")
        .await
        .expect("bootstrap");
    let (secret, _, _) = totp::setup(&pool, admin.id, admin.tenant_id, "config.admin")
        .await
        .expect("setup");
    let code = totp::current_code_for_test(&secret, Utc::now().timestamp());
    totp::enable(&pool, admin.id, &code)
        .await
        .expect("enable");

    unsafe {
        std::env::set_var("CLOUDFILE_TOTP_ENCRYPTION_KEY", OTHER_KEY);
    }
    let mismatch = totp::validate_startup(&pool)
        .await
        .expect_err("changed key must fail startup");
    assert!(mismatch.contains("cannot decrypt"));

    unsafe {
        std::env::set_var("CLOUDFILE_TOTP_ENABLED", "false");
        std::env::set_var("CLOUDFILE_TOTP_ENCRYPTION_KEY", VALID_KEY);
    }
    totp::validate_startup(&pool)
        .await
        .expect("disabled feature skips key validation");
    assert!(!totp::is_enabled(&pool, admin.id).await.expect("status"));
    let app = router(AppState::with_db(pool));
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/capabilities")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let capabilities: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(capabilities["totpEnabled"], false);

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/local/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "username": "config.admin", "password": "password-123" }).to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let login: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(login["user"]["id"], admin.id.to_string());
    assert!(login["mfaRequired"].is_null());
}
