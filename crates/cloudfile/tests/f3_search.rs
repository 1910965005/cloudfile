use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    comments, favorites,
    identity::{bootstrap_local_admin, create_api_token},
    metadata::{self, GranteeType, NodeRef},
    router,
    spaces::{SpaceRole, ensure_personal_space},
    state::AppState,
    tags,
};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn create_user(pool: &PgPool, tenant_id: Uuid, name: &str) -> Uuid {
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO app_user (id, tenant_id, display_name, email) VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id)
    .bind(tenant_id)
    .bind(name)
    .bind(format!("{name}@example.test"))
    .execute(pool)
    .await
    .expect("user");
    ensure_personal_space(pool, user_id)
        .await
        .expect("personal space");
    user_id
}

async fn personal_space(pool: &PgPool, user_id: Uuid) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM space WHERE kind = 'personal' AND owner_user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .expect("personal space")
}

async fn token_for(pool: &PgPool, user_id: Uuid, name: &str) -> String {
    create_api_token(
        pool,
        user_id,
        name,
        &["spaces:read".to_owned(), "spaces:write".to_owned()],
        None,
    )
    .await
    .expect("token")
    .token
}

fn request(method: Method, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .expect("request")
}

async fn send(app: &Router, request: Request<Body>) -> axum::response::Response {
    app.clone().oneshot(request).await.expect("response")
}

async fn json_body(response: axum::response::Response) -> Value {
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    serde_json::from_slice(&body).expect("json")
}

