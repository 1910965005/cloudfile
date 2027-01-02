use std::{
    collections::BTreeMap,
    pin::Pin,
    task::{Context, Poll},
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
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    download::{self, DownloadError},
    http::{
        error::{ApiError, ErrorResponse},
        session::{authenticate, database, require_scope},
        spaces::SCOPE_SPACES_READ,
    },
    state::AppState,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    /// Optional client preference: `proxy` or `direct`.
    pub preferred_mode: Option<String>,
    /// Whether the server may fall back to its default mode.
    pub allow_fallback: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTicketDto {
    pub file_id: Uuid,
    pub name: String,
    pub size_bytes: i64,
    pub content_type: Option<String>,
    pub mode: String,
    pub requested_mode: Option<String>,
    pub fallback_used: bool,
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: Option<DateTime<Utc>>,
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Bounded channel body for S3 response streams; keeps memory usage constant
/// regardless of object size and stops reading when the client disconnects.
struct DownloadBody {
    rx: tokio::sync::mpsc::Receiver<Result<Bytes, BoxError>>,
}

impl HttpBody for DownloadBody {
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

pub(crate) fn stream_body(mut stream: cloudfile_storage::ObjectStream) -> Body {
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        while let Some(chunk) = stream.next_chunk().await {
            match chunk {
                Ok(bytes) => {
                    if bytes.is_empty() {
                        continue;
                    }
                    if tx.send(Ok(bytes)).await.is_err() {
                        break;
                    }
                }
                Err(error) => {
                    let _ = tx.send(Err(Box::new(error) as BoxError)).await;
                    break;
                }
            }
        }
    });
    Body::new(DownloadBody { rx })
}

fn storage(state: &AppState) -> Result<&cloudfile_storage::S3Storage, ApiError> {
    state
        .storage()
        .ok_or_else(|| ApiError::service_unavailable("object storage is not configured"))
}

fn quote_etag(raw: &str) -> String {
    if raw.starts_with('"') || raw.starts_with("W/\"") {
        raw.to_owned()
    } else {
        format!("\"{raw}\"")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileContentQuery {
    /// Optional disposition: `attachment` (default) or `inline` (safe MIME allowlist only).
    pub disposition: Option<String>,
}

pub(crate) fn range_not_satisfiable(size: u64) -> Result<Response, ApiError> {
    Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_RANGE, format!("bytes */{size}"))
        .body(Body::empty())
        .map_err(|_| ApiError::internal("failed to build download response"))
}

/// Decide a download mode, returning a presigned URL for direct mode or the
/// proxy content path for proxy mode.
#[utoipa::path(
    post,
    path = "/api/v1/files/{file_id}/download",
    tag = "downloads",
    operation_id = "downloadFile",
    params(("file_id" = Uuid, Path, description = "File ID")),
    request_body = DownloadRequest,
    responses(
        (status = 200, description = "Download target and mode decision", body = DownloadTicketDto),
        (status = 400, description = "Invalid mode or fallback policy", body = ErrorResponse),
        (status = 404, description = "File not found", body = ErrorResponse)
    )
)]
pub async fn download_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
    Json(request): Json<DownloadRequest>,
) -> Result<Json<DownloadTicketDto>, ApiError> {
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let plan = download::plan_download_with_deduper(
        db,
        storage,
        context.user.id,
        file_id,
        request.preferred_mode.as_deref(),
        request.allow_fallback.unwrap_or(false),
        state.download_settings(),
        Some(state.access_audit_deduper()),
    )
    .await?;
    let ticket = match plan.presigned {
        Some(signed) => DownloadTicketDto {
            file_id: plan.file.id,
            name: plan.file.name,
            size_bytes: plan.file.size_bytes,
            content_type: plan.file.content_type,
            mode: plan.mode,
            requested_mode: plan.requested_mode,
            fallback_used: plan.fallback_used,
            method: signed.method.to_owned(),
            url: signed.url,
            headers: signed.headers,
            expires_at: Some(signed.expires_at),
        },
        None => DownloadTicketDto {
            file_id: plan.file.id,
            name: plan.file.name,
            size_bytes: plan.file.size_bytes,
            content_type: plan.file.content_type,
            mode: plan.mode,
            requested_mode: plan.requested_mode,
            fallback_used: plan.fallback_used,
            method: "GET".to_owned(),
            url: format!("/api/v1/files/{}/content", plan.file.id),
            headers: BTreeMap::new(),
            expires_at: None,
        },
    };
    Ok(Json(ticket))
}

