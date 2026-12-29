use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use cloudfile::{
    comments::{self, CommentError},
    identity::{bootstrap_local_admin, create_api_token},
    metadata, router,
    spaces::{self, SpaceRole, ensure_personal_space},
    state::AppState,
    trash,
};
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

#[sqlx::test(migrations = "./migrations")]
async fn comments_permissions_edit_hard_delete_audit_and_lifecycle(pool: PgPool) {
    let admin = bootstrap_local_admin(
        &pool,
        "default",
        "Default tenant",
        "root.admin",
        "stage1-admin-password",
    )
    .await
    .expect("bootstrap");
    let other_admin = bootstrap_local_admin(
        &pool,
        "other",
        "Other tenant",
        "other.admin",
        "stage1-admin-password",
    )
    .await
    .expect("other bootstrap");
    let alice = create_user(&pool, admin.tenant_id, "alice").await;
    let bob = create_user(&pool, admin.tenant_id, "bob").await;
    let carol = create_user(&pool, admin.tenant_id, "carol").await;
    let dave = create_user(&pool, admin.tenant_id, "dave").await;
    let team = spaces::create_team(&pool, alice, "Comment Team", "")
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
        "notes.txt",
        Some("text/plain"),
        0,
        None,
    )
    .await
    .expect("file");

    // Viewer+ can comment; bodies are trimmed/normalized and validated.
    let first = comments::create_comment(&pool, alice, file.id, "  First\r\nline2  ")
        .await
        .expect("alice comment");
    assert_eq!(first.body, "First\nline2");
    assert_eq!(first.author_name, "alice");
    assert!(first.edited_at.is_none());
    let second = comments::create_comment(&pool, carol, file.id, "Carol note")
        .await
        .expect("carol comment");
    let third = comments::create_comment(&pool, bob, file.id, "Bob\tnote")
        .await
        .expect("bob comment");
    assert!(matches!(
        comments::create_comment(&pool, alice, file.id, "   ").await,
        Err(CommentError::Validation(_))
    ));
    let long = "x".repeat(4001);
    assert!(matches!(
        comments::create_comment(&pool, alice, file.id, &long).await,
        Err(CommentError::Validation(_))
    ));
    assert!(matches!(
        comments::create_comment(&pool, alice, file.id, "bad\x07bell").await,
        Err(CommentError::Validation(_))
    ));

    // Unrelated tenant members and other-tenant platform admins cannot access.
    assert!(matches!(
        comments::list_comments(&pool, dave, file.id, 50, 0).await,
        Err(CommentError::Forbidden)
    ));
    assert!(matches!(
        comments::create_comment(&pool, dave, file.id, "nope").await,
        Err(CommentError::Forbidden)
    ));
    assert!(matches!(
        comments::list_comments(&pool, other_admin.id, file.id, 50, 0).await,
        Err(CommentError::NotFound)
    ));
    assert!(matches!(
        comments::delete_comment(&pool, other_admin.id, first.id).await,
        Err(CommentError::NotFound)
    ));

    // Chronological pagination.
    let page = comments::list_comments(&pool, alice, file.id, 2, 0)
        .await
        .expect("page 1");
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].id, first.id);
    assert_eq!(page.items[1].id, second.id);
    let page2 = comments::list_comments(&pool, alice, file.id, 2, 2)
        .await
        .expect("page 2");
    assert_eq!(page2.items.len(), 1);
    assert_eq!(page2.items[0].id, third.id);

    // Only the author can edit; edits set editedAt and preserve createdAt.
    let edited = comments::update_comment(&pool, bob, third.id, "Bob edited")
        .await
        .expect("bob edits own");
    assert_eq!(edited.body, "Bob edited");
    assert!(edited.edited_at.is_some());
    assert_eq!(edited.created_at, third.created_at);
    assert!(matches!(
        comments::update_comment(&pool, bob, first.id, "hijack").await,
        Err(CommentError::Forbidden)
    ));
    assert!(matches!(
        comments::update_comment(&pool, alice, third.id, "owner edit").await,
        Err(CommentError::Forbidden)
    ));

    // Authors can delete their own; editors cannot delete others.
    assert!(matches!(
        comments::delete_comment(&pool, bob, first.id).await,
        Err(CommentError::Forbidden)
    ));
    comments::delete_comment(&pool, carol, second.id)
        .await
        .expect("carol deletes own");
    let deleted_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM node_comment WHERE id = $1")
        .bind(second.id)
        .fetch_one(&pool)
        .await
        .expect("hard delete check");
    assert_eq!(deleted_rows, 0);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log \
         WHERE action = 'comment.deleted' AND target_id = $1 \
           AND metadata->>'hardDeleted' = 'true'",
    )
    .bind(second.id)
    .fetch_one(&pool)
    .await
    .expect("audit row");
    assert_eq!(audit_count, 1);

    // Space owner/admin and platform admin can delete other users' comments.
    comments::delete_comment(&pool, alice, third.id)
        .await
        .expect("owner deletes any");
    let fourth = comments::create_comment(&pool, carol, file.id, "For platform admin")
        .await
        .expect("fourth");
    comments::delete_comment(&pool, admin.id, fourth.id)
        .await
        .expect("platform admin deletes any");
    assert!(matches!(
        comments::delete_comment(&pool, admin.id, Uuid::now_v7()).await,
        Err(CommentError::NotFound)
    ));

    // HTTP routes and DTOs.
    let alice_token = token_for(&pool, alice, "alice-comments").await;
    let app = router(AppState::with_db(pool.clone()));
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/nodes/{}/comments", file.id),
            &alice_token,
            Some(json!({ "body": "HTTP comment" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = json_body(response).await;
    assert_eq!(created["authorName"], "alice");
    assert_eq!(created["body"], "HTTP comment");
    let comment_id = created["id"].as_str().expect("comment id");
    let response = send(
        &app,
        request(
            Method::PATCH,
            &format!("/api/v1/comments/{comment_id}"),
            &alice_token,
            Some(json!({ "body": "HTTP edited" })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["body"], "HTTP edited");
    assert!(updated["editedAt"].is_string());
    let response = send(
        &app,
        request(
            Method::POST,
            &format!("/api/v1/nodes/{}/comments", file.id),
            &alice_token,
            Some(json!({ "body": " " })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(
        &app,
        request(
            Method::GET,
            &format!("/api/v1/nodes/{}/comments?limit=10", file.id),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let listed = json_body(response).await;
    assert!(listed["total"].as_i64().unwrap_or(0) >= 2);
    let response = send(
        &app,
        request(
            Method::DELETE,
            &format!("/api/v1/comments/{comment_id}"),
            &alice_token,
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Trash hides comments, restore reveals them, purge cascades.
    let retained = comments::create_comment(&pool, alice, file.id, "Retained")
        .await
        .expect("retained");
    trash::trash_node(&pool, alice, file.id)
        .await
        .expect("trash");
    assert!(matches!(
        comments::list_comments(&pool, alice, file.id, 50, 0).await,
        Err(CommentError::NotFound)
    ));
    assert!(matches!(
        comments::update_comment(&pool, alice, retained.id, "edit trashed").await,
        Err(CommentError::NotFound)
    ));
    trash::restore_node(&pool, alice, file.id)
        .await
        .expect("restore");
    let restored = comments::list_comments(&pool, alice, file.id, 50, 0)
        .await
        .expect("restored");
    assert!(restored.items.iter().any(|item| item.id == retained.id));
    trash::trash_node(&pool, alice, file.id)
        .await
        .expect("trash again");
    trash::purge_node(&pool, alice, file.id)
        .await
        .expect("purge");
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM node_comment WHERE node_id = $1")
        .bind(file.id)
        .fetch_one(&pool)
        .await
        .expect("comment cascade");
    assert_eq!(remaining, 0);
}
