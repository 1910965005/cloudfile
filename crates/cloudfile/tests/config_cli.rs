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
