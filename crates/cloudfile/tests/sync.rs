use std::time::Duration;

use axum::{
    Router,
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use cloudfile::{
    identity::{bootstrap_local_admin, create_api_token},
    metadata::{self, GranteeType, MetadataError, NodeRef},
    router,
    spaces::{SpaceRole, ensure_personal_space},
    state::AppState,
    sync::{self, SyncCursor, SyncMaintenanceSettings},
};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn create_user(pool: &PgPool, tenant_id: Uuid, name: &str) -> Uuid {
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app_user (id, tenant_id, display_name, email) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id)
    .bind(tenant_id)
    .bind(name)
    .bind(format!("{name}@example.test"))
    .execute(pool)
    .await
    .expect("user inserts");
    ensure_personal_space(pool, user_id)
        .await
        .expect("personal space initializes");
    user_id
}

async fn personal_space(pool: &PgPool, user_id: Uuid) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM space WHERE kind = 'personal' AND owner_user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("personal space exists")
}

async fn token_for(pool: &PgPool, user_id: Uuid, name: &str, scopes: &[&str]) -> String {
    create_api_token(
        pool,
        user_id,
        name,
        &scopes
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect::<Vec<_>>(),
        None,
    )
    .await
    .expect("api token created")
    .token
}

fn api_request(method: Method, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .expect("valid request")
}

async fn send(app: &Router, request: Request<Body>) -> Response<Body> {
    app.clone()
        .oneshot(request)
        .await
        .expect("request succeeds")
}

async fn json_body(response: Response<Body>) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes();
    serde_json::from_slice(&body).expect("response is JSON")
}

async fn read_sse_until(body: &mut Body, needle: &str) -> String {
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut collected = String::new();
        while !collected.contains(needle) {
            let frame = body
                .frame()
                .await
                .expect("SSE stream ended before expected event")
                .expect("SSE frame succeeds");
            if let Ok(data) = frame.into_data() {
                collected.push_str(&String::from_utf8_lossy(&data));
            }
        }
        collected
    })
    .await
    .expect("SSE event arrives in time")
}

