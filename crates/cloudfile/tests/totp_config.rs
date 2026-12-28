use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use chrono::Utc;
use cloudfile::{
    config::{Config, ConfigSource, SecretString, ServiceRole, TotpSettings},
    identity::bootstrap_local_admin,
    router,
    state::AppState,
    totp,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const VALID_KEY: &str = "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=";
const OTHER_KEY: &str = "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDI=";

fn totp_settings(enabled: bool, key: Option<&str>) -> TotpSettings {
    TotpSettings {
        enabled,
        encryption_key: key.map(SecretString::new),
        issuer: "cloudfile".to_owned(),
        window: 1,
    }
}

fn config_with_totp(enabled: bool, key: Option<&str>) -> Config {
    let source = ConfigSource::new()
        .set(
            "CLOUDFILE_DATABASE_URL",
            "postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile",
        )
        .set("CLOUDFILE_S3_ENDPOINT", "http://127.0.0.1:9000")
        .set("CLOUDFILE_S3_ACCESS_KEY_ID", "access")
        .set("CLOUDFILE_S3_SECRET_ACCESS_KEY", "secret")
        .set(
            "CLOUDFILE_TOTP_ENABLED",
            if enabled { "true" } else { "false" },
        )
        .set(
            "CLOUDFILE_TOTP_ENCRYPTION_KEY",
            key.unwrap_or(VALID_KEY),
        );
    Config::from_source(ServiceRole::Api, &source).expect("valid config")
}

#[sqlx::test(migrations = "./migrations")]
async fn startup_key_validation_and_disabled_bypass(pool: PgPool) {
    let missing_settings = totp_settings(true, None);
    let missing = totp::validate_startup(&pool, &missing_settings)
        .await
        .expect_err("missing key must fail startup");
    assert!(missing.contains("CLOUDFILE_TOTP_ENCRYPTION_KEY"));
    assert!(!totp::configured(&missing_settings));

    let valid_settings = totp_settings(true, Some(VALID_KEY));
    assert!(totp::configured(&valid_settings));
    totp::validate_startup(&pool, &valid_settings)
        .await
        .expect("valid key must pass startup");

    let admin = bootstrap_local_admin(&pool, "default", "Default", "config.admin", "password-123")
        .await
        .expect("bootstrap");
    let (secret, _, _) = totp::setup(
        &pool,
        admin.id,
        admin.tenant_id,
        "config.admin",
        &valid_settings,
    )
    .await
    .expect("setup");
    let code = totp::current_code_for_test(&secret, Utc::now().timestamp());
    totp::enable(&pool, admin.id, &code, &valid_settings)
        .await
        .expect("enable");

    let other_settings = totp_settings(true, Some(OTHER_KEY));
    let mismatch = totp::validate_startup(&pool, &other_settings)
        .await
        .expect_err("changed key must fail startup");
    assert!(mismatch.contains("cannot decrypt"));

    let disabled_settings = totp_settings(false, Some(VALID_KEY));
    totp::validate_startup(&pool, &disabled_settings)
        .await
        .expect("disabled feature skips key validation");
    assert!(!totp::is_enabled(&pool, admin.id, &disabled_settings)
        .await
        .expect("status"));

    let config = config_with_totp(false, Some(VALID_KEY));
    let app = router(AppState::from_config_parts(config, Some(pool), None));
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
