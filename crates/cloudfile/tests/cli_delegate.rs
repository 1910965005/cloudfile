//! Verifies that `cloudfile cli ...` discovers and delegates to the standalone
//! `cloudfile-cli` executable, forwards all arguments and propagates exit codes.

#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::Duration,
};

use uuid::Uuid;

const CLOUDFILE_BIN: &str = env!("CARGO_BIN_EXE_cloudfile");

fn make_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    fs::create_dir_all(dir).expect("create dir");
    let path = dir.join(name);
    fs::write(&path, body).expect("write script");
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("chmod");
    path
}

fn run_with_txtbsy_retry(mut command: Command) -> Output {
    for attempt in 0..10 {
        match command.output() {
            Ok(output) => return output,
            Err(error) if error.raw_os_error() == Some(26) && attempt < 9 => {
                // ETXTBSY can briefly occur right after copying a freshly built binary.
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => panic!("failed to run copied cloudfile: {error}"),
        }
    }
    unreachable!("retry loop returns or panics")
}

fn temp_dir(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("cloudfile-cli-delegate-{label}-{}", Uuid::now_v7()));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn cloudfile_cli_uses_env_override_and_propagates_exit_code() {
    let dir = temp_dir("env");
    let script = make_script(
        &dir,
        "fake-cli",
        "#!/bin/sh\nprintf '%s\\n' \"$@\"\nexit 42\n",
    );
    let output = Command::new(CLOUDFILE_BIN)
        .arg("cli")
        .arg("--version")
        .arg("hello world")
        .env("CLOUDFILE_CLI_BIN", &script)
        .output()
        .expect("run cloudfile");
    assert_eq!(output.status.code(), Some(42));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--version"), "stdout: {stdout}");
    assert!(stdout.contains("hello world"), "stdout: {stdout}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cloudfile_cli_prefers_sibling_binary_without_env_override() {
    let dir = temp_dir("sibling");
    let copied = dir.join("cloudfile");
    fs::copy(CLOUDFILE_BIN, &copied).expect("copy cloudfile binary");
    let mut permissions = fs::metadata(&copied).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&copied, permissions).expect("chmod");
    make_script(
        &dir,
        "cloudfile-cli",
        "#!/bin/sh\nprintf 'sibling:%s\\n' \"$1\"\nexit 7\n",
    );
    let mut command = Command::new(&copied);
    command
        .arg("cli")
        .arg("whoami")
        .env_remove("CLOUDFILE_CLI_BIN")
        .env("PATH", "");
    let output = run_with_txtbsy_retry(command);
    assert_eq!(output.status.code(), Some(7));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "sibling:whoami"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cloudfile_cli_falls_back_to_path_lookup() {
    let dir = temp_dir("path");
    let copied = dir.join("cloudfile");
    fs::copy(CLOUDFILE_BIN, &copied).expect("copy cloudfile binary");
    let bin_dir = dir.join("bin");
    make_script(
        &bin_dir,
        "cloudfile-cli",
        "#!/bin/sh\nprintf 'path:%s\\n' \"$1\"\n",
    );
    let mut command = Command::new(&copied);
    command
        .arg("cli")
        .arg("spaces")
        .env_remove("CLOUDFILE_CLI_BIN")
        .env("PATH", &bin_dir);
    let output = run_with_txtbsy_retry(command);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "path:spaces"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cloudfile_cli_reports_clear_error_when_binary_missing() {
    let dir = temp_dir("missing");
    let copied = dir.join("cloudfile");
    fs::copy(CLOUDFILE_BIN, &copied).expect("copy cloudfile binary");
    let mut command = Command::new(&copied);
    command
        .arg("cli")
        .arg("whoami")
        .env_remove("CLOUDFILE_CLI_BIN")
        .env("PATH", "");
    let output = run_with_txtbsy_retry(command);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cloudfile-cli executable not found"),
        "stderr: {stderr}"
    );
    let _ = fs::remove_dir_all(dir);
}
