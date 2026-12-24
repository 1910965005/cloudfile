use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::Response,
};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use http_body::{Body as HttpBody, Frame};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::SCOPE_SPACES_READ,
    },
    state::AppState,
    sync::{self, SyncChange, SyncNodePayload},
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotQuery {
    pub limit: Option<i64>,
    #[serde(rename = "pageToken", alias = "page_token")]
    pub page_token: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangesQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncNodeStateDto {
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub size_bytes: Option<i64>,
    pub content_type: Option<String>,
    pub blob_id: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
}

impl From<SyncNodePayload> for SyncNodeStateDto {
    fn from(payload: SyncNodePayload) -> Self {
        Self {
            name: payload.name,
            parent_id: payload.parent_id,
            size_bytes: payload.size_bytes,
            content_type: payload.content_type,
            blob_id: payload.blob_id,
            updated_at: payload.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotEntryDto {
    pub node_type: String,
    pub node_id: Uuid,
    pub payload: SyncNodeStateDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotResponse {
    pub space_id: Uuid,
    pub generation: i64,
    pub cursor: String,
    pub entries: Vec<SyncSnapshotEntryDto>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangeDto {
    pub seq: i64,
    pub node_type: String,
    pub node_id: Uuid,
    pub operation: String,
    pub payload: Option<SyncNodeStateDto>,
}

impl From<SyncChange> for SyncChangeDto {
    fn from(change: SyncChange) -> Self {
        let payload = if change.operation == "upsert" {
            serde_json::from_value::<SyncNodePayload>(change.payload)
                .ok()
                .map(SyncNodeStateDto::from)
        } else {
            None
        };
        Self {
            seq: change.seq,
            node_type: change.node_type,
            node_id: change.node_id,
            operation: change.operation,
            payload,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangesResponse {
    pub space_id: Uuid,
    pub generation: i64,
    pub changes: Vec<SyncChangeDto>,
    pub next_cursor: String,
    pub has_more: bool,
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

struct SseBody {
    rx: tokio::sync::mpsc::Receiver<Result<Bytes, BoxError>>,
}

impl HttpBody for SseBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(Ok(bytes))) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(error))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Return a consistent snapshot page and opaque cursor for a space.
#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}/sync/snapshot",
    tag = "sync",
    operation_id = "getSyncSnapshot",
    params(
        ("space_id" = Uuid, Path, description = "Space ID"),
        ("limit" = Option<i64>, Query, description = "Page size (1-1000)"),
        ("pageToken" = Option<String>, Query, description = "Opaque snapshot page token")
    ),
    responses(
        (status = 200, description = "Snapshot page", body = SyncSnapshotResponse),
        (status = 400, description = "Invalid page token", body = ErrorResponse),
        (status = 404, description = "Space not found", body = ErrorResponse),
        (status = 410, description = "Snapshot generation changed; restart snapshot", body = ErrorResponse)
    )
)]
pub async fn get_sync_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Query(query): Query<SyncSnapshotQuery>,
) -> Result<Json<SyncSnapshotResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let page = sync::snapshot_space(
        db,
        context.user.id,
        space_id,
        query.limit,
        query.page_token.as_deref(),
    )
    .await?;
    Ok(Json(SyncSnapshotResponse {
        space_id: page.space_id,
        generation: page.generation,
        cursor: page.cursor.encode(),
        entries: page
            .entries
            .into_iter()
            .map(|entry| SyncSnapshotEntryDto {
                node_type: entry.node_type,
                node_id: entry.node_id,
                payload: SyncNodeStateDto::from(entry.payload),
            })
            .collect(),
        next_page_token: page.next_page_token,
    }))
}

/// Pull incremental changes after an opaque cursor.
#[utoipa::path(
    get,
    path = "/api/v1/spaces/{space_id}/changes",
    tag = "sync",
    operation_id = "getSyncChanges",
    params(
        ("space_id" = Uuid, Path, description = "Space ID"),
        ("cursor" = String, Query, description = "Opaque cursor v1:<generation>:<seq>"),
        ("limit" = Option<i64>, Query, description = "Page size (1-1000)")
    ),
    responses(
        (status = 200, description = "Incremental changes", body = SyncChangesResponse),
        (status = 400, description = "Invalid cursor", body = ErrorResponse),
        (status = 404, description = "Space not found", body = ErrorResponse),
        (status = 410, description = "Cursor expired or generation changed; resync snapshot", body = ErrorResponse)
    )
)]
pub async fn get_sync_changes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(space_id): Path<Uuid>,
    Query(query): Query<SyncChangesQuery>,
) -> Result<Json<SyncChangesResponse>, ApiError> {
    let db = database(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let cursor = query.cursor.as_deref().unwrap_or_default();
    let page = sync::pull_changes(db, context.user.id, space_id, cursor, query.limit).await?;
    Ok(Json(SyncChangesResponse {
        space_id: page.space_id,
        generation: page.generation,
        changes: page.changes.into_iter().map(SyncChangeDto::from).collect(),
        next_cursor: page.next_cursor.encode(),
        has_more: page.has_more,
    }))
}

async fn can_access_space(db: &sqlx::PgPool, user_id: Uuid, space_id: Uuid) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS( \
             SELECT 1 FROM space_member sm \
             JOIN app_user u \
               ON u.id = sm.user_id AND u.tenant_id = sm.tenant_id \
             WHERE sm.space_id = $1 AND sm.user_id = $2 AND u.status = 'active' \
         )",
    )
    .bind(space_id)
    .bind(user_id)
    .fetch_one(db)
    .await
    .unwrap_or(false)
}

