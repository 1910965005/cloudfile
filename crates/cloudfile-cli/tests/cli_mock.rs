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

const F4_NODE_ID: &str = "019b0000-0000-7000-8000-000000000401";

async fn f4_file() -> Json<Value> {
    Json(json!({
        "id": F4_NODE_ID,
        "tenantId": "019b0000-0000-7000-8000-000000000001",
        "spaceId": "019b0000-0000-7000-8000-000000000101",
        "parentId": null,
        "name": "note.txt",
        "sizeBytes": 0,
        "contentType": "text/plain",
        "blobId": null,
        "createdBy": null,
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    }))
}

async fn f4_search() -> Json<Value> {
    Json(json!({
        "items": [{
            "kind": "file",
            "nodeId": F4_NODE_ID,
            "name": "report.txt",
            "spaceId": "019b0000-0000-7000-8000-000000000101",
            "spaceName": "Mock Space",
            "parentId": null,
            "sizeBytes": 12,
            "contentType": "text/plain",
            "createdBy": null,
            "createdByName": null,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-02T00:00:00Z",
            "tags": [
                {"id": "019b0000-0000-7000-8000-000000000501", "name": "work", "color": null, "spaceId": "019b0000-0000-7000-8000-000000000101", "ownerUserId": null},
                {"id": "019b0000-0000-7000-8000-000000000502", "name": "mine", "color": null, "spaceId": null, "ownerUserId": "019b0000-0000-7000-8000-000000000010"}
            ],
            "favorite": true,
            "commentCount": 2,
            "matchedFields": ["name", "comment"],
            "commentSnippet": "needle in comment"
        }],
        "total": 1,
        "limit": 50,
        "offset": 0
    }))
}

async fn f4_favorites() -> Json<Value> {
    Json(json!({
        "items": [{
            "kind": "file",
            "nodeId": F4_NODE_ID,
            "name": "report.txt",
            "spaceId": "019b0000-0000-7000-8000-000000000101",
            "spaceName": "Mock Space",
            "parentId": null,
            "sizeBytes": 12,
            "contentType": "text/plain",
            "favoritedAt": "2026-01-03T00:00:00Z",
            "updatedAt": "2026-01-02T00:00:00Z"
        }],
        "total": 1,
        "limit": 100,
        "offset": 0
    }))
}

async fn f4_comments() -> Json<Value> {
    Json(json!({
        "items": [{
            "id": "019b0000-0000-7000-8000-000000000601",
            "nodeId": F4_NODE_ID,
            "authorId": "019b0000-0000-7000-8000-000000000010",
            "authorName": "Mock User",
            "body": "first line\nsecond line with a long body that should stay on one line in tables",
            "editedAt": "2026-01-04T00:00:00Z",
            "createdAt": "2026-01-03T00:00:00Z",
            "updatedAt": "2026-01-04T00:00:00Z"
        }],
        "total": 1,
        "limit": 100,
        "offset": 0
    }))
}

