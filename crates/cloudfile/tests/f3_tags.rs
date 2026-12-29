use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    copy,
    identity::{bootstrap_local_admin, create_api_token},
    metadata, router,
    spaces::{self, SpaceRole, ensure_personal_space},
    state::AppState,
    tags::{self, TagError},
    trash,
};
use cloudfile_storage::{S3Config, S3Storage};
use http_body_util::BodyExt;
use serde_json::{Value, json};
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

fn request(method: Method, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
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

fn storage_from_env() -> S3Storage {
    S3Storage::new(S3Config::from_env().expect("S3 env"))
}

#[sqlx::test(migrations = "./migrations")]
async fn space_and_personal_tag_permissions_and_node_tag_replacement(pool: PgPool) {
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
    let carol = create_user(&pool, admin.tenant_id, "carol").await;
    let team = spaces::create_team(&pool, alice, "Tag Team", "")
        .await
        .expect("team");
    let space = spaces::create_team_space(&pool, alice, team.id, "Shared", "")
        .await
        .expect("space");
    spaces::set_space_member_role(&pool, alice, space.id, bob, SpaceRole::Editor)
        .await
        .expect("bob editor");
    spaces::set_space_member_role(&pool, alice, space.id, carol, SpaceRole::Viewer)
        .await
        .expect("carol viewer");
    let file = metadata::create_file(
        &pool,
        alice,
        space.id,
        None,
        "doc.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");

    // Viewers cannot create space tags; editors can create but only admins manage definitions.
    assert!(matches!(
        tags::create_space_tag(&pool, carol, space.id, "Nope", None).await,
        Err(TagError::Forbidden)
    ));
    let tag = tags::create_space_tag(&pool, bob, space.id, "Urgent", Some("#ff0000"))
        .await
        .expect("editor creates tag");
    assert!(matches!(
        tags::create_space_tag(&pool, alice, space.id, " urgent ", None).await,
        Err(TagError::Conflict(_))
    ));
    assert!(matches!(
        tags::update_tag(&pool, bob, tag.id, Some("Renamed"), None).await,
        Err(TagError::Forbidden)
    ));
    assert!(matches!(
        tags::delete_tag(&pool, bob, tag.id).await,
        Err(TagError::Forbidden)
    ));
    let tag = tags::update_tag(
        &pool,
        alice,
        tag.id,
        Some("Priority"),
        Some(Some("#00ff00")),
    )
    .await
    .expect("owner updates tag");
    assert_eq!(tag.name, "Priority");
    assert_eq!(tag.color.as_deref(), Some("#00ff00"));

    // Personal tags are owner-only and may be attached by any viewer of the node.
    let carol_tag = tags::create_personal_tag(&pool, carol, "Carol Only", None)
        .await
        .expect("carol personal tag");
    let bob_tag = tags::create_personal_tag(&pool, bob, "Bob Only", None)
        .await
        .expect("bob personal tag");
    assert!(matches!(
        tags::create_personal_tag(&pool, bob, "bob only", None).await,
        Err(TagError::Conflict(_))
    ));
    assert!(matches!(
        tags::set_node_tags(&pool, carol, file.id, Some(&[tag.id]), None).await,
        Err(TagError::Forbidden)
    ));
    let carol_tags = tags::set_node_tags(&pool, carol, file.id, None, Some(&[carol_tag.id]))
        .await
        .expect("carol personal tag assignment");
    assert!(carol_tags.space.is_empty());
    assert_eq!(carol_tags.personal.len(), 1);

    let bob_tags = tags::set_node_tags(&pool, bob, file.id, Some(&[tag.id]), Some(&[bob_tag.id]))
        .await
        .expect("editor assigns space and personal tag");
    assert_eq!(bob_tags.space.len(), 1);
    assert_eq!(bob_tags.personal.len(), 1);

    // Each actor only sees their own personal tags.
    let alice_view = tags::get_node_tags(&pool, alice, file.id)
        .await
        .expect("alice reads tags");
    assert_eq!(alice_view.space.len(), 1);
    assert!(alice_view.personal.is_empty());

    // HTTP contract: read tags, replace empty space tag set, list personal tags, delete definition.
    let alice_token = token_for(&pool, alice, "alice-tags").await;
    let bob_token = token_for(&pool, bob, "bob-tags").await;
    let app = router(AppState::with_db(pool.clone()));
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/nodes/{}/tags", file.id),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["space"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["space"][0]["name"], "Priority");
    assert_eq!(body["personal"].as_array().map(Vec::len), Some(0));

    let response = send(
        &app,
        request(
            Method::PUT,
            &format!("/api/v1/nodes/{}/tags", file.id),
            &alice_token,
            Some(json!({ "spaceTagIds": [] })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["space"].as_array().map(Vec::len), Some(0));
    assert_eq!(body["personal"].as_array().map(Vec::len), Some(0));

    let response = send(
        &app,
        request(Method::GET, "/api/v1/tags/personal", &bob_token, None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body.as_array().map(Vec::len), Some(1));
    assert_eq!(body[0]["id"], bob_tag.id.to_string());

    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/tags/{}", tag.id),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM node_tag WHERE tag_id = $1")
        .bind(tag.id)
        .fetch_one(&pool)
        .await
        .expect("tag assignments removed");
    assert_eq!(remaining, 0);
    let carol_view = tags::get_node_tags(&pool, carol, file.id)
        .await
        .expect("carol still sees personal tag");
    assert_eq!(carol_view.personal.len(), 1);
    assert_eq!(carol_view.personal[0].id, carol_tag.id);
}

#[sqlx::test(migrations = "./migrations")]
async fn copy_move_trash_restore_and_purge_preserve_or_cascade_tags(pool: PgPool) {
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
    let source_space = personal_space(&pool, alice).await;
    let team = spaces::create_team(&pool, alice, "Copy Team", "")
        .await
        .expect("team");
    let target_space = spaces::create_team_space(&pool, alice, team.id, "Target", "")
        .await
        .expect("target space");
    let storage = storage_from_env();

    let source_tag = tags::create_space_tag(&pool, alice, source_space, "Shared", None)
        .await
        .expect("source space tag");
    let personal_tag = tags::create_personal_tag(&pool, alice, "Mine", None)
        .await
        .expect("personal tag");
    let file = metadata::create_file(
        &pool,
        alice,
        source_space,
        None,
        "tagged.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");
    tags::set_node_tags(
        &pool,
        alice,
        file.id,
        Some(&[source_tag.id]),
        Some(&[personal_tag.id]),
    )
    .await
    .expect("initial tags");

    // Copy creates/reuses matching named space tags in the target space and copies personal tags.
    let copied = copy::copy_file(
        &pool,
        &storage,
        alice,
        file.id,
        Some(target_space.id),
        None,
        None,
        1_000_000,
    )
    .await
    .expect("copy");
    let copied_tags = tags::get_node_tags(&pool, alice, copied.id)
        .await
        .expect("copied tags");
    assert_eq!(copied_tags.space.len(), 1);
    assert_eq!(copied_tags.space[0].name, "Shared");
    assert_ne!(copied_tags.space[0].id, source_tag.id);
    assert_eq!(copied_tags.space[0].space_id, Some(target_space.id));
    assert_eq!(copied_tags.personal.len(), 1);
    assert_eq!(copied_tags.personal[0].id, personal_tag.id);

    // Moving within the space preserves tags.
    let folder = metadata::create_folder(&pool, alice, source_space, None, "Archive")
        .await
        .expect("folder");
    metadata::move_file(&pool, alice, file.id, Some(folder.id))
        .await
        .expect("move");
    let moved_tags = tags::get_node_tags(&pool, alice, file.id)
        .await
        .expect("moved tags");
    assert_eq!(moved_tags.space.len(), 1);
    assert_eq!(moved_tags.personal.len(), 1);

    // Tags are hidden while the node is in the recycle bin, preserved by restore and
    // removed by purge via ON DELETE CASCADE.
    trash::trash_node(&pool, alice, file.id)
        .await
        .expect("trash");
    assert!(matches!(
        tags::get_node_tags(&pool, alice, file.id).await,
        Err(TagError::NotFound)
    ));
    trash::restore_node(&pool, alice, file.id)
        .await
        .expect("restore");
    let restored = tags::get_node_tags(&pool, alice, file.id)
        .await
        .expect("restored tags");
    assert_eq!(restored.space.len(), 1);
    assert_eq!(restored.personal.len(), 1);

    trash::trash_node(&pool, alice, file.id)
        .await
        .expect("trash again");
    trash::purge_node(&pool, alice, file.id)
        .await
        .expect("purge");
    let assignments: i64 = sqlx::query_scalar("SELECT count(*) FROM node_tag WHERE node_id = $1")
        .bind(file.id)
        .fetch_one(&pool)
        .await
        .expect("assignments");
    assert_eq!(assignments, 0);
    let node_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM node WHERE id = $1)")
        .bind(file.id)
        .fetch_one(&pool)
        .await
        .expect("node exists");
    assert!(!node_exists);
    // The copied node and tags remain intact.
    let copied_after = tags::get_node_tags(&pool, alice, copied.id)
        .await
        .expect("copied remains");
    assert_eq!(copied_after.space.len(), 1);
    assert_eq!(copied_after.personal.len(), 1);
}