async fn search(app: &Router, token: &str, query: &str) -> Value {
    let response = send(
        app,
        request(Method::GET, &format!("/api/v1/search?{query}"), token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK, "search query: {query}");
    json_body(response).await
}

#[sqlx::test(migrations = "./migrations")]
async fn unified_search_matches_names_tags_comments_filters_and_ordering(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-search").await;
    let bob_token = token_for(&pool, bob, "bob-search").await;
    let app = router(AppState::with_db(pool.clone()));

    let shared = metadata::create_folder(&pool, alice, alice_space, None, "Shared")
        .await
        .expect("shared folder");
    let name_folder =
        metadata::create_folder(&pool, alice, alice_space, Some(shared.id), "needle-folder")
            .await
            .expect("name folder");
    let tagged = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(shared.id),
        "tagged.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("tagged file");
    let commented = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(shared.id),
        "commented.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("commented file");
    comments::create_comment(&pool, alice, commented.id, "needle in comment")
        .await
        .expect("comment");

    let needle_tag = tags::create_space_tag(&pool, alice, alice_space, "needle", None)
        .await
        .expect("needle tag");
    let extra_tag = tags::create_space_tag(&pool, alice, alice_space, "extra", None)
        .await
        .expect("extra tag");
    let personal_tag = tags::create_personal_tag(&pool, alice, "secretpersonal", None)
        .await
        .expect("personal tag");
    tags::set_node_tags(
        &pool,
        alice,
        tagged.id,
        Some(&[needle_tag.id]),
        Some(&[personal_tag.id]),
    )
    .await
    .expect("tagged assignments");
    tags::set_node_tags(&pool, alice, commented.id, Some(&[extra_tag.id]), None)
        .await
        .expect("commented assignment");

    // Bob can view the shared subtree through a folder grant.
    metadata::set_grant(
        &pool,
        alice,
        NodeRef::Folder(shared.id),
        GranteeType::User,
        bob,
        SpaceRole::Viewer,
    )
    .await
    .expect("share folder with bob");

    // Deterministic timestamps: comment-match newest, tag-match middle, name-match oldest.
    sqlx::query("UPDATE node SET updated_at = now() - interval '2 hours' WHERE id = $1")
        .bind(name_folder.id)
        .execute(&pool)
        .await
        .expect("name timestamp");
    sqlx::query("UPDATE node SET updated_at = now() - interval '1 hour' WHERE id = $1")
        .bind(tagged.id)
        .execute(&pool)
        .await
        .expect("tag timestamp");

    let result = search(&app, &alice_token, "q=needle").await;
    assert_eq!(result["total"], 3);
    let items = result["items"].as_array().expect("items");
    assert_eq!(items[0]["nodeId"], name_folder.id.to_string());
    assert_eq!(items[0]["matchedFields"], serde_json::json!(["name"]));
    assert_eq!(items[1]["nodeId"], tagged.id.to_string());
    assert_eq!(items[1]["matchedFields"], serde_json::json!(["spaceTag"]));
    assert_eq!(items[2]["nodeId"], commented.id.to_string());
    assert_eq!(items[2]["matchedFields"], serde_json::json!(["comment"]));
    assert_eq!(items[2]["commentCount"], 1);
    assert_eq!(items[2]["commentSnippet"], "needle in comment");

    // Alice sees her personal tag in hit aggregation; Bob sees only the space tag.
    let alice_tag_hit = &items[1];
    let alice_tag_names: Vec<&str> = alice_tag_hit["tags"]
        .as_array()
        .expect("tags")
        .iter()
        .filter_map(|tag| tag["name"].as_str())
        .collect();
    assert!(alice_tag_names.contains(&"needle"));
    assert!(alice_tag_names.contains(&"secretpersonal"));
    let bob_result = search(&app, &bob_token, "q=needle").await;
    assert_eq!(bob_result["total"], 3);
    let bob_tagged = bob_result["items"]
        .as_array()
        .expect("bob items")
        .iter()
        .find(|item| item["nodeId"] == tagged.id.to_string())
        .expect("bob sees tagged");
    let bob_tag_names: Vec<&str> = bob_tagged["tags"]
        .as_array()
        .expect("bob tags")
        .iter()
        .filter_map(|tag| tag["name"].as_str())
        .collect();
    assert_eq!(bob_tag_names, vec!["needle"]);
    assert_eq!(bob_tagged["matchedFields"], serde_json::json!(["spaceTag"]));
    assert_eq!(
        search(&app, &bob_token, "q=secretpersonal").await["total"],
        0
    );
    assert_eq!(
        search(&app, &alice_token, "q=secretpersonal").await["total"],
        1
    );

    // Scope filtering.
    assert_eq!(
        search(&app, &alice_token, "q=needle&scope=name").await["total"],
        1
    );
    assert_eq!(
        search(&app, &alice_token, "q=needle&scope=tag").await["total"],
        1
    );
    assert_eq!(
        search(&app, &alice_token, "q=needle&scope=comment").await["total"],
        1
    );
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/search?q=needle&scope=invalid",
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        request(
            Method::GET,
            "/api/v1/search?q=needle&tagIds=not-a-uuid",
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Favorite filters and scope=favorite.
    favorites::set_favorite(&pool, alice, tagged.id)
        .await
        .expect("alice favorite");
    favorites::set_favorite(&pool, bob, commented.id)
        .await
        .expect("bob favorite");
    let favorite_true = search(&app, &alice_token, "q=needle&favorite=true").await;
    assert_eq!(favorite_true["total"], 1);
    assert_eq!(favorite_true["items"][0]["nodeId"], tagged.id.to_string());
    assert_eq!(favorite_true["items"][0]["favorite"], true);
    let favorite_false = search(&app, &alice_token, "q=needle&favorite=false").await;
    assert_eq!(favorite_false["total"], 2);
    let bob_favorite_scope = search(&app, &bob_token, "q=needle&scope=favorite").await;
    assert_eq!(bob_favorite_scope["total"], 1);
    assert_eq!(
        bob_favorite_scope["items"][0]["nodeId"],
        commented.id.to_string()
    );

    // Comment presence filter.
    let with_comments = search(&app, &alice_token, "q=needle&hasComments=true").await;
    assert_eq!(with_comments["total"], 1);
    assert_eq!(
        with_comments["items"][0]["nodeId"],
        commented.id.to_string()
    );
    let without_comments = search(&app, &alice_token, "q=needle&hasComments=false").await;
    assert_eq!(without_comments["total"], 2);

    // Tag ID filter requires all listed tags and respects tag visibility.
    let by_tag = search(
        &app,
        &alice_token,
        &format!("q=tagged&tagIds={}", needle_tag.id),
    )
    .await;
    assert_eq!(by_tag["total"], 1);
    assert_eq!(by_tag["items"][0]["nodeId"], tagged.id.to_string());
    let both_tags = search(
        &app,
        &alice_token,
        &format!("q=needle&tagIds={},{}", needle_tag.id, extra_tag.id),
    )
    .await;
    assert_eq!(both_tags["total"], 0);
    let bob_tag_filter = search(
        &app,
        &bob_token,
        &format!("q=needle&tagIds={}", personal_tag.id),
    )
    .await;
    assert_eq!(bob_tag_filter["total"], 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn list_and_detail_include_aggregation_is_batched(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let alice_space = personal_space(&pool, alice).await;
    let alice_token = token_for(&pool, alice, "alice-include").await;
    let app = router(AppState::with_db(pool.clone()));

    let shared = metadata::create_folder(&pool, alice, alice_space, None, "Shared")
        .await
        .expect("shared folder");
    let file = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(shared.id),
        "tagged.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");
    let plain = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(shared.id),
        "plain.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("plain file");
    let space_tag = tags::create_space_tag(&pool, alice, alice_space, "work", None)
        .await
        .expect("space tag");
    let personal_tag = tags::create_personal_tag(&pool, alice, "mine", None)
        .await
        .expect("personal tag");
    tags::set_node_tags(
        &pool,
        alice,
        file.id,
        Some(&[space_tag.id]),
        Some(&[personal_tag.id]),
    )
    .await
    .expect("tags");
    favorites::set_favorite(&pool, alice, file.id)
        .await
        .expect("favorite");
    comments::create_comment(&pool, alice, file.id, "first")
        .await
        .expect("comment 1");
    comments::create_comment(&pool, alice, file.id, "second")
        .await
        .expect("comment 2");

    // Folder entries include aggregation.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!(
                "/api/v1/folders/{}/entries?include=tags,favorite,commentCount",
                shared.id
            ),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entries = json_body(response).await;
    let entries = entries.as_array().expect("entries");
    let file_entry = entries
        .iter()
        .find(|entry| entry["id"] == file.id.to_string())
        .expect("file entry");
    assert_eq!(file_entry["favorite"], true);
    assert_eq!(file_entry["commentCount"], 2);
    assert_eq!(file_entry["tags"]["space"][0]["name"], "work");
    assert_eq!(file_entry["tags"]["personal"][0]["name"], "mine");
    let plain_entry = entries
        .iter()
        .find(|entry| entry["id"] == plain.id.to_string())
        .expect("plain entry");
    assert_eq!(plain_entry["favorite"], false);
    assert_eq!(plain_entry["commentCount"], 0);
    assert_eq!(
        plain_entry["tags"]["space"].as_array().map(Vec::len),
        Some(0)
    );

    // Without include, optional aggregation fields are omitted.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/folders/{}/entries", shared.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let plain_entries = json_body(response).await;
    assert!(plain_entries[0].get("favorite").is_none());
    assert!(plain_entries[0].get("tags").is_none());
    assert!(plain_entries[0].get("commentCount").is_none());

    // File detail and folder detail include selected fields only.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!(
                "/api/v1/files/{}?include=tags,favorite,commentCount",
                file.id
            ),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file_body = json_body(response).await;
    assert_eq!(file_body["favorite"], true);
    assert_eq!(file_body["commentCount"], 2);
    assert_eq!(file_body["tags"]["space"][0]["name"], "work");
    assert!(file_body["versionCount"].is_number());

    let response = send(
        &app,
        request(
            Method::GET,
            &format!(
                "/api/v1/folders/{}?include=favorite,commentCount",
                shared.id
            ),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let folder_body = json_body(response).await;
    assert_eq!(folder_body["favorite"], false);
    assert_eq!(folder_body["commentCount"], 0);
    assert!(folder_body.get("tags").is_none());

    // Space entry listing supports parentId + include too.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!(
                "/api/v1/spaces/{}/entries?parent_id={}&include=tags,favorite",
                alice_space, shared.id
            ),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let space_entries = json_body(response).await;
    let file_entry = space_entries
        .as_array()
        .expect("space entries")
        .iter()
        .find(|entry| entry["id"] == file.id.to_string())
        .expect("file entry in space listing");
    assert_eq!(file_entry["favorite"], true);
    assert_eq!(file_entry["tags"]["personal"][0]["name"], "mine");
    assert!(file_entry.get("commentCount").is_none());

    // Unknown include fields are rejected.
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/files/{}?include=bogus", file.id),
            &alice_token,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn search_matches_file_and_folder_by_uuid_with_authz(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "idsearch.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap");
    let alice = create_user(&pool, admin.tenant_id, "alice-id").await;
    let bob = create_user(&pool, admin.tenant_id, "bob-id").await;
    let alice_space = personal_space(&pool, alice).await;
    let bob_space = personal_space(&pool, bob).await;
    let alice_token = token_for(&pool, alice, "alice-id-search").await;
    let app = router(AppState::with_db(pool.clone()));

    let folder = metadata::create_folder(&pool, alice, alice_space, None, "Docs")
        .await
        .expect("folder");
    let file = metadata::create_file(
        &pool,
        alice,
        alice_space,
        Some(folder.id),
        "audio-note.mp3",
        Some("audio/mpeg"),
        0,
        None,
    )
    .await
    .expect("file");
    let trashed = metadata::create_file(
        &pool,
        alice,
        alice_space,
        None,
        "trashed.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("trashed file");
    cloudfile::trash::trash_file(&pool, alice, trashed.id)
        .await
        .expect("trash file");
    let bob_file = metadata::create_file(
        &pool,
        bob,
        bob_space,
        None,
        "secret.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("bob file");

    // Exact file UUID with scope=all and scope=id.
    for scope in ["all", "id"] {
        let body = search(&app, &alice_token, &format!("q={}&scope={scope}", file.id)).await;
        assert_eq!(body["total"], 1, "scope={scope}");
        let item = &body["items"][0];
        assert_eq!(item["nodeId"], file.id.to_string());
        assert!(
            item["matchedFields"]
                .as_array()
                .expect("matchedFields")
                .iter()
                .any(|field| field == "id"),
            "expected id in matchedFields for scope={scope}: {item}"
        );
    }

    // Exact folder UUID with scope=id.
    let folder_body = search(&app, &alice_token, &format!("q={}&scope=id", folder.id)).await;
    assert_eq!(folder_body["total"], 1);
    assert_eq!(folder_body["items"][0]["kind"], "folder");
    assert_eq!(folder_body["items"][0]["nodeId"], folder.id.to_string());

    // Non-UUID query with scope=id returns 0 results cleanly.
    let non_uuid = search(&app, &alice_token, "q=not-a-uuid&scope=id").await;
    assert_eq!(non_uuid["total"], 0);
    assert!(non_uuid["items"].as_array().expect("items").is_empty());

    // Inaccessible and trashed UUIDs return 0 results.
    let bob_body = search(&app, &alice_token, &format!("q={}&scope=id", bob_file.id)).await;
    assert_eq!(bob_body["total"], 0);
    let trashed_body = search(&app, &alice_token, &format!("q={}&scope=id", trashed.id)).await;
    assert_eq!(trashed_body["total"], 0);
}
