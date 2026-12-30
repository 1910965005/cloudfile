//! Golden compatibility fixtures for CLI external surfaces.
//!
//! Covers help, default/--detail/--json output, exit codes, config/token
//! precedence, shell non-TTY behavior and sync v2 status/watch output.
//! Dynamic paths are normalized to `<DIR>` placeholders.

use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_cloudfile-cli");
const USER_ID: &str = "11111111-1111-7111-8111-111111111111";
const TENANT_ID: &str = "11111111-1111-7111-8111-111111111112";
const SPACE_ID: &str = "22222222-2222-7222-8222-222222222222";
const TEAM_ID: &str = "33333333-3333-7333-8333-333333333333";

const HELP: &str = include_str!("golden/help.txt");
const WHOAMI_JSON: &str = include_str!("golden/whoami.json");
const WHOAMI_DEFAULT: &str = include_str!("golden/whoami_default.txt");
const SPACES_JSON: &str = include_str!("golden/spaces.json");
const SPACES_DEFAULT: &str = include_str!("golden/spaces_default.txt");
const SPACES_DETAIL: &str = include_str!("golden/spaces_detail.txt");
const CONFIG_PRIORITY: &str = include_str!("golden/config_priority.txt");
const EXIT_CODES: &str = include_str!("golden/exit_codes.txt");
const SHELL_NON_TTY: &str = include_str!("golden/shell_non_tty.txt");
const SYNC_STATE_V2: &str = include_str!("golden/sync_state_v2.json");
const SYNC_STATUS: &str = include_str!("golden/sync_status.json");
const SYNC_WATCH_ONCE: &str = include_str!("golden/sync_watch_once.json");

#[derive(Clone, Default)]
struct GoldenState {
    authorizations: Arc<Mutex<Vec<String>>>,
}

fn record_auth(state: &GoldenState, headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    if let Some(value) = &value {
        state.authorizations.lock().unwrap().push(value.clone());
    }
    value
}

async fn auth_me(State(state): State<GoldenState>, headers: HeaderMap) -> Response {
    let authorization = record_auth(&state, &headers);
    if authorization.as_deref() == Some("Bearer bad-token") {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": {"code": "invalid_credentials", "message": "invalid token"}})),
        )
            .into_response();
    }
    Json(json!({
        "user": {
            "id": USER_ID,
            "tenantId": TENANT_ID,
            "displayName": "Golden User",
            "email": "golden@example.com",
            "status": "active",
            "isPlatformAdmin": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        },
        "method": "api_token",
        "sessionId": null,
        "emergencyModeId": null,
        "apiScopes": ["spaces:read", "spaces:write"],
        "apiTokenExpiresAt": "2027-01-01T00:00:00Z"
    }))
    .into_response()
}

async fn spaces() -> Json<Value> {
    Json(json!([
        {
            "id": SPACE_ID,
            "tenantId": TENANT_ID,
            "name": "Personal",
            "description": "",
            "kind": "personal",
            "role": "owner",
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        },
        {
            "id": TEAM_ID,
            "tenantId": TENANT_ID,
            "name": "Team",
            "description": "",
            "kind": "team",
            "role": "member",
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        }
    ]))
}

async fn get_space(Path(space_id): Path<String>) -> Json<Value> {
    let name = if space_id == SPACE_ID {
        "Personal"
    } else {
        "Team"
    };
    Json(json!({
        "id": space_id,
        "tenantId": TENANT_ID,
        "name": name,
        "description": "",
        "kind": "personal",
        "role": "owner",
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    }))
}

async fn sync_snapshot(Path(space_id): Path<String>) -> Json<Value> {
    Json(json!({
        "spaceId": space_id,
        "generation": 1,
        "cursor": "v2:1:0",
        "entries": []
    }))
}

