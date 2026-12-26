use std::{
    fs,
    io::Write,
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
    routing::get,
};
use serde_json::{Value, json};
use uuid::Uuid;

const BIN: &str = env!("CARGO_BIN_EXE_cloudfile-cli");

#[derive(Clone, Default)]
struct MockState {
    attempts: Arc<AtomicUsize>,
    last_authorization: Arc<Mutex<Option<String>>>,
    auth_requests: Arc<AtomicUsize>,
}

async fn auth_me(State(state): State<MockState>, headers: HeaderMap) -> Response {
    state.auth_requests.fetch_add(1, Ordering::SeqCst);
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
            "email": null,
            "status": "active",
            "isPlatformAdmin": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        },
        "method": "api_token",
        "sessionId": null,
        "emergencyModeId": null
    }))
    .into_response()
}

async fn flaky_spaces(State(state): State<MockState>) -> Response {
    let attempt = state.attempts.fetch_add(1, Ordering::SeqCst);
    if attempt == 0 {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, "0")],
            Json(json!({"error": {"code": "server_busy", "message": "try again"}})),
        )
            .into_response();
    }
    Json(json!([{
        "id": Uuid::now_v7(),
        "tenantId": Uuid::now_v7(),
        "name": "Mock Space",
        "description": "",
        "kind": "personal",
        "ownerUserId": null,
        "teamId": null,
        "role": "owner",
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    }]))
    .into_response()
}

async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": {"code": "not_found", "message": "resource not found"}})),
    )
        .into_response()
}

async fn conflict() -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({"error": {"code": "conflict", "message": "name exists"}})),
    )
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

fn run_cli(args: &[&str], envs: &[(&str, &str)], stdin: Option<&str>) -> Output {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env_remove("CLOUDFILE_API_TOKEN")
        .env_remove("CLOUDFILE_API_URL")
        .env_remove("CLOUDFILE_CONFIG")
        .env_remove("CLOUDFILE_PROFILE")
        .envs(envs.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().expect("spawn CLI");
    if let Some(stdin) = stdin {
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(stdin.as_bytes())
            .expect("write stdin");
    }
    child.wait_with_output().expect("CLI output")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retries_transient_failures_and_maps_exit_codes() {
    let state = MockState::default();
    let router = Router::new()
        .route("/api/v1/auth/me", get(auth_me))
        .route("/api/v1/spaces", get(flaky_spaces))
        .route("/api/v1/search", get(conflict))
        .with_state(state.clone());
    let (url, handle) = spawn_mock(router);
    let envs = [
        ("CLOUDFILE_API_URL", url.as_str()),
        ("CLOUDFILE_API_TOKEN", "good-token"),
    ];

    // GET retries a transient 503 (with Retry-After) then succeeds.
    let output = run_cli(&["--json", "--retries", "2", "spaces"], &envs, None);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).expect("json spaces");
    assert_eq!(value[0]["name"], "Mock Space");
    assert_eq!(state.attempts.load(Ordering::SeqCst), 2);

    // Authentication failure -> exit code 3, stdout stays clean.
    let bad_envs = [
        ("CLOUDFILE_API_URL", url.as_str()),
        ("CLOUDFILE_API_TOKEN", "bad-token"),
    ];
    let output = run_cli(&["--json", "whoami"], &bad_envs, None);
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("http 401"), "stderr: {stderr}");
    assert!(stderr.contains("invalid_credentials"), "stderr: {stderr}");

    // Conflict -> exit code 5.
    let output = run_cli(&["--json", "search", "hello"], &envs, None);
    assert_eq!(output.status.code(), Some(5));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("name exists"));

    // Not found -> exit code 4.
    let output = run_cli(
        &["--json", "ls", "00000000-0000-7000-8000-000000000000"],
        &envs,
        None,
    );
    // /api/v1/spaces/{id} is not mocked -> Axum 404; final mapping is 4.
    assert_eq!(output.status.code(), Some(4));

    // Unreachable endpoint -> exit code 6 (timeout/network).
    let unreachable = [
        ("CLOUDFILE_API_URL", "http://127.0.0.1:1"),
        ("CLOUDFILE_API_TOKEN", "good-token"),
    ];
    let output = run_cli(
        &["--json", "--retries", "0", "--timeout", "1", "whoami"],
        &unreachable,
        None,
    );
    assert_eq!(output.status.code(), Some(6));
    assert!(output.stdout.is_empty());

    handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn config_profile_precedence_and_stdin_token() {
    let state = MockState::default();
    let router = Router::new()
        .route("/api/v1/auth/me", get(auth_me))
        .route("/api/v1/spaces", get(not_found))
        .with_state(state.clone());
    let (url, handle) = spawn_mock(router);
    let dir = std::env::temp_dir().join(format!("cloudfile-cli-mock-{}", Uuid::now_v7()));
    fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.json");
    let config = config_path.to_string_lossy().to_string();

    // Store token in config; subsequent commands use it.
    let output = run_cli(
        &[
            "--config",
            &config,
            "--api-url",
            &url,
            "--token",
            "config-token",
            "--json",
            "config",
            "set",
            "--make-default",
        ],
        &[],
        None,
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("config-token"));
    let output = run_cli(&["--config", &config, "--json", "whoami"], &[], None);
    assert!(output.status.success());
    assert_eq!(
        state.last_authorization.lock().unwrap().as_deref(),
        Some("Bearer config-token")
    );

    // --token overrides the config file.
    let output = run_cli(
        &[
            "--config",
            &config,
            "--token",
            "temp-token",
            "--json",
            "whoami",
        ],
        &[],
        None,
    );
    assert!(output.status.success());
    assert_eq!(
        state.last_authorization.lock().unwrap().as_deref(),
        Some("Bearer temp-token")
    );

    // Environment variable overrides the config file.
    let output = run_cli(
        &["--config", &config, "--json", "whoami"],
        &[("CLOUDFILE_API_TOKEN", "env-token")],
        None,
    );
    assert!(output.status.success());
    assert_eq!(
        state.last_authorization.lock().unwrap().as_deref(),
        Some("Bearer env-token")
    );

    // --token-stdin is an explicit override suitable for scripts/CI.
    let output = run_cli(
        &["--config", &config, "--token-stdin", "--json", "whoami"],
        &[],
        Some("stdin-token\n"),
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        state.last_authorization.lock().unwrap().as_deref(),
        Some("Bearer stdin-token")
    );

    // Config get masks the token and never prints plaintext.
    let output = run_cli(&["--config", &config, "--json", "config", "get"], &[], None);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(!text.contains("config-token"));
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["tokenSet"], true);

    // Path discovery failure propagates a useful exit code and message.
    let missing = run_cli(
        &["--json", "ls", "Mock Space"],
        &[
            ("CLOUDFILE_API_URL", url.as_str()),
            ("CLOUDFILE_API_TOKEN", "good-token"),
        ],
        None,
    );
    assert_eq!(missing.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("resource not found"));

    handle.abort();
}