async fn f4_personal_tags() -> Json<Value> {
    Json(json!([{
        "id": "019b0000-0000-7000-8000-000000000502",
        "tenantId": "019b0000-0000-7000-8000-000000000001",
        "spaceId": null,
        "ownerUserId": "019b0000-0000-7000-8000-000000000010",
        "name": "mine",
        "color": "#0f6cbd",
        "createdBy": "019b0000-0000-7000-8000-000000000010",
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    }]))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f4_cli_detail_json_tables_and_validation() {
    let state = MockState::default();
    let router = Router::new()
        .route("/api/v1/auth/me", get(auth_me))
        .route("/api/v1/search", get(f4_search))
        .route("/api/v1/favorites", get(f4_favorites))
        .route("/api/v1/tags/personal", get(f4_personal_tags))
        .route("/api/v1/files/{file_id}", get(f4_file))
        .route("/api/v1/nodes/{node_id}/comments", get(f4_comments))
        .with_state(state);
    let (url, handle) = spawn_mock(router);
    let envs = [
        ("CLOUDFILE_API_URL", url.as_str()),
        ("CLOUDFILE_API_TOKEN", "good-token"),
    ];

    // Search: default human output stays concise; --detail appends F3 fields; --json is the raw payload.
    let default_search = run_cli(&["search", "report"], &envs, None);
    assert!(
        default_search.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&default_search.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&default_search.stdout).trim(),
        "file report.txt"
    );
    let json_search = run_cli(&["--json", "search", "report"], &envs, None);
    assert!(json_search.status.success());
    let raw_search: Value = serde_json::from_slice(&json_search.stdout).expect("raw search json");
    assert_eq!(raw_search["items"][0]["tags"][1]["name"], "mine");
    assert_eq!(
        raw_search["items"][0]["commentSnippet"],
        "needle in comment"
    );

    let detail_search = run_cli(&["--detail", "search", "report"], &envs, None);
    assert!(detail_search.status.success());
    let detail_text = String::from_utf8_lossy(&detail_search.stdout);
    assert!(detail_text.contains("MATCHED"));
    assert!(detail_text.contains("TAGS"));
    assert!(detail_text.contains("FAVORITE"));
    assert!(detail_text.contains("COMMENTS"));
    assert!(detail_text.contains("SNIPPET"));
    assert!(detail_text.contains("name,comment"));
    assert!(detail_text.contains("work,mine"));
    assert!(detail_text.contains("yes"));
    assert!(detail_text.contains("needle in comment"));

    // Favorites: default columns stay stable, --detail adds timestamps.
    let favorites_default = run_cli(&["favorites", "list"], &envs, None);
    assert!(favorites_default.status.success());
    let default_text = String::from_utf8_lossy(&favorites_default.stdout);
    assert!(default_text.contains("KIND"));
    assert!(!default_text.contains("FAVORITED"));
    assert!(default_text.contains("report.txt"));
    let favorites_detail = run_cli(&["--detail", "favorites", "list"], &envs, None);
    assert!(favorites_detail.status.success());
    let detail_text = String::from_utf8_lossy(&favorites_detail.stdout);
    assert!(detail_text.contains("FAVORITED"));
    assert!(detail_text.contains("2026-01-03T00:00:00Z"));
    let favorites_json = run_cli(&["--json", "favorites", "list"], &envs, None);
    assert!(favorites_json.status.success());
    let raw_favorites: Value =
        serde_json::from_slice(&favorites_json.stdout).expect("raw favorites json");
    assert_eq!(raw_favorites["items"][0]["nodeId"], F4_NODE_ID);

    // Comments: multiline bodies are single-line in tables; --detail adds edited time.
    let comments_default = run_cli(&["comments", "list", F4_NODE_ID], &envs, None);
    assert!(
        comments_default.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&comments_default.stderr)
    );
    let comments_text = String::from_utf8_lossy(&comments_default.stdout);
    assert!(comments_text.contains("BODY"));
    assert!(!comments_text.contains("EDITED"));
    assert!(comments_text.contains("first line second line"));
    assert_eq!(comments_text.lines().count(), 2);
    let comments_detail = run_cli(&["--detail", "comments", "list", F4_NODE_ID], &envs, None);
    assert!(comments_detail.status.success());
    let comments_detail_text = String::from_utf8_lossy(&comments_detail.stdout);
    assert!(comments_detail_text.contains("EDITED"));
    assert!(comments_detail_text.contains("2026-01-04T00:00:00Z"));

    // Tags: default table columns stay stable; --detail adds scope/space/owner.
    let tags_default = run_cli(&["tags", "list-personal"], &envs, None);
    assert!(tags_default.status.success());
    let tags_text = String::from_utf8_lossy(&tags_default.stdout);
    assert!(tags_text.contains("ID"));
    assert!(tags_text.contains("mine"));
    assert!(!tags_text.contains("SCOPE"));
    let tags_detail = run_cli(&["--detail", "tags", "list-personal"], &envs, None);
    assert!(tags_detail.status.success());
    let tags_detail_text = String::from_utf8_lossy(&tags_detail.stdout);
    assert!(tags_detail_text.contains("SCOPE"));
    assert!(tags_detail_text.contains("personal"));

    // Missing group flags fail locally with usage exit code.
    let set_node = run_cli(&["tags", "set-node", F4_NODE_ID], &envs, None);
    assert_eq!(set_node.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&set_node.stderr).contains("requires --space-tags"));

    // Help documents the clear-color and group-flag semantics.
    let help = run_cli(&["tags", "update", "--help"], &[], None);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("empty string to clear"));
    let help_set = run_cli(&["tags", "set-node", "--help"], &[], None);
    assert!(help_set.status.success());
    assert!(String::from_utf8_lossy(&help_set.stdout).contains("--personal-tags"));

    handle.abort();
}
