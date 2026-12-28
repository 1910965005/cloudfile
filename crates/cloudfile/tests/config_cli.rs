use std::process::Command;

fn cloudfile_bin() -> &'static str {
    env!("CARGO_BIN_EXE_cloudfile")
}

fn base_command() -> Command {
    let mut command = Command::new(cloudfile_bin());
    command
        .env_clear()
        .env(
            "CLOUDFILE_DATABASE_URL",
            "postgres://u:p@127.0.0.1:5432/cloudfile",
        )
        .env("CLOUDFILE_LOG_FORMAT", "text");
    command
}

#[test]
fn config_check_json_reports_ok_for_db_only_role() {
    let output = base_command()
        .args(["config", "check", "--role", "migrate", "--json"])
        .output()
        .expect("run cloudfile config check");
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid json report");
    assert_eq!(report["ok"], true);
    assert_eq!(report["role"], "migrate");
    assert_eq!(report["errors"].as_array().map(Vec::len), Some(0));
}

#[test]
fn config_check_fails_on_invalid_known_value() {
    let output = base_command()
        .env("CLOUDFILE_LOG_FORMAT", "xml")
        .args(["config", "check", "--role", "migrate", "--json"])
        .output()
        .expect("run cloudfile config check");
    assert!(!output.status.success());
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid json report");
    assert_eq!(report["ok"], false);
    assert!(
        report["errors"]
            .as_array()
            .expect("errors array")
            .iter()
            .any(|issue| issue["variable"] == "CLOUDFILE_LOG_FORMAT")
    );
}

#[test]
fn config_schema_json_contains_declared_variables() {
    let output = base_command()
        .args(["config", "schema", "--format", "json"])
        .output()
        .expect("run cloudfile config schema");
    assert!(output.status.success(), "{output:?}");
    let schema: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid schema json");
    let entries = schema.as_array().expect("schema array");
    assert!(
        entries
            .iter()
            .any(|entry| entry["name"] == "CLOUDFILE_TOTP_ENCRYPTION_KEY")
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry["name"] == "CLOUDFILE_EDGE_TRUSTED_PROXIES")
    );
}

#[test]
fn config_docs_and_example_commands_render_schema() {
    let docs = base_command()
        .args(["config", "docs"])
        .output()
        .expect("run cloudfile config docs");
    assert!(docs.status.success(), "{docs:?}");
    let docs_text = String::from_utf8_lossy(&docs.stdout);
    assert!(docs_text.contains("生产 / 开发 / 测试差异矩阵"));
    assert!(docs_text.contains("CLOUDFILE_TOTP_ENCRYPTION_KEY"));

    let example = base_command()
        .args(["config", "example", "--profile", "prod"])
        .output()
        .expect("run cloudfile config example");
    assert!(example.status.success(), "{example:?}");
    let example_text = String::from_utf8_lossy(&example.stdout);
    assert!(example_text.contains("POSTGRES_PASSWORD=CHANGE_ME_STRONG_DB_PASSWORD"));
    assert!(example_text.contains("CLOUDFILE_VERSION="));
}

#[test]
fn api_startup_fails_fast_on_invalid_config() {
    let output = base_command()
        .env("CLOUDFILE_LOG_FORMAT", "xml")
        .args(["api"])
        .output()
        .expect("run cloudfile api with invalid config");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("CLOUDFILE_LOG_FORMAT"), "{stderr}");
}
