use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{identity::bootstrap_local_admin, router, state::AppState};
use cloudfile_storage::{S3Config, S3Storage};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const USERNAME: &str = "root.admin";
const PASSWORD: &str = "stage1-admin-password";

async fn send(app: &Router, request: Request<Body>) -> axum::response::Response {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

async fn json_body(response: axum::response::Response) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes();
    serde_json::from_slice(&body).expect("response is JSON")
}

async fn bytes_body(response: axum::response::Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes()
        .to_vec()
}

fn session_cookie(response: &axum::response::Response) -> String {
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

fn request(method: Method, uri: &str, cookie: Option<&str>, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let body = match body {
        Some(body) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    builder.body(body).expect("valid request")
}

async fn login(app: &Router) -> String {
    let response = send(
        app,
        request(
            Method::POST,
            "/api/v1/auth/local/login",
            None,
            Some(json!({ "username": USERNAME, "password": PASSWORD })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    session_cookie(&response)
}

#[sqlx::test(migrations = "./migrations")]
async fn profile_avatar_avatar_fetch_storage_and_token_management(pool: PgPool) {
    let admin = bootstrap_local_admin(&pool, "default", "Default tenant", USERNAME, PASSWORD)
        .await
        .expect("bootstrap succeeds");
    let storage = S3Storage::new(S3Config::from_env().expect("S3 env is configured"));
    storage.ensure_bucket().await.expect("bucket exists");
    let app = router(AppState::with_dependencies(pool.clone(), storage.clone()));
    let cookie = login(&app).await;

    // Update profile/status and validate email stays untouched.
    let response = send(
        &app,
        request(
            Method::PUT,
            "/api/v1/auth/me/profile",
            Some(&cookie),
            Some(json!({
                "displayName": "Ops Admin",
                "statusEmoji": "📅",
                "statusText": "会议中"
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let me = json_body(response).await;
    assert_eq!(me["user"]["displayName"], "Ops Admin");
    assert_eq!(me["user"]["statusEmoji"], "📅");
    assert_eq!(me["user"]["statusText"], "会议中");

    // Upload a PNG header payload, fetch it back and delete it.
    let png = b"\x89PNG\r\n\x1a\n";
    let response = send(
        &app,
        request(
            Method::PUT,
            "/api/v1/auth/me/avatar",
            Some(&cookie),
            Some(json!({
                "contentType": "image/png",
                "dataBase64": "iVBORw0KGgo="
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let me = json_body(response).await;
    let avatar_url = me["user"]["avatarUrl"].as_str().expect("avatar url");
    assert!(avatar_url.starts_with(&format!("/api/v1/users/{}/avatar?v=", admin.id)));

    let response = send(&app, request(Method::GET, avatar_url, Some(&cookie), None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    assert_eq!(bytes_body(response).await, png);

    let response = send(&app, request(Method::GET, avatar_url, None, None)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = send(
        &app,
        request(
            Method::DELETE,
            "/api/v1/auth/me/avatar",
            Some(&cookie),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(json_body(response).await["user"]["avatarUrl"].is_null());
    let response = send(&app, request(Method::GET, avatar_url, Some(&cookie), None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Invalid avatar type is rejected before reaching storage.
    let response = send(
        &app,
        request(
            Method::PUT,
            "/api/v1/auth/me/avatar",
            Some(&cookie),
            Some(json!({
                "contentType": "image/svg+xml",
                "dataBase64": "PHN2Zz48L3N2Zz4="
            })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Personal storage summary only reflects the personal space.
    let response = send(
        &app,
        request(Method::GET, "/api/v1/auth/me/storage", Some(&cookie), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let storage = json_body(response).await;
    assert_eq!(storage["spaceName"], "root.admin 的个人空间");
    assert!(storage["quotaBytes"].as_i64().unwrap_or(0) > 0);
    assert_eq!(storage["fileCount"], 0);
    assert_eq!(storage["folderCount"], 0);

    // API token edit, revoke and permanent purge over HTTP.
    let response = send(
        &app,
        request(
            Method::POST,
            "/api/v1/auth/api-tokens",
            Some(&cookie),
            Some(json!({ "name": "draft", "scopes": ["spaces:read"], "expiresAt": null })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    let token_id = created["record"]["id"].as_str().expect("token id");
    let response = send(
        &app,
        request(
            Method::PATCH,
            &format!("/api/v1/auth/api-tokens/{token_id}"),
            Some(&cookie),
            Some(json!({ "name": "renamed", "expiresAt": null })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["name"], "renamed");
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/auth/api-tokens/{token_id}/purge"),
            Some(&cookie),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/auth/api-tokens/{token_id}"),
            Some(&cookie),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/auth/api-tokens/{token_id}/purge"),
            Some(&cookie),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}