fn spawn_mock(state: GoldenState) -> (String, tokio::task::JoinHandle<()>) {
    let router = Router::new()
        .route("/api/v1/auth/me", get(auth_me))
        .route("/api/v1/spaces", get(spaces))
        .route("/api/v1/spaces/{space_id}", get(get_space))
        .route(
            "/api/v1/spaces/{space_id}/sync/snapshot",
            get(sync_snapshot),
        )
        .with_state(state);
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
        .env("NO_COLOR", "1")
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

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cloudfile-golden-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn parse_fixture(text: &str) -> Value {
    serde_json::from_str(text).expect("valid JSON fixture")
}

#[test]
fn golden_help_fixture() {
    let output = run_cli(&["--help"], &[], None);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        HELP,
        "top-level --help output drifted from golden/help.txt"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn golden_whoami_and_spaces_outputs() {
    let state = GoldenState::default();
    let (url, handle) = spawn_mock(state);
    let envs = [
        ("CLOUDFILE_API_URL", url.as_str()),
        ("CLOUDFILE_API_TOKEN", "good-token"),
    ];

    let default_out = run_cli(&["whoami"], &envs, None);
    assert!(default_out.status.success());
    assert_eq!(String::from_utf8_lossy(&default_out.stdout), WHOAMI_DEFAULT);

    let json_out = run_cli(&["--json", "whoami"], &envs, None);
    assert!(json_out.status.success());
    let actual: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(actual, parse_fixture(WHOAMI_JSON));

    let spaces_default = run_cli(&["spaces"], &envs, None);
    assert!(spaces_default.status.success());
    assert_eq!(
        String::from_utf8_lossy(&spaces_default.stdout),
        SPACES_DEFAULT
    );

    let spaces_detail = run_cli(&["--detail", "spaces"], &envs, None);
    assert!(spaces_detail.status.success());
    assert_eq!(
        String::from_utf8_lossy(&spaces_detail.stdout),
        SPACES_DETAIL
    );

    let spaces_json = run_cli(&["--json", "spaces"], &envs, None);
    assert!(spaces_json.status.success());
    let actual: Value = serde_json::from_slice(&spaces_json.stdout).unwrap();
    assert_eq!(actual, parse_fixture(SPACES_JSON));

    handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn golden_config_priority_fixture() {
    let state = GoldenState::default();
    let (url, handle) = spawn_mock(state.clone());
    let dir = temp_dir("config");
    let config_path = dir.join("config.json");
    fs::write(
        &config_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "default_profile": "default",
            "profiles": {
                "default": {
                    "api_url": url,
                    "token": "profile-token"
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let config = config_path.to_string_lossy().to_string();

    let mut actual = String::new();
    let output = run_cli(&["--config", &config, "whoami"], &[], None);
    assert!(output.status.success());
    actual.push_str(&format!(
        "profile={}\n",
        state.authorizations.lock().unwrap().last().unwrap()
    ));

    let output = run_cli(
        &["--config", &config, "whoami"],
        &[("CLOUDFILE_API_TOKEN", "env-token")],
        None,
    );
    assert!(output.status.success());
    actual.push_str(&format!(
        "env={}\n",
        state.authorizations.lock().unwrap().last().unwrap()
    ));

    let output = run_cli(
        &["--config", &config, "--token", "cli-token", "whoami"],
        &[("CLOUDFILE_API_TOKEN", "env-token")],
        None,
    );
    assert!(output.status.success());
    actual.push_str(&format!(
        "flag={}\n",
        state.authorizations.lock().unwrap().last().unwrap()
    ));

    let output = run_cli(
        &["--config", &config, "--token-stdin", "whoami"],
        &[("CLOUDFILE_API_TOKEN", "env-token")],
        Some("stdin-token\n"),
    );
    assert!(output.status.success());
    actual.push_str(&format!(
        "stdin={}\n",
        state.authorizations.lock().unwrap().last().unwrap()
    ));

    assert_eq!(actual, CONFIG_PRIORITY);
    handle.abort();
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn golden_exit_codes_and_shell_non_tty() {
    let state = GoldenState::default();
    let (url, handle) = spawn_mock(state);
    let dir = temp_dir("exit");
    let config_path = dir.join("config.json");
    fs::write(
        &config_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "default_profile": "default",
            "profiles": {
                "default": { "api_url": url, "token": "profile-token" }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let config = config_path.to_string_lossy().to_string();

    type GoldenCase<'a> = (&'a str, Vec<&'a str>, &'a [(&'a str, &'a str)]);
    let cases: &[GoldenCase] = &[
        ("help", vec!["--help"], &[]),
        ("version", vec!["--version"], &[]),
        ("unknown-command", vec!["not-a-command"], &[]),
        ("no-token", vec!["--config", &config, "whoami"], &[]),
        (
            "local-io",
            vec![
                "--config",
                &config,
                "--token",
                "good-token",
                "upload",
                "/nonexistent/cloudfile-golden",
                "--to",
                "Personal:/",
            ],
            &[],
        ),
        (
            "auth-401",
            vec!["--config", &config, "--token", "bad-token", "whoami"],
            &[],
        ),
    ];
    let mut actual = String::new();
    for (name, args, envs) in cases {
        let mut args = args.clone();
        if *name == "no-token" {
            // No config token and no environment token: remove profile file temporarily.
            let empty_config = dir.join("empty-config.json");
            fs::write(
                &empty_config,
                r#"{"version":1,"default_profile":"default","profiles":{}}"#,
            )
            .unwrap();
            let empty = empty_config.to_string_lossy().to_string();
            args = vec!["--config", &empty, "whoami"];
            let output = run_cli(&args, envs, None);
            actual.push_str(&format!("{name}={}\n", output.status.code().unwrap_or(-1)));
            continue;
        }
        let output = run_cli(&args, envs, None);
        actual.push_str(&format!("{name}={}\n", output.status.code().unwrap_or(-1)));
    }
    assert_eq!(actual, EXIT_CODES);

    let shell = run_cli(
        &["--config", &config, "--token", "good-token", "shell"],
        &[],
        None,
    );
    assert_eq!(shell.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&shell.stderr), SHELL_NON_TTY);
    handle.abort();
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn golden_sync_v2_status_and_watch_once() {
    let state = GoldenState::default();
    let (url, handle) = spawn_mock(state);
    let dir = temp_dir("sync");
    let state_path = dir.join("state.json");
    fs::write(&state_path, SYNC_STATE_V2).unwrap();
    let dir_s = dir.to_string_lossy().to_string();
    let state_s = state_path.to_string_lossy().to_string();
    let envs = [
        ("CLOUDFILE_API_URL", url.as_str()),
        ("CLOUDFILE_API_TOKEN", "good-token"),
    ];

    let output = run_cli(
        &[
            "--json", "sync", "status", SPACE_ID, &dir_s, "--state", &state_s,
        ],
        &envs,
        None,
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut status: Value = serde_json::from_slice(&output.stdout).unwrap();
    status["localDir"] = json!("<DIR>");
    status["stateFile"] = json!("<DIR>/state.json");
    assert_eq!(status, parse_fixture(SYNC_STATUS));

    let watch_dir = temp_dir("watch");
    let watch_dir_s = watch_dir.to_string_lossy().to_string();
    let output = run_cli(
        &["--json", "sync", "watch", SPACE_ID, &watch_dir_s, "--once"],
        &envs,
        None,
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut watch: Value = serde_json::from_slice(&output.stdout).unwrap();
    watch["lastSummary"]["localDir"] = json!("<DIR>");
    watch["lastSummary"]["stateFile"] = json!("<DIR>/.cloudfile-sync.json");
    assert_eq!(watch, parse_fixture(SYNC_WATCH_ONCE));

    handle.abort();
    let _ = fs::remove_dir_all(dir);
    let _ = fs::remove_dir_all(watch_dir);
}