fn sse_event(event: &str, data: &str) -> Bytes {
    Bytes::from(format!("event: {event}\ndata: {data}\n\n"))
}

/// Server-Sent Events wake-up stream. Notifications contain only `spaceId` +
/// `seq` (or access/resync hints), never node metadata; clients pull changes
/// by cursor for correctness.
#[utoipa::path(
    get,
    path = "/api/v1/sync/events",
    tag = "sync",
    operation_id = "streamSyncEvents",
    responses(
        (status = 200, description = "SSE stream of lightweight change hints", body = String, content_type = "text/event-stream"),
        (status = 401, description = "Unauthenticated", body = ErrorResponse),
        (status = 403, description = "API token lacks spaces:read", body = ErrorResponse),
        (status = 503, description = "Database or sync hub unavailable", body = ErrorResponse)
    )
)]
pub async fn stream_sync_events(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let db = database(&state)?.clone();
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let hub = state
        .sync_hub()
        .cloned()
        .ok_or_else(|| ApiError::service_unavailable("sync notification hub is not configured"))?;
    let mut receiver = hub.subscribe();
    let user_id = context.user.id;
    let heartbeat_seconds = std::env::var("CLOUDFILE_SYNC_SSE_HEARTBEAT_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| (5..=300).contains(value))
        .unwrap_or(25);
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, BoxError>>(32);
    tokio::spawn(async move {
        if tx
            .send(Ok(Bytes::from_static(b"retry: 3000\n\n")))
            .await
            .is_err()
        {
            return;
        }
        let mut heartbeat = tokio::time::interval(Duration::from_secs(heartbeat_seconds));
        heartbeat.tick().await;
        loop {
            tokio::select! {
                notice = receiver.recv() => {
                    match notice {
                        Ok(notice) => {
                            if notice.access_changed {
                                let data = json!({ "reason": "spaces_changed" }).to_string();
                                if tx.send(Ok(sse_event("access_changed", &data))).await.is_err() {
                                    break;
                                }
                                continue;
                            }
                            let (Some(space_id), Some(seq)) = (notice.space_id, notice.seq) else {
                                continue;
                            };
                            if !can_access_space(&db, user_id, space_id).await {
                                continue;
                            }
                            let data = json!({
                                "spaceId": space_id,
                                "seq": seq,
                                "resetRequired": notice.reset_required,
                            })
                            .to_string();
                            if tx.send(Ok(sse_event("change", &data))).await.is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(user_id = %user_id, skipped, "SSE client lagged; asking for resync");
                            let data = json!({ "reason": "lagged" }).to_string();
                            if tx.send(Ok(sse_event("resync", &data))).await.is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = heartbeat.tick() => {
                    if tx.send(Ok(Bytes::from_static(b": ping\n\n"))).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("X-Accel-Buffering", "no")
        .body(Body::new(SseBody { rx }))
        .map_err(|_| ApiError::internal("failed to build SSE response"))
}