#[sqlx::test(migrations = "./migrations")]
async fn sync_write_paths_snapshot_changes_cursor_compaction_and_prune(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-sync", &["spaces:read", "spaces:write"]).await;
    let alice_write_only = token_for(&pool, alice, "alice-write", &["spaces:write"]).await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let bob_token = token_for(&pool, bob, "bob-sync", &["spaces:read", "spaces:write"]).await;
    let app = router(AppState::with_db(pool.clone()));
    let snapshot_uri = format!("/api/v1/spaces/{alice_space}/sync/snapshot");
    let changes_uri = format!("/api/v1/spaces/{alice_space}/changes");

    // Empty snapshot establishes generation 1 cursor at seq 0.
    let response = send(&app, api_request(Method::GET, &snapshot_uri, &alice_token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let initial = json_body(response).await;
    assert_eq!(initial["generation"], 1);
    assert_eq!(initial["entries"].as_array().map(Vec::len), Some(0));
    assert!(initial["nextPageToken"].is_null());
    let initial_cursor = initial["cursor"].as_str().expect("cursor").to_owned();
    assert_eq!(
        SyncCursor::decode(&initial_cursor).expect("cursor decodes"),
        SyncCursor {
            generation: 1,
            seq: 0
        }
    );

    // Legacy v1 cursors cannot be upgraded in place; clients must resnapshot.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor=djE6MTow"),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::GONE);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "sync_reset_required"
    );

    // Write-path mutations append ordered upserts/tombstones in the same tx.
    let keep = metadata::create_folder(&pool, alice, alice_space, None, "Keep")
        .await
        .expect("folder Keep");
    let other = metadata::create_folder(&pool, alice, alice_space, None, "Other")
        .await
        .expect("folder Other");
    let file = metadata::create_file(
        &pool,
        alice,
        alice_space,
        None,
        "keep.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file keep.txt");
    let temp = metadata::create_folder(&pool, alice, alice_space, None, "Tmp")
        .await
        .expect("folder Tmp");
    let renamed = metadata::rename_folder(&pool, alice, temp.id, "Renamed")
        .await
        .expect("folder renamed");
    metadata::delete_folder(&pool, alice, renamed.id)
        .await
        .expect("folder deleted");

    // A failed/conflicting mutation must not append a change or advance seq.
    assert!(matches!(
        metadata::create_folder(&pool, alice, alice_space, None, "keep").await,
        Err(MetadataError::Conflict(_))
    ));
    let changes: Vec<(i64, String, String, String, Value)> = sqlx::query_as(
        "SELECT seq, kind, operation, node_id::text, payload \
         FROM sync_change WHERE space_id = $1 ORDER BY seq",
    )
    .bind(alice_space)
    .fetch_all(&pool)
    .await
    .expect("sync changes");
    assert_eq!(
        changes.iter().map(|row| row.0).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6]
    );
    assert_eq!(changes[0].1, "folder");
    assert_eq!(changes[0].2, "upsert");
    assert_eq!(changes[0].4["name"], "Keep");
    assert_eq!(changes[2].1, "file");
    assert_eq!(changes[2].4["name"], "keep.txt");
    assert_eq!(changes[4].4["name"], "Renamed");
    assert_eq!(changes[5].2, "delete");
    assert!(
        changes[5]
            .4
            .as_object()
            .is_some_and(|object| object.is_empty())
    );
    let state: (i64, i64, i64) = sqlx::query_as(
        "SELECT generation, last_seq, pruned_through_seq FROM space_sync_state \
         WHERE space_id = $1",
    )
    .bind(alice_space)
    .fetch_one(&pool)
    .await
    .expect("sync state");
    assert_eq!(state, (1, 6, 0));

    // Snapshot pagination returns all active nodes with one stable cursor.
    let mut entries = Vec::new();
    let mut page_token: Option<String> = None;
    let mut snapshot_cursor: Option<String> = None;
    loop {
        let uri = match page_token.as_deref() {
            Some(token) => format!("{snapshot_uri}?limit=1&pageToken={token}"),
            None => format!("{snapshot_uri}?limit=1"),
        };
        let response = send(&app, api_request(Method::GET, &uri, &alice_token)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let page = json_body(response).await;
        let cursor = page["cursor"].as_str().expect("snapshot cursor").to_owned();
        if let Some(expected) = snapshot_cursor.as_deref() {
            assert_eq!(cursor, expected);
        } else {
            snapshot_cursor = Some(cursor);
        }
        entries.extend(page["entries"].as_array().expect("entries").clone());
        page_token = page["nextPageToken"].as_str().map(str::to_owned);
        if page_token.is_none() {
            break;
        }
    }
    assert_eq!(entries.len(), 3);
    let snapshot_cursor = snapshot_cursor.expect("snapshot cursor");
    assert_eq!(
        SyncCursor::decode(&snapshot_cursor).expect("snapshot cursor decodes"),
        SyncCursor {
            generation: 1,
            seq: 6
        }
    );
    let names: Vec<String> = entries
        .iter()
        .map(|entry| {
            entry["payload"]["name"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert!(names.contains(&"Keep".to_owned()));
    assert!(names.contains(&"Other".to_owned()));
    assert!(names.contains(&"keep.txt".to_owned()));
    assert!(!names.contains(&"Renamed".to_owned()));
    assert_eq!(keep.id.to_string(), changes[0].3);
    assert_eq!(other.id.to_string(), changes[1].3);
    assert_eq!(file.id.to_string(), changes[2].3);

    // Pull changes in pages of 2 from the initial cursor.
    let mut collected = Vec::new();
    let mut cursor = initial_cursor.clone();
    loop {
        let response = send(
            &app,
            api_request(
                Method::GET,
                &format!("{changes_uri}?cursor={cursor}&limit=2"),
                &alice_token,
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let page = json_body(response).await;
        collected.extend(page["changes"].as_array().expect("changes").clone());
        cursor = page["nextCursor"].as_str().expect("next cursor").to_owned();
        if page["hasMore"] == false {
            break;
        }
    }
    assert_eq!(collected.len(), 6);
    assert_eq!(
        collected
            .iter()
            .map(|change| change["seq"].as_i64().expect("seq"))
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6]
    );
    assert_eq!(collected[0]["operation"], "upsert");
    assert_eq!(collected[5]["operation"], "delete");
    assert!(collected[5]["payload"].is_null());

    // Already-up-to-date cursor returns no changes.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor={snapshot_cursor}"),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let empty = json_body(response).await;
    assert_eq!(empty["changes"].as_array().map(Vec::len), Some(0));
    assert_eq!(empty["hasMore"], false);

    // Invalid cursor, permissions and missing scope.
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor=bad"),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_cursor");
    let response = send(&app, api_request(Method::GET, &changes_uri, &alice_token)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_cursor");
    let response = send(&app, api_request(Method::GET, &snapshot_uri, &bob_token)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor={initial_cursor}"),
            &bob_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        &app,
        api_request(Method::GET, &snapshot_uri, &alice_write_only),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "insufficient_scope"
    );

    // Compaction creates generation 2, removes old log rows and expires old cursors.
    assert!(
        sync::compact_space(&pool, alice_space)
            .await
            .expect("compact")
    );
    let state: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT generation, base_seq, last_seq, pruned_through_seq \
         FROM space_sync_state WHERE space_id = $1",
    )
    .bind(alice_space)
    .fetch_one(&pool)
    .await
    .expect("compacted state");
    assert_eq!(state, (2, 6, 6, 6));
    let log_count: i64 = sqlx::query_scalar("SELECT count(*) FROM sync_change WHERE space_id = $1")
        .bind(alice_space)
        .fetch_one(&pool)
        .await
        .expect("log count");
    assert_eq!(log_count, 0);
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor={snapshot_cursor}"),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::GONE);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "sync_reset_required"
    );

    let response = send(&app, api_request(Method::GET, &snapshot_uri, &alice_token)).await;
    let snapshot = json_body(response).await;
    let generation2_cursor = snapshot["cursor"].as_str().expect("cursor").to_owned();
    assert_eq!(
        SyncCursor::decode(&generation2_cursor).expect("cursor decodes"),
        SyncCursor {
            generation: 2,
            seq: 6
        }
    );
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor={generation2_cursor}"),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_body(response).await["changes"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );

    metadata::create_folder(&pool, alice, alice_space, None, "After")
        .await
        .expect("new folder after compaction");
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor={generation2_cursor}"),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let page = json_body(response).await;
    assert_eq!(page["generation"], 2);
    assert_eq!(page["changes"].as_array().map(Vec::len), Some(1));
    assert_eq!(page["changes"][0]["seq"], 7);
    assert_eq!(page["changes"][0]["payload"]["name"], "After");

    // Retention pruning advances pruned_through_seq and expires older cursors.
    sqlx::query(
        "UPDATE sync_change SET created_at = now() - interval '40 days' \
         WHERE space_id = $1 AND seq = 7",
    )
    .bind(alice_space)
    .execute(&pool)
    .await
    .expect("change aged");
    assert_eq!(
        sync::prune_expired_changes(&pool, 30).await.expect("prune"),
        1
    );
    let response = send(
        &app,
        api_request(
            Method::GET,
            &format!("{changes_uri}?cursor={generation2_cursor}"),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::GONE);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "sync_reset_required"
    );
    let response = send(&app, api_request(Method::GET, &snapshot_uri, &alice_token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let snapshot = json_body(response).await;
    assert_eq!(
        SyncCursor::decode(snapshot["cursor"].as_str().expect("cursor")).expect("decodes"),
        SyncCursor {
            generation: 2,
            seq: 7
        }
    );

    // Threshold-based maintenance compacts fresh logs into generation 3.
    metadata::create_folder(&pool, alice, alice_space, None, "Maint")
        .await
        .expect("maintenance folder");
    let summary = sync::run_maintenance(
        &pool,
        SyncMaintenanceSettings {
            retention_days: 30,
            compact_rows: 1,
            compact_after_hours: 24,
        },
    )
    .await
    .expect("maintenance");
    assert_eq!(summary.compacted_spaces, 1);
    let state: (i64, i64, i64) = sqlx::query_as(
        "SELECT generation, base_seq, pruned_through_seq FROM space_sync_state \
         WHERE space_id = $1",
    )
    .bind(alice_space)
    .fetch_one(&pool)
    .await
    .expect("maintained state");
    assert_eq!(state, (3, 8, 8));
}

#[sqlx::test(migrations = "./migrations")]
async fn sync_sse_streams_lightweight_change_and_access_hints(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap succeeds");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-sse", &["spaces:read", "spaces:write"]).await;
    let state = AppState::with_db(pool.clone());
    let hub = state.sync_hub().expect("hub exists").clone();
    assert!(
        hub.wait_until_ready(Duration::from_secs(5)).await,
        "PostgreSQL sync listener becomes ready"
    );
    let app = router(state);

    let response = send(
        &app,
        Request::builder()
            .method(Method::GET)
            .uri("/api/v1/sync/events")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = send(
        &app,
        api_request(Method::GET, "/api/v1/sync/events", &alice_token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream")
    );
    let mut body = response.into_body();
    let initial = read_sse_until(&mut body, "retry: 3000").await;
    assert!(initial.contains("retry: 3000"));

    let folder = metadata::create_folder(&pool, alice, alice_space, None, "SSE Folder")
        .await
        .expect("folder created");
    let event = read_sse_until(&mut body, "event: change").await;
    assert!(event.contains("event: change"));
    assert!(event.contains(&alice_space.to_string()));
    assert!(event.contains("\"seq\":1"));
    assert!(
        !event.contains("SSE Folder"),
        "SSE notification must not contain node metadata or names"
    );

    metadata::set_grant(
        &pool,
        alice,
        NodeRef::Folder(folder.id),
        GranteeType::User,
        bob,
        SpaceRole::Viewer,
    )
    .await
    .expect("grant set");
    let access_event = read_sse_until(&mut body, "event: access_changed").await;
    assert!(access_event.contains("event: access_changed"));
    assert!(access_event.contains("\"reason\":\"spaces_changed\""));
}
