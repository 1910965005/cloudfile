use std::process::Command;

#[test]
fn api_binary_refuses_to_start_without_totp_key() {
    let output = Command::new("timeout")
        .arg("15s")
        .arg(env!("CARGO_BIN_EXE_cloudfile"))
        .args(["api", "--bind", "127.0.0.1:0"])
        .env("CLOUDFILE_TOTP_ENABLED", "true")
        .env_remove("CLOUDFILE_TOTP_ENCRYPTION_KEY")
        .output()
        .expect("spawns cloudfile api");
    let status = output.status;
    assert!(
        !status.success(),
        "API unexpectedly started without the TOTP key"
    );
    assert_ne!(
        status.code(),
        Some(124),
        "API startup timed out instead of failing"
    );
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("CLOUDFILE_TOTP_ENCRYPTION_KEY"),
        "missing key error was not actionable: {combined}"
    );
}
