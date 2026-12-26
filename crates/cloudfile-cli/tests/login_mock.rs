use std::{
    fs,
    process::{Command, Output, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};
use uuid::Uuid;

const BIN: &str = env!("CARGO_BIN_EXE_cloudfile-cli");

#[derive(Clone, Default)]
struct MockState {
    polls: Arc<AtomicUsize>,
    last_authorization: Arc<Mutex<Option<String>>>,
}

async fn auth_me(State(state): State<MockState>, headers: HeaderMap) -> Response {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    *state.last_authorization.lock().unwrap() = authorization.clone();
    if authorization.as_deref() == Some("Bearer bad-token") {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": {"code": "invalid_credentials", "message": "invalid token"}})),
        )
            .into_response();
    }
    Json(json!({
        "user": {
            "id": Uuid::now_v7(),
            "tenantId": Uuid::now_v7(),
            "displayName": "Mock User",
            "email": "mock@example.com",
            "status": "active",
            "isPlatformAdmin": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        },
        "method": "api_token",
        "sessionId": null,
        "emergencyModeId": null,
        "apiScopes": ["spaces:read", "spaces:write"],
        "apiTokenExpiresAt": "2027-01-25T00:00:00Z"
    }))
    .into_response()
}

async fn device_authorize() -> Json<Value> {
    Json(json!({
        "deviceCode": "dc_mock_device_code",
        "userCode": "ABCD-EFGH",
        "verificationUri": "http://127.0.0.1/device",
        "verificationUriComplete": "http://127.0.0.1/device?user_code=ABCD-EFGH",
        "expiresIn": 60,
        "interval": 1
    }))
}

async fn device_token(State(state): State<MockState>) -> Response {
    let poll = state.polls.fetch_add(1, Ordering::SeqCst);
    if poll == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": "authorization_pending", "message": "pending"}})),
        )
            .into_response();
    }
    Json(json!({
        "token": "cf_device_token",
        "tokenType": "Bearer",
        "expiresAt": "2027-01-25T00:00:00Z",
        "scopes": ["spaces:read", "spaces:write"],
        "tokenPrefix": "cf_device_",
        "name": "cloudfile-cli (test)"
    }))
    .into_response()
}

fn spawn_mock(router: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock");
    listener.set_nonblocking(true).expect("nonblocking");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).expect("tokio listener");
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{addr}"), handle)
}

fn run_cli(args: &[&str], envs: &[(&str, &str)]) -> Output {
    Command::new(BIN)
        .args(args)
        .env_remove("CLOUDFILE_API_TOKEN")
        .env_remove("CLOUDFILE_API_URL")
        .env_remove("CLOUDFILE_CONFIG")
        .env_remove("CLOUDFILE_PROFILE")
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run CLI")
}

fn temp_config() -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("cloudfile-cli-login-{}", Uuid::now_v7()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    (dir, path)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn token_login_verifies_saves_0600_and_logout_clears() {
    let state = MockState::default();
    let router = Router::new()
        .route("/api/v1/auth/me", axum::routing::get(auth_me))
        .with_state(state.clone());
    let (url, handle) = spawn_mock(router);
    let (dir, config_path) = temp_config();
    let config = config_path.to_string_lossy().to_string();

    let output = run_cli(
        &[
            "--config",
            &config,
            "--json",
            "login",
            "--api-url",
            &url,
            "--token",
            "good-token",
        ],
        &[],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("good-token"));
    let value: Value = serde_json::from_str(&stdout).expect("login JSON");
    assert_eq!(value["profile"], "default");
    assert_eq!(value["apiUrl"], url);
    assert_eq!(value["user"]["displayName"], "Mock User");
    assert_eq!(
        state.last_authorization.lock().unwrap().as_deref(),
        Some("Bearer good-token")
    );

    let saved: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    assert_eq!(saved["default_profile"], "default");
    assert_eq!(saved["profiles"]["default"]["api_url"], url);
    assert_eq!(saved["profiles"]["default"]["token"], "good-token");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&config_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // A rejected token must not overwrite the stored credential.
    let output = run_cli(
        &[
            "--config",
            &config,
            "login",
            "--api-url",
            &url,
            "--token",
            "bad-token",
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(3));
    let saved: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    assert_eq!(saved["profiles"]["default"]["token"], "good-token");

    // A second profile preserves the default profile.
    let output = run_cli(
        &[
            "--config",
            &config,
            "--profile",
            "work",
            "--json",
            "login",
            "--api-url",
            &url,
            "--token",
            "work-token",
        ],
        &[],
    );
    assert!(output.status.success());
    let saved: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    assert_eq!(saved["default_profile"], "default");
    assert_eq!(saved["profiles"]["work"]["token"], "work-token");

    let output = run_cli(&["--config", &config, "--json", "logout"], &[]);
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["profile"], "default");
    assert_eq!(value["loggedOut"], true);
    let saved: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    assert_eq!(saved["profiles"]["default"]["api_url"], url);
    assert!(saved["profiles"]["default"].get("token").is_none());

    handle.abort();
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device_login_polls_and_saves_verified_token() {
    let state = MockState::default();
    let router = Router::new()
        .route("/api/v1/auth/device/authorize", post(device_authorize))
        .route("/api/v1/auth/device/token", post(device_token))
        .route("/api/v1/auth/me", axum::routing::get(auth_me))
        .with_state(state.clone());
    let (url, handle) = spawn_mock(router);
    let (dir, config_path) = temp_config();
    let config = config_path.to_string_lossy().to_string();

    let output = run_cli(
        &[
            "--config",
            &config,
            "--json",
            "login",
            "--api-url",
            &url,
            "--no-browser",
            "--client-name",
            "cloudfile-cli (test)",
        ],
        &[],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("http://127.0.0.1/device?user_code=ABCD-EFGH"));
    assert!(stderr.contains("ABCD-EFGH"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("cf_device_token"));
    assert!(state.polls.load(Ordering::SeqCst) >= 2);
    assert_eq!(
        state.last_authorization.lock().unwrap().as_deref(),
        Some("Bearer cf_device_token")
    );
    let saved: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    assert_eq!(saved["profiles"]["default"]["token"], "cf_device_token");
    assert_eq!(saved["profiles"]["default"]["api_url"], url);

    handle.abort();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn shell_rejects_non_tty_stdin() {
    let (dir, config_path) = temp_config();
    let config = config_path.to_string_lossy().to_string();
    let output = run_cli(&["--config", &config, "shell"], &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("requires a terminal"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::remove_dir_all(dir);
}
