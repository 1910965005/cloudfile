use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use cloudfile::{
    config::{Config, ConfigSource, ServiceRole},
    openapi, router,
    state::AppState,
};
use http_body_util::BodyExt;
use tower::ServiceExt;

#[tokio::test]
async fn healthz_returns_service_status() {
    let response = router(AppState::new())
        .oneshot(
            Request::builder()
                .uri("/healthz")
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

    assert_eq!(json["status"], "ok");
    assert_eq!(json["service"], "cloudfile");
    assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn system_info_returns_uuid_v7_instance_id() {
    let response = router(AppState::new())
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/info")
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

    assert_eq!(json["name"], "cloudfile");
    assert_eq!(json["apiVersion"], "v1");

    let instance_id = json["instanceId"]
        .as_str()
        .expect("instanceId is a string")
        .parse::<uuid::Uuid>()
        .expect("instanceId is a UUID");
    assert_eq!(instance_id.get_version_num(), 7);
}

#[tokio::test]
async fn readiness_without_database_is_service_unavailable() {
    let response = router(AppState::new())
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
    assert_eq!(json["database"], "not_configured");
    assert_eq!(json["storage"], "not_configured");
}

#[tokio::test]
async fn capabilities_reports_webdav_shape_without_faking_enablement() {
    let response = router(AppState::new())
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/capabilities")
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
    assert_eq!(json["webdav"]["mountPath"], "/dav");
    assert_eq!(json["webdav"]["endpoints"]["me"], "/dav/me");
    assert_eq!(
        json["webdav"]["endpoints"]["spaces"],
        "/dav/spaces/{spaceId}"
    );
    assert!(json["webdav"]["enabled"].is_boolean());
    assert_eq!(json["rateLimitBackend"], "memory");
    assert_eq!(json["multiInstance"], false);
    assert_eq!(json["redisConfigured"], false);
}

#[tokio::test]
async fn capabilities_reports_configured_redis_rate_limit_mode() {
    let source = ConfigSource::new()
        .set(
            "CLOUDFILE_DATABASE_URL",
            "postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile",
        )
        .set("CLOUDFILE_S3_ENDPOINT", "http://127.0.0.1:9000")
        .set("CLOUDFILE_S3_ACCESS_KEY_ID", "access")
        .set("CLOUDFILE_S3_SECRET_ACCESS_KEY", "secret")
        .set("CLOUDFILE_TOTP_ENABLED", "false")
        .set("CLOUDFILE_REDIS_URL", "redis://:secret@127.0.0.1:6379/0")
        .set("CLOUDFILE_MULTI_INSTANCE", "true");
    let config = Config::from_source(ServiceRole::Api, &source).expect("valid config");
    let response = router(AppState::from_config_parts(config, None, None))
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/capabilities")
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
    assert_eq!(json["rateLimitBackend"], "redis");
    assert_eq!(json["multiInstance"], true);
    assert_eq!(json["redisConfigured"], true);
}

#[tokio::test]
async fn capabilities_uses_validated_dav_and_totp_config() {
    let source = ConfigSource::new()
        .set(
            "CLOUDFILE_DATABASE_URL",
            "postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile",
        )
        .set("CLOUDFILE_S3_ENDPOINT", "http://127.0.0.1:9000")
        .set("CLOUDFILE_S3_ACCESS_KEY_ID", "access")
        .set("CLOUDFILE_S3_SECRET_ACCESS_KEY", "secret")
        .set("CLOUDFILE_TOTP_ENABLED", "true")
        .set(
            "CLOUDFILE_TOTP_ENCRYPTION_KEY",
            "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=",
        )
        .set("CLOUDFILE_DAV_ENABLED", "true")
        .set("CLOUDFILE_DAV_MAX_UPLOAD_BYTES", "12345");
    let config = Config::from_source(ServiceRole::Api, &source).expect("valid config");
    let response = router(AppState::from_config_parts(config, None, None))
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/capabilities")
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
    assert_eq!(json["webdav"]["enabled"], true);
    assert_eq!(json["webdav"]["maxUploadBytes"], 12345);
    assert_eq!(json["totpEnabled"], true);
    assert_eq!(json["totpConfigured"], true);
}

#[test]
fn openapi_contract_contains_system_endpoints() {
    let spec = serde_json::to_value(openapi::openapi_spec()).expect("spec serializes");

    assert!(
        spec["openapi"]
            .as_str()
            .is_some_and(|version| version.starts_with("3.1"))
    );
    assert!(spec["paths"]["/healthz"]["get"].is_object());
    assert!(spec["paths"]["/readyz"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/system/info"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/system/capabilities"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/auth/config"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/auth/local/login"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/auth/me"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/auth/oidc/{slug}/callback"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/auth/api-tokens"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/admin/emergency-mode"]["post"].is_object());
    assert!(spec["components"]["schemas"]["AuthMeResponse"].is_object());
    assert!(spec["components"]["schemas"]["ErrorResponse"].is_object());
    assert!(spec["paths"]["/api/v1/spaces"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/teams"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/spaces/{space_id}/folders"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/folders/{folder_id}"]["patch"].is_object());
    assert!(spec["paths"]["/api/v1/files/{file_id}"]["get"].is_object());
    assert!(
        spec["paths"]["/api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}"]["put"]
            .is_object()
    );
    assert!(spec["paths"]["/api/v1/spaces/{space_id}/uploads"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/uploads/{upload_id}"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/uploads/{upload_id}"]["delete"].is_object());
    assert!(spec["paths"]["/api/v1/uploads/{upload_id}/content"]["put"].is_object());
    assert!(spec["paths"]["/api/v1/uploads/{upload_id}/content/presign"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/uploads/{upload_id}/parts"]["get"].is_object());
    assert!(
        spec["paths"]["/api/v1/uploads/{upload_id}/parts/{part_number}/presign"]["post"]
            .is_object()
    );
    assert!(spec["paths"]["/api/v1/uploads/{upload_id}/parts/{part_number}"]["put"].is_object());
    assert!(spec["paths"]["/api/v1/uploads/{upload_id}/complete"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/files/{file_id}/download"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/files/{file_id}/content"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/admin/ops/summary"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/public/shares/{token}/unlock"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/public/shares/{token}/manifest"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/public/shares/{token}/download"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/directory/users"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/directory/teams"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/spaces/{space_id}/members"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/share-links/{link_id}"]["delete"].is_object());
    assert!(spec["paths"]["/api/v1/copy-jobs/{job_id}"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/trash/batches/{batch_id}"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/nodes/{node_id}/grants"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/nodes/{node_id}/share-links"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/trash/{node_id}/restore"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/trash/{node_id}"]["delete"].is_object());
    assert!(spec["paths"]["/api/v1/search"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/activity"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/webhooks"]["post"].is_object());
    assert!(spec["components"]["schemas"]["PublicShareUnlockResponse"].is_object());
    assert!(spec["components"]["schemas"]["PublicManifestDto"].is_object());
    assert!(spec["components"]["schemas"]["DirectoryUserDto"].is_object());
    assert!(spec["components"]["schemas"]["SpaceMemberDto"].is_object());
    assert!(spec["components"]["schemas"]["PublicLinkItemDto"].is_object());
    assert!(spec["paths"]["/api/v1/files/{file_id}/preview/{variant}"]["get"].is_object());
    assert!(spec["paths"]["/api/v1/files/{file_id}/preview/{variant}/status"]["get"].is_object());
    assert!(spec["components"]["schemas"]["SpaceDto"].is_object());
    assert!(spec["components"]["schemas"]["EntryDto"].is_object());
    assert!(spec["components"]["schemas"]["UploadSessionDto"].is_object());
    assert!(spec["components"]["schemas"]["CompleteUploadResponse"].is_object());
    assert!(spec["components"]["schemas"]["PresignedUploadDto"].is_object());
    assert!(spec["components"]["schemas"]["PresignContentRequest"].is_object());
    assert!(spec["components"]["schemas"]["PresignPartRequest"].is_object());
    assert!(spec["components"]["schemas"]["DownloadRequest"].is_object());
    assert!(spec["components"]["schemas"]["DownloadTicketDto"].is_object());
    assert!(spec["components"]["schemas"]["OpsSummaryResponse"].is_object());
    assert!(spec["components"]["schemas"]["PreviewStatusDto"].is_object());
    assert!(spec["components"]["schemas"]["SyncSnapshotResponse"].is_object());
    assert!(spec["components"]["schemas"]["SyncChangesResponse"].is_object());
}
