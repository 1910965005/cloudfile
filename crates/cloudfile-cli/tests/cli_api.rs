use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    router,
    state::AppState,
    upload::UploadSettings,
    worker::{Worker, WorkerConfig},
};
use cloudfile_storage::{S3Config, S3Storage};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

const BIN: &str = env!("CARGO_BIN_EXE_cloudfile-cli");

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cloudfile-cli-it-{label}-{}", Uuid::now_v7()));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn run_cli(envs: &[(&str, &str)], args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .env_remove("CLOUDFILE_API_TOKEN")
        .env_remove("CLOUDFILE_API_URL")
        .env_remove("CLOUDFILE_CONFIG")
        .env_remove("CLOUDFILE_PROFILE")
        .envs(envs.iter().copied())
        .output()
        .expect("run cloudfile-cli")
}

fn cli_ok(envs: &[(&str, &str)], args: &[&str]) -> Output {
    let output = run_cli(envs, args);
    assert!(
        output.status.success(),
        "command failed: {:?}\nstdout: {}\nstderr: {}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn cli_json(envs: &[(&str, &str)], args: &[&str]) -> Value {
    let output = cli_ok(envs, args);
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "invalid JSON from {:?}: {error}\nstdout: {}\nstderr: {}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn cli_args_json(envs: &[(&str, &str)], args: &[&str]) -> Value {
    let mut full = vec!["--json"];
    full.extend_from_slice(args);
    cli_json(envs, &full)
}

fn storage() -> S3Storage {
    S3Storage::new(S3Config::from_env().expect("S3 env configured"))
}

#[sqlx::test(migrations = "../cloudfile/migrations")]
async fn cli_end_to_end_metadata_transfer_share_sync(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap admin");
    let token = create_api_token(
        &pool,
        admin.id,
        "cli-integration",
        &["spaces:read".to_owned(), "spaces:write".to_owned()],
        None,
    )
    .await
    .expect("token")
    .token;
    let space_id: Uuid =
        sqlx::query_scalar("SELECT id FROM space WHERE kind = 'personal' AND owner_user_id = $1")
            .bind(admin.id)
            .fetch_one(&pool)
            .await
            .expect("personal space");
    let storage = storage();
    storage.ensure_bucket().await.expect("bucket");
    let upload_settings = UploadSettings {
        single_threshold_bytes: 5 * 1024 * 1024,
        direct_upload_enabled: true,
        ..UploadSettings::default()
    };
    let state = AppState::with_dependencies(pool.clone(), storage.clone())
        .with_upload_settings(upload_settings);
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    std_listener.set_nonblocking(true).expect("nonblocking");
    let addr = std_listener.local_addr().expect("addr");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = stop.clone();
    let test_pool = pool.clone();
    let server_thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("server runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
            let app = router(state);
            let cleanup_pool = pool.clone();
            let cleanup_storage = storage.clone();
            let cleanup_worker = tokio::spawn(async move {
                let worker = Worker::new(
                    cleanup_pool,
                    cleanup_storage,
                    WorkerConfig {
                        worker_id: "cli-test-cleanup".to_owned(),
                        queues: vec!["cleanup".to_owned()],
                        lease: Duration::from_secs(30),
                        retry_base_delay: Duration::from_millis(100),
                        retry_max_delay: Duration::from_millis(500),
                        sweep_batch: 100,
                        webhook_allow_private_networks: false,
                    },
                );
                let _ = worker
                    .run_forever(
                        Duration::from_millis(80),
                        Duration::from_secs(3600),
                        std::future::pending::<()>(),
                    )
                    .await;
            });
            let copy_worker = tokio::spawn(async move {
                let worker = Worker::new(
                    pool,
                    storage,
                    WorkerConfig {
                        worker_id: "cli-test-copy".to_owned(),
                        queues: vec!["copy".to_owned()],
                        lease: Duration::from_secs(30),
                        retry_base_delay: Duration::from_millis(100),
                        retry_max_delay: Duration::from_millis(500),
                        sweep_batch: 100,
                        webhook_allow_private_networks: false,
                    },
                );
                let _ = worker
                    .run_forever(
                        Duration::from_millis(80),
                        Duration::from_secs(3600),
                        std::future::pending::<()>(),
                    )
                    .await;
            });
            let shutdown_flag = stop_flag.clone();
            let shutdown = async move {
                while !shutdown_flag.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            };
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown)
                .await;
            cleanup_worker.abort();
            copy_worker.abort();
        });
    });

    let api_url = format!("http://{addr}");
    let config_path = temp_dir("config").join("config.json");
    let config_str = config_path.to_string_lossy().to_string();
    let envs = vec![
        ("CLOUDFILE_API_URL", api_url.as_str()),
        ("CLOUDFILE_API_TOKEN", token.as_str()),
    ];
    let envs_slice = envs.as_slice();

    // --- CLI-1: config/token/script contract ---
    let config_set = cli_args_json(
        &[],
        &[
            "--config",
            &config_str,
            "--api-url",
            &api_url,
            "--token",
            &token,
            "config",
            "set",
            "--default-space",
            &space_id.to_string(),
            "--make-default",
        ],
    );
    assert_eq!(config_set["tokenSet"], true);
    assert!(!config_set["token"].as_str().unwrap_or("").contains(&token));
    assert!(config_path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&config_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let config_get = cli_args_json(&[], &["--config", &config_str, "config", "get"]);
    assert_eq!(config_get["defaultSpace"], space_id.to_string());
    assert_eq!(config_get["tokenSet"], true);
    assert!(!config_get.to_string().contains(&token));
    let config_list = cli_args_json(&[], &["--config", &config_str, "config", "list"]);
    assert_eq!(config_list["profiles"].as_array().unwrap().len(), 1);
    let path_out = cli_ok(&[], &["--config", &config_str, "config", "path"]);
    assert_eq!(
        String::from_utf8_lossy(&path_out.stdout).trim(),
        config_path.to_string_lossy()
    );
    let whoami_config = cli_args_json(&[], &["--config", &config_str, "whoami"]);
    assert_eq!(whoami_config["user"]["displayName"], "root.admin");
    assert!(whoami_config["user"]["email"].is_null());

    let whoami = cli_args_json(envs_slice, &["whoami"]);
    assert_eq!(whoami["user"]["displayName"], "root.admin");
    let doctor = cli_args_json(envs_slice, &["doctor"]);
    assert_eq!(doctor["ok"], true);
    let spaces = cli_args_json(envs_slice, &["spaces"]);
    let space_name = spaces[0]["name"].as_str().expect("space name").to_owned();
    assert_eq!(spaces[0]["id"], space_id.to_string());
    let completion = cli_ok(envs_slice, &["completion", "bash"]);
    assert!(String::from_utf8_lossy(&completion.stdout).contains("cloudfile-cli"));

    // --- CLI-2: metadata, path resolution, trash, share, search/activity ---
    let folder = cli_args_json(
        envs_slice,
        &["mkdir", &format!("{space_name}:docs/demo"), "--parents"],
    );
    assert_eq!(folder["name"], "demo");
    let folder_id = folder["id"].as_str().expect("folder id").to_owned();

    // Multi-level mkdir creates missing parents automatically under the default space.
    let auto_folder = cli_args_json(envs_slice, &["mkdir", "t2/cq2/yy/2"]);
    assert_eq!(auto_folder["name"], "2");
    let auto_parent = cli_args_json(envs_slice, &["ls", "t2/cq2/yy"]);
    assert_eq!(auto_parent.as_array().unwrap()[0]["name"], "2");

    let local = temp_dir("local");
    let hello = local.join("hello.txt");
    fs::write(&hello, b"hello cli").unwrap();
    let uploaded = cli_args_json(
        envs_slice,
        &[
            "upload",
            hello.to_str().unwrap(),
            "--to",
            &format!("{space_name}:docs/demo"),
        ],
    );
    let file_id = uploaded[0]["fileId"].as_str().expect("file id").to_owned();
    assert_eq!(uploaded[0]["name"], "hello.txt");
    assert_eq!(uploaded[0]["sizeBytes"], 9);

    let listing = cli_args_json(envs_slice, &["ls", &space_name, "docs/demo"]);
    assert_eq!(listing.as_array().unwrap().len(), 1);
    assert_eq!(listing[0]["name"], "hello.txt");
    let default_listing = cli_ok(envs_slice, &["ls", &space_name, "docs/demo"]);
    assert_eq!(
        String::from_utf8_lossy(&default_listing.stdout).trim(),
        "hello.txt"
    );
    let detail_listing = cli_ok(envs_slice, &["--detail", "ls", &space_name, "docs/demo"]);
    let detail_text = String::from_utf8_lossy(&detail_listing.stdout);
    assert!(detail_text.contains("TYPE"));
    assert!(detail_text.contains("hello.txt"));
    let stat = cli_args_json(
        envs_slice,
        &["stat", &format!("{space_name}:docs/demo/hello.txt")],
    );
    assert_eq!(stat["id"], file_id);
    assert_eq!(stat["kind"], "file");
    assert_eq!(stat["versionCount"], 1);
    let human_stat = cli_ok(
        envs_slice,
        &["stat", &format!("{space_name}:docs/demo/hello.txt")],
    );
    let human_stat_text = String::from_utf8_lossy(&human_stat.stdout);
    assert!(human_stat_text.contains("versionCount"));
    assert!(human_stat_text.contains("name"));
    let default_stat = cli_args_json(envs_slice, &["stat", "default:docs/demo/hello.txt"]);
    assert_eq!(default_stat["id"], file_id);
    let default_root = cli_args_json(envs_slice, &["ls"]);
    assert!(default_root.as_array().is_some());

    cli_args_json(
        envs_slice,
        &[
            "rename",
            &format!("{space_name}:docs/demo/hello.txt"),
            "new.txt",
        ],
    );
    let archive = cli_args_json(
        envs_slice,
        &[
            "mkdir",
            &format!("{space_name}:docs/demo/archive"),
            "--parents",
        ],
    );
    let archive_id = archive["id"].as_str().expect("archive id").to_owned();
    let moved = cli_args_json(
        envs_slice,
        &[
            "move",
            &format!("{space_name}:docs/demo/new.txt"),
            &format!("{space_name}:docs/demo/archive"),
        ],
    );
    assert_eq!(moved["id"], file_id);
    assert_eq!(moved["parentId"], archive_id);
    let file_path = format!("{space_name}:docs/demo/archive/new.txt");

    // New version + version download/restore/delete.
    let v2_file = local.join("new-v2.txt");
    fs::write(&v2_file, b"hello cli version two").unwrap();
    let uploaded_v2 = cli_args_json(
        envs_slice,
        &[
            "upload",
            v2_file.to_str().unwrap(),
            "--to",
            &format!("{space_name}:docs/demo/archive"),
            "--target-file",
            &file_path,
        ],
    );
    assert_eq!(uploaded_v2[0]["fileId"], file_id);
    let versions = cli_args_json(envs_slice, &["versions", &file_path]);
    assert_eq!(versions.as_array().unwrap().len(), 2);
    let version_2_id = versions
        .as_array()
        .unwrap()
        .iter()
        .find(|version| version["versionNo"] == 2)
        .and_then(|version| version["id"].as_str())
        .expect("v2 id")
        .to_owned();
    let version_1_id = versions
        .as_array()
        .unwrap()
        .iter()
        .find(|version| version["versionNo"] == 1)
        .and_then(|version| version["id"].as_str())
        .expect("v1 id")
        .to_owned();

    let downloaded = local.join("downloads").join("new.txt");
    let download_out = cli_args_json(
        envs_slice,
        &["download", &file_path, downloaded.to_str().unwrap()],
    );
    assert_eq!(download_out["totalBytes"], 21);
    assert_eq!(fs::read(&downloaded).unwrap(), b"hello cli version two");

    // Default directory semantics: missing output dir is created and the source
    // file is placed inside it, including trailing `/.` syntax.
    let auto_download_dir = local.join("downloads").join("auto-dir");
    let auto_download = cli_args_json(
        envs_slice,
        &["download", &file_path, auto_download_dir.to_str().unwrap()],
    );
    assert_eq!(
        auto_download["output"].as_str().unwrap(),
        auto_download_dir.join("new.txt").to_string_lossy()
    );
    assert!(
        !auto_download["createdDirectories"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        fs::read(auto_download_dir.join("new.txt")).unwrap(),
        b"hello cli version two"
    );
    let dot_dir = local.join("downloads").join("dot-dir");
    let dot_arg = format!("{}/.", dot_dir.to_string_lossy());
    let dot_download = cli_args_json(envs_slice, &["download", &file_path, &dot_arg]);
    assert_eq!(
        dot_download["output"].as_str().unwrap(),
        dot_dir.join("new.txt").to_string_lossy()
    );
    assert_eq!(
        fs::read(dot_dir.join("new.txt")).unwrap(),
        b"hello cli version two"
    );

    // --output-file gives an explicit local filename for rename/resume.
    let renamed = local.join("downloads").join("renamed.txt");
    let renamed_download = cli_args_json(
        envs_slice,
        &[
            "download",
            &file_path,
            "--output-file",
            renamed.to_str().unwrap(),
        ],
    );
    assert_eq!(
        renamed_download["output"].as_str().unwrap(),
        renamed.to_string_lossy()
    );
    assert_eq!(fs::read(&renamed).unwrap(), b"hello cli version two");

    // Resume from a partial file.
    let partial = local.join("downloads").join("resume.txt");
    fs::write(&partial, b"hello").unwrap();
    let resume_out = cli_args_json(
        envs_slice,
        &[
            "download",
            &file_path,
            "--output-file",
            partial.to_str().unwrap(),
            "--resume",
        ],
    );
    assert_eq!(resume_out["resumedFrom"], 5);
    assert_eq!(fs::read(&partial).unwrap(), b"hello cli version two");

    let old_version = local.join("downloads").join("v1.txt");
    cli_args_json(
        envs_slice,
        &[
            "download-version",
            &file_path,
            "1",
            old_version.to_str().unwrap(),
        ],
    );
    assert_eq!(fs::read(&old_version).unwrap(), b"hello cli");
    cli_args_json(envs_slice, &["restore-version", &file_path, &version_1_id]);
    cli_args_json(envs_slice, &["delete-version", &file_path, &version_2_id]);
    let after_version_ops = cli_args_json(envs_slice, &["versions", &file_path]);
    assert!(after_version_ops.as_array().unwrap().len() >= 2);

    // Recursive local directory upload + recursive folder download.
    let tree_dir = local.join("nested");
    fs::create_dir_all(tree_dir.join("a/b")).unwrap();
    fs::write(tree_dir.join("a/b/deep.txt"), b"deep content").unwrap();
    let uploaded_tree = cli_args_json(
        envs_slice,
        &[
            "upload",
            tree_dir.to_str().unwrap(),
            "--to",
            &format!("{space_name}:docs"),
        ],
    );
    assert_eq!(uploaded_tree.as_array().unwrap().len(), 1);
    let tree_list = cli_args_json(envs_slice, &["ls", &space_name, "docs/nested/a/b"]);
    assert_eq!(tree_list[0]["name"], "deep.txt");
    let folder_download_dir = local.join("folder-download");
    let folder_download = cli_args_json(
        envs_slice,
        &[
            "download",
            &format!("{space_name}:docs/nested"),
            folder_download_dir.to_str().unwrap(),
        ],
    );
    assert_eq!(folder_download["downloadedCount"], 1);
    assert_eq!(folder_download["folderName"], "nested");
    assert_eq!(
        folder_download["output"].as_str().unwrap(),
        folder_download_dir.join("nested").to_string_lossy()
    );
    assert_eq!(
        fs::read(folder_download_dir.join("nested/a/b/deep.txt")).unwrap(),
        b"deep content"
    );
    let exact_folder_root = local.join("folder-exact").join("nested");
    let exact_folder_download = cli_args_json(
        envs_slice,
        &[
            "download",
            &format!("{space_name}:docs/nested"),
            exact_folder_root.to_str().unwrap(),
        ],
    );
    assert_eq!(
        exact_folder_download["output"].as_str().unwrap(),
        exact_folder_root.to_string_lossy()
    );
    assert_eq!(
        fs::read(exact_folder_root.join("a/b/deep.txt")).unwrap(),
        b"deep content"
    );

    // Direct single upload + direct multipart upload (6 MiB > 5 MiB threshold).
    let direct_file = local.join("direct.txt");
    fs::write(&direct_file, b"direct content").unwrap();
    let direct_upload = cli_args_json(
        envs_slice,
        &[
            "upload",
            direct_file.to_str().unwrap(),
            "--to",
            &format!("{space_name}:docs/demo"),
            "--mode",
            "direct",
        ],
    );
    assert_eq!(direct_upload[0]["mode"], "direct");
    assert_eq!(direct_upload[0]["strategy"], "single");
    let positional_upload = cli_args_json(
        envs_slice,
        &["upload", direct_file.to_str().unwrap(), "docs/positional/"],
    );
    assert_eq!(positional_upload[0]["name"], "direct.txt");
    let positional_listing = cli_args_json(envs_slice, &["ls", "docs/positional"]);
    assert_eq!(positional_listing[0]["name"], "direct.txt");
    let positional_stat =
        cli_args_json(envs_slice, &["stat", "default:docs/positional/direct.txt"]);
    assert_eq!(positional_stat["name"], "direct.txt");

    let big_file = local.join("big.bin");
    let big_data = vec![b'x'; 6 * 1024 * 1024];
    fs::write(&big_file, &big_data).unwrap();
    let direct_big = cli_args_json(
        envs_slice,
        &[
            "upload",
            big_file.to_str().unwrap(),
            "--to",
            &format!("{space_name}:docs/demo"),
            "--mode",
            "direct",
            "--transfers",
            "2",
        ],
    );
    assert_eq!(direct_big[0]["strategy"], "multipart");
    assert_eq!(direct_big[0]["sizeBytes"], big_data.len());
    let proxy_big = cli_args_json(
        envs_slice,
        &[
            "upload",
            big_file.to_str().unwrap(),
            "--to",
            &format!("{space_name}:docs/demo"),
            "--name",
            "big-proxy.bin",
            "--mode",
            "proxy",
        ],
    );
    assert_eq!(proxy_big[0]["strategy"], "multipart");

    // Share create/list/stats/unlock/revoke with M11 options.
    let share = cli_args_json(
        envs_slice,
        &[
            "share",
            "create",
            "file",
            &file_path,
            "--password",
            "secret-pass",
            "--max-views",
            "5",
            "--max-downloads",
            "2",
            "--pinned-version",
            "1",
        ],
    );
    let share_token = share["token"].as_str().expect("share token").to_owned();
    let share_link = share["link"]["id"].as_str().expect("link id").to_owned();
    assert_eq!(share["link"]["passwordProtected"], true);
    let share_list = cli_args_json(envs_slice, &["share", "list", "file", &file_path]);
    assert_eq!(share_list[0]["id"], share_link);
    let stats = cli_args_json(envs_slice, &["share", "stats"]);
    assert!(
        stats
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == share_link)
    );
    let unlocked = cli_args_json(
        envs_slice,
        &["share", "unlock", &share_token, "--password", "secret-pass"],
    );
    assert!(
        unlocked["accessToken"]
            .as_str()
            .unwrap()
            .starts_with("cfss_")
    );
    cli_args_json(envs_slice, &["share", "revoke", &share_link]);

    // Copy file and folder (async job with worker running).
    let copied = cli_args_json(
        envs_slice,
        &[
            "copy",
            &file_path,
            &format!("{space_name}:docs/demo"),
            "--name",
            "copied.txt",
        ],
    );
    assert_eq!(copied["name"], "copied.txt");
    let copied_id = copied["id"].as_str().expect("copied id").to_owned();
    let copy_job = cli_args_json(
        envs_slice,
        &[
            "copy",
            &format!("{space_name}:docs/demo"),
            &format!("{space_name}:docs"),
            "--name",
            "copied-folder",
            "--wait",
        ],
    );
    assert_eq!(copy_job["status"], "succeeded");
    let copy_job_id = copy_job["id"].as_str().expect("copy job id").to_owned();
    let copy_job_get = cli_args_json(envs_slice, &["copy-job", &copy_job_id]);
    assert_eq!(copy_job_get["status"], "succeeded");

    // Search, activity, file requests, directory and members.
    let search = cli_args_json(envs_slice, &["search", "copied"]);
    assert!(search["total"].as_i64().unwrap_or(0) >= 1);
    let activity = cli_args_json(envs_slice, &["activity", "--limit", "20"]);
    assert!(!activity.as_array().unwrap().is_empty());
    let file_request = cli_args_json(
        envs_slice,
        &[
            "file-requests",
            "create",
            &space_name,
            "--folder",
            &folder_id,
            "--title",
            "Collect files",
            "--max-files",
            "3",
        ],
    );
    let request_id = file_request["request"]["id"]
        .as_str()
        .expect("request id")
        .to_owned();
    assert!(file_request["path"].as_str().unwrap().starts_with("/r/"));
    let requests = cli_args_json(envs_slice, &["file-requests", "list", &space_name]);
    assert!(
        requests
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == request_id)
    );
    cli_args_json(envs_slice, &["file-requests", "get", &request_id]);
    cli_args_json(envs_slice, &["file-requests", "revoke", &request_id]);
    let directory_users = cli_args_json(envs_slice, &["directory", "users", "root.admin"]);
    assert_eq!(directory_users[0]["displayName"], "root.admin");
    assert!(directory_users[0]["email"].is_null());
    let members = cli_args_json(envs_slice, &["members", "list", &space_name]);
    assert_eq!(members[0]["userId"], admin.id.to_string());
    assert_eq!(members[0]["role"], "owner");

    // Recycle bin: single remove/restore, batch purge, clear.
    cli_args_json(envs_slice, &["remove", "file", &copied_id]);
    let trash = cli_args_json(envs_slice, &["trash"]);
    assert!(
        trash
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["nodeId"] == copied_id)
    );
    cli_args_json(envs_slice, &["restore", "file", &copied_id]);
    cli_args_json(envs_slice, &["remove", "file", &copied_id]);
    let purge = cli_args_json(
        envs_slice,
        &["trash", "purge", "file", &copied_id, "--wait"],
    );
    assert_eq!(purge["status"], "succeeded");
    let batch_check = cli_args_json(
        envs_slice,
        &["trash", "batch", purge["id"].as_str().unwrap()],
    );
    assert_eq!(batch_check["status"], "succeeded");
    let trash_empty = cli_args_json(envs_slice, &["trash"]);
    assert!(
        !trash_empty
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["nodeId"] == copied_id)
    );
    let clear = cli_args_json(envs_slice, &["trash", "clear", "--wait"]);
    assert_eq!(clear["status"], "succeeded");

    // --- CLI-4: local sync pull/push/status/410 recovery ---
    let sync_dir = local.join("sync");
    let sync_pull = cli_args_json(
        envs_slice,
        &[
            "sync",
            "pull",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
        ],
    );
    assert!(sync_pull["downloadedCount"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(
        fs::read(sync_dir.join("docs/demo/archive/new.txt")).unwrap(),
        b"hello cli"
    );
    let state = cli_args_json(
        envs_slice,
        &[
            "sync",
            "status",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
        ],
    );
    assert!(state["trackedNodes"].as_u64().unwrap_or(0) >= 1);
    assert!(!state["cursor"].as_str().unwrap().is_empty());

    // Local new file + modified file push.
    fs::write(sync_dir.join("from-cli.txt"), b"pushed from cli sync").unwrap();
    fs::write(
        sync_dir.join("docs/demo/archive/new.txt"),
        b"modified locally via sync",
    )
    .unwrap();
    let sync_push = cli_args_json(
        envs_slice,
        &[
            "sync",
            "push",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
        ],
    );
    assert!(
        sync_push["uploaded"]
            .as_array()
            .unwrap()
            .contains(&Value::String("from-cli.txt".to_owned()))
    );
    assert!(
        sync_push["updated"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap_or("").ends_with("new.txt"))
    );
    let pushed_stat = cli_args_json(envs_slice, &["stat", &format!("{space_name}:from-cli.txt")]);
    assert_eq!(pushed_stat["name"], "from-cli.txt");

    // Remote change pulled incrementally.
    let remote_file = local.join("remote-added.txt");
    fs::write(&remote_file, b"added on server").unwrap();
    cli_args_json(
        envs_slice,
        &[
            "upload",
            remote_file.to_str().unwrap(),
            "--to",
            &format!("{space_name}:/"),
        ],
    );
    let incremental = cli_args_json(
        envs_slice,
        &[
            "sync",
            "pull",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
        ],
    );
    assert!(
        incremental["downloaded"]
            .as_array()
            .unwrap()
            .contains(&Value::String("remote-added.txt".to_owned()))
    );
    assert_eq!(
        fs::read(sync_dir.join("remote-added.txt")).unwrap(),
        b"added on server"
    );

    // Force 410 cursor reset and verify automatic snapshot recovery.
    sqlx::query("UPDATE space_sync_state SET generation = generation + 1 WHERE space_id = $1")
        .bind(space_id)
        .execute(&test_pool)
        .await
        .expect("bump generation");
    let reset_pull = cli_args_json(
        envs_slice,
        &[
            "sync",
            "pull",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
        ],
    );
    assert!(reset_pull["downloadedCount"].is_number());
    assert!(
        !fs::read(sync_dir.join("remote-added.txt"))
            .unwrap()
            .is_empty()
    );

    // Push --dry-run produces no state changes/uploads.
    fs::write(sync_dir.join("dry.txt"), b"dry run").unwrap();
    let dry_push = cli_args_json(
        envs_slice,
        &[
            "sync",
            "push",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
            "--dry-run",
        ],
    );
    assert_eq!(dry_push["dryRun"], true);
    let dry_stat = run_cli(
        envs_slice,
        &["--json", "stat", &format!("{space_name}:dry.txt")],
    );
    assert!(!dry_stat.status.success());

    // Push --delete moves tracked remote files missing locally to the recycle bin.
    fs::remove_file(sync_dir.join("remote-added.txt")).unwrap();
    let delete_push = cli_args_json(
        envs_slice,
        &[
            "sync",
            "push",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
            "--delete",
        ],
    );
    assert!(
        delete_push["deleted"]
            .as_array()
            .unwrap()
            .contains(&Value::String("remote-added.txt".to_owned()))
    );
    let deleted_remote = run_cli(
        envs_slice,
        &["--json", "stat", &format!("{space_name}:remote-added.txt")],
    );
    assert!(!deleted_remote.status.success());
    assert!(deleted_remote.status.code() == Some(4));
    // Pull --delete removes locally tracked files deleted remotely.
    let pull_delete_file = local.join("pull-delete.txt");
    fs::write(&pull_delete_file, b"to delete via pull").unwrap();
    cli_args_json(
        envs_slice,
        &[
            "upload",
            pull_delete_file.to_str().unwrap(),
            "--to",
            &format!("{space_name}:/"),
        ],
    );
    cli_args_json(
        envs_slice,
        &[
            "sync",
            "pull",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
        ],
    );
    let pull_delete_id = cli_args_json(
        envs_slice,
        &["stat", &format!("{space_name}:pull-delete.txt")],
    )["id"]
        .as_str()
        .expect("pull-delete id")
        .to_owned();
    cli_args_json(envs_slice, &["remove", "file", &pull_delete_id]);
    let pull_delete_out = cli_args_json(
        envs_slice,
        &[
            "sync",
            "pull",
            &space_id.to_string(),
            sync_dir.to_str().unwrap(),
            "--delete",
        ],
    );
    assert!(
        pull_delete_out["deleted"]
            .as_array()
            .unwrap()
            .contains(&Value::String("pull-delete.txt".to_owned()))
    );
    assert!(!sync_dir.join("pull-delete.txt").exists());
    stop.store(true, Ordering::SeqCst);
    let _ = server_thread.join();
}