/// Proxy-stream file content with optional single-range support.
#[utoipa::path(
    get,
    path = "/api/v1/files/{file_id}/content",
    tag = "downloads",
    operation_id = "downloadFileContent",
    params(
        ("file_id" = Uuid, Path, description = "File ID"),
        ("disposition" = Option<String>, Query, description = "Optional disposition: attachment (default) or inline (safe MIME allowlist only)"),
        ("range" = Option<String>, Header, description = "Optional bytes range, e.g. bytes=0-1023")
    ),
    responses(
        (status = 200, description = "File content stream", body = String, content_type = "application/octet-stream"),
        (status = 206, description = "Partial file content stream", body = String, content_type = "application/octet-stream"),
        (status = 400, description = "Invalid Range header or disposition", body = ErrorResponse),
        (status = 404, description = "File not found", body = ErrorResponse),
        (status = 416, description = "Range not satisfiable")
    )
)]
pub async fn download_file_content(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<Uuid>,
    Query(query): Query<FileContentQuery>,
) -> Result<Response, ApiError> {
    let disposition_mode = download::parse_disposition_mode(query.disposition.as_deref())?;
    let db = database(&state)?;
    let storage = storage(&state)?;
    let context = authenticate(&state, &headers).await?;
    require_scope(&context, SCOPE_SPACES_READ)?;
    let range_header = headers
        .get(header::RANGE)
        .map(|value| {
            value
                .to_str()
                .map_err(|_| ApiError::bad_request("Range header is not valid ASCII"))
        })
        .transpose()?;
    let prepared = match download::prepare_proxy_download_with_options(
        db,
        storage,
        context.user.id,
        file_id,
        range_header,
        download::ProxyDownloadOptions {
            disposition: disposition_mode,
            record_audit: true,
            mode_label: "proxy",
            deduper: Some(state.access_audit_deduper()),
        },
    )
    .await
    {
        Ok(prepared) => prepared,
        Err(DownloadError::RangeNotSatisfiable(size)) => return range_not_satisfiable(size),
        Err(error) => return Err(error.into()),
    };

    let (status, expected_length) = match prepared.range {
        Some(range) => (StatusCode::PARTIAL_CONTENT, range.length()),
        None => (StatusCode::OK, prepared.size_bytes),
    };
    let (content_disposition, is_inline) = download::content_disposition_for(
        &prepared.file.name,
        &prepared.content_type,
        disposition_mode,
    );
    let mut builder = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, &prepared.content_type)
        .header(header::CONTENT_DISPOSITION, content_disposition)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_LENGTH, expected_length.to_string());
    if is_inline && download::needs_inline_sandbox_csp(&prepared.content_type) {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, "sandbox");
    }
    if let Some(range) = prepared.range {
        builder = builder.header(
            header::CONTENT_RANGE,
            range.content_range(prepared.size_bytes),
        );
    }

    let (body, etag) = match prepared.object_key {
        None => (Body::empty(), None),
        Some(key) => {
            let stream = storage
                .get_object_stream(&key, prepared.range.map(|range| (range.start, range.end)))
                .await
                .map_err(DownloadError::from)?;
            if stream.content_length != expected_length {
                tracing::warn!(
                    file_id = %prepared.file.id,
                    expected = expected_length,
                    actual = stream.content_length,
                    "object storage returned an unexpected content length"
                );
                return Err(ApiError::bad_gateway(
                    "object storage returned an unexpected content length",
                ));
            }
            let etag = stream.etag.as_deref().map(quote_etag);
            (stream_body(stream), etag)
        }
    };
    if let Some(etag) = etag {
        builder = builder.header(header::ETAG, etag);
    }
    builder
        .body(body)
        .map_err(|_| ApiError::internal("failed to build download response"))
}
