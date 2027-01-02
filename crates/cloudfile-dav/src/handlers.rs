use std::{
    pin::Pin,
    task::{Context, Poll},
    time::{Duration as StdDuration, Instant},
};

use axum::{
    body::{Body, Bytes},
    extract::{OriginalUri, State},
    http::{HeaderMap, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, SecondsFormat, Utc};
use http_body::{Body as HttpBody, Frame};
use http_body_util::BodyExt;
use uuid::Uuid;

use cloudfile::{
    audit::AccessAuditDeduper,
    copy::{self, CopyError},
    download::{self, ContentDispositionMode, DownloadError, ProxyDownloadOptions},
    identity::{self, AuthContext, AuthMethod},
    metadata,
    spaces::{self, Space, SpaceRole},
    trash::{self, TrashError},
    upload::{self, CreateUpload, UploadError, UploadSettings},
};

use crate::{
    error::DavError,
    lock::{self, ActiveLock},
    path::{
        DavPath, Node, ResolvedNode, SpaceContext, encode_segment, list_children, lookup_child,
        map_metadata_error, parse_dav_path, relative_lock_path, resolve_node, resolve_parent,
        space_context,
    },
    settings::DavSettings,
    xml,
};

const SCOPE_READ: &str = "spaces:read";
const SCOPE_WRITE: &str = "spaces:write";
const DAV_ALLOW: &str =
    "OPTIONS, PROPFIND, GET, HEAD, PUT, MKCOL, DELETE, MOVE, COPY, LOCK, UNLOCK";
const MAX_SINGLE_UPLOAD: i64 = 5 * 1024 * 1024 * 1024;
const MAX_XML_BODY: usize = 256 * 1024;

#[derive(Clone)]
pub struct DavState {
    pub pool: sqlx::PgPool,
    pub storage: cloudfile_storage::S3Storage,
    pub settings: DavSettings,
    pub upload: UploadSettings,
    pub upload_streams: std::sync::Arc<tokio::sync::Semaphore>,
    pub rate: std::sync::Arc<tokio::sync::Mutex<std::collections::HashMap<Uuid, (Instant, u64)>>>,
    pub access_audit_deduper: AccessAuditDeduper,
}

impl DavState {
    pub fn new(
        pool: sqlx::PgPool,
        storage: cloudfile_storage::S3Storage,
        settings: DavSettings,
    ) -> Self {
        Self {
            pool,
            storage,
            settings,
            upload: UploadSettings::default(),
            upload_streams: std::sync::Arc::new(tokio::sync::Semaphore::new(
                UploadSettings::default().max_concurrent_streams,
            )),
            rate: std::sync::Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new())),
            access_audit_deduper: AccessAuditDeduper::default(),
        }
    }

    pub fn with_upload_settings(mut self, upload: UploadSettings) -> Self {
        self.upload = upload;
        self.upload_streams = std::sync::Arc::new(tokio::sync::Semaphore::new(
            upload.sanitized().max_concurrent_streams,
        ));
        self
    }
}

struct DavAuth {
    #[allow(dead_code)]
    context: AuthContext,
    actor_id: Uuid,
    token_key: Uuid,
}

pub async fn healthz() -> Response {
    json_response(
        StatusCode::OK,
        serde_json::json!({
            "status": "ok",
            "service": "cloudfile-dav",
            "version": env!("CARGO_PKG_VERSION"),
        }),
    )
}

pub async fn readyz(State(state): State<DavState>) -> Response {
    let database = match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.pool)
        .await
    {
        Ok(_) => "ok",
        Err(error) => {
            tracing::warn!(error = %error, "dav database readiness check failed");
            "unavailable"
        }
    };
    let storage = match state.storage.check_bucket().await {
        Ok(()) => "ok",
        Err(error) => {
            tracing::warn!(error = %error, "dav storage readiness check failed");
            "unavailable"
        }
    };
    let ready = database == "ok" && storage == "ok";
    let status = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    json_response(
        status,
        serde_json::json!({
            "status": if ready { "ready" } else { "not_ready" },
            "database": database,
            "storage": storage,
        }),
    )
}

fn json_response(status: StatusCode, value: serde_json::Value) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(value.to_string()))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

pub async fn dispatch(
    State(state): State<DavState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    match dispatch_inner(state, uri, method, headers, body).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

async fn dispatch_inner(
    state: DavState,
    uri: Uri,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, DavError> {
    if method == Method::OPTIONS {
        return Ok(options_response());
    }
    let path = parse_dav_path(uri.path())?;
    let scope = match method.as_str() {
        "PROPFIND" | "GET" | "HEAD" => SCOPE_READ,
        "PUT" | "MKCOL" | "DELETE" | "MOVE" | "COPY" | "LOCK" | "UNLOCK" => SCOPE_WRITE,
        _ => return Err(DavError::method_not_allowed(DAV_ALLOW)),
    };
    let auth = authenticate(&state, &headers, scope).await?;
    rate_limit(&state, &auth).await?;

    match method.as_str() {
        "PROPFIND" => handle_propfind(&state, &auth, &path, &headers, body).await,
        "GET" | "HEAD" => {
            let space = require_space(&state, &auth, &path).await?;
            let segments = path_segments(&path);
            handle_get_head(
                &state,
                &auth,
                &space,
                &segments,
                &headers,
                method == Method::HEAD,
            )
            .await
        }
        "PUT" => {
            let space = require_space(&state, &auth, &path).await?;
            let segments = path_segments(&path);
            handle_put(&state, &auth, &space, &segments, &headers, body).await
        }
        "MKCOL" => {
            let space = require_space(&state, &auth, &path).await?;
            let segments = path_segments(&path);
            handle_mkcol(&state, &auth, &space, &segments, &headers, body).await
        }
        "DELETE" => {
            let space = require_space(&state, &auth, &path).await?;
            let segments = path_segments(&path);
            handle_delete(&state, &auth, &space, &segments, &headers).await
        }
        "MOVE" | "COPY" => {
            let space = require_space(&state, &auth, &path).await?;
            let segments = path_segments(&path);
            handle_move_copy(
                &state,
                &auth,
                &space,
                &segments,
                &headers,
                body,
                method.as_str() == "MOVE",
            )
            .await
        }
        "LOCK" => {
            let space = require_space(&state, &auth, &path).await?;
            let segments = path_segments(&path);
            handle_lock(&state, &auth, &space, &segments, &headers, body).await
        }
        "UNLOCK" => {
            let space = require_space(&state, &auth, &path).await?;
            let segments = path_segments(&path);
            handle_unlock(&state, &auth, &space, &segments, &headers).await
        }
        _ => Err(DavError::method_not_allowed(DAV_ALLOW)),
    }
}

fn options_response() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header("DAV", "1, 2")
        .header(header::ALLOW, DAV_ALLOW)
        .header("MS-Author-Via", "DAV")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, "0")
        .body(Body::empty())
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

async fn require_space(
    state: &DavState,
    auth: &DavAuth,
    path: &DavPath,
) -> Result<SpaceContext, DavError> {
    match space_context(&state.pool, auth.actor_id, path).await? {
        Some(space) => Ok(space),
        None => Err(DavError::method_not_allowed(DAV_ALLOW)),
    }
}

fn path_segments(path: &DavPath) -> Vec<String> {
    match path {
        DavPath::Root => Vec::new(),
        DavPath::Me { segments } | DavPath::Space { segments, .. } => segments.clone(),
    }
}

async fn authenticate(
    state: &DavState,
    headers: &HeaderMap,
    required_scope: &str,
) -> Result<DavAuth, DavError> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(DavError::unauthorized)?;
    let (scheme, credentials) = raw.split_once(' ').ok_or_else(DavError::unauthorized)?;
    let (token, basic_username) = if scheme.eq_ignore_ascii_case("bearer") {
        (credentials.trim().to_owned(), None)
    } else if scheme.eq_ignore_ascii_case("basic") {
        let decoded = STANDARD
            .decode(credentials.trim())
            .map_err(|_| DavError::unauthorized())?;
        let decoded = String::from_utf8(decoded).map_err(|_| DavError::unauthorized())?;
        let (username, password) = decoded.split_once(':').ok_or_else(DavError::unauthorized)?;
        (password.to_owned(), Some(username.to_owned()))
    } else {
        return Err(DavError::unauthorized());
    };
    if token.is_empty() {
        return Err(DavError::unauthorized());
    }
    let context = identity::authenticate_api_token(&state.pool, &token, None)
        .await
        .map_err(dav_identity_error)?
        .ok_or_else(DavError::unauthorized)?;
    if context.method != AuthMethod::ApiToken {
        return Err(DavError::unauthorized());
    }
    if let Some(username) = basic_username.as_deref() {
        let lower = username.trim().to_lowercase();
        let display = context.user.display_name.to_lowercase();
        let email = context.user.email.as_deref().map(str::to_lowercase);
        let mut matches = lower == display || email.as_deref() == Some(lower.as_str());
        if !matches {
            let local_username: Option<String> = sqlx::query_scalar(
                "SELECT username FROM local_credential \
                 WHERE user_id = $1 AND disabled_at IS NULL",
            )
            .bind(context.user.id)
            .fetch_optional(&state.pool)
            .await
            .map_err(dav_db_error)?;
            matches = local_username.is_some_and(|value| value.to_lowercase() == lower);
        }
        if !matches {
            return Err(DavError::unauthorized());
        }
    }
    let scopes = context.api_scopes.as_deref().unwrap_or(&[]);
    if !scopes
        .iter()
        .any(|scope| scope == "*" || scope == required_scope)
    {
        return Err(DavError::condition(
            StatusCode::FORBIDDEN,
            "need-privileges",
            format!("API token requires scope {required_scope}"),
        ));
    }
    let token_key = context.api_token_id.unwrap_or(context.user.id);
    Ok(DavAuth {
        actor_id: context.user.id,
        token_key,
        context,
    })
}

async fn rate_limit(state: &DavState, auth: &DavAuth) -> Result<(), DavError> {
    let limit = state.settings.rate_limit_per_minute;
    if limit == 0 {
        return Ok(());
    }
    let now = Instant::now();
    let mut guard = state.rate.lock().await;
    if guard.len() > 10_000 {
        guard.retain(|_, (stamp, _)| now.duration_since(*stamp) < StdDuration::from_secs(60));
    }
    let entry = guard.entry(auth.token_key).or_insert((now, 0));
    if now.duration_since(entry.0) >= StdDuration::from_secs(60) {
        *entry = (now, 0);
    }
    entry.1 += 1;
    if entry.1 > u64::from(limit) {
        return Err(DavError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit exceeded",
        ));
    }
    Ok(())
}

fn dav_db_error(error: sqlx::Error) -> DavError {
    tracing::error!(error = %error, "dav database error");
    DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

fn dav_identity_error(error: identity::IdentityError) -> DavError {
    match error {
        identity::IdentityError::Database(error) => dav_db_error(error),
        other => {
            tracing::warn!(error = %other, "dav token authentication failed");
            DavError::unauthorized()
        }
    }
}

async fn read_small_body(body: Body, max: usize) -> Result<Bytes, DavError> {
    let mut body = body;
    let mut collected = bytes::BytesMut::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|error| {
            tracing::warn!(error = %error, "failed to read dav request body");
            DavError::bad_request("invalid request body")
        })?;
        if let Some(data) = frame.data_ref() {
            if collected.len() + data.len() > max {
                return Err(DavError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "request body is too large",
                ));
            }
            collected.extend_from_slice(data);
        }
    }
    Ok(collected.freeze())
}

// ---------------------------------------------------------------------------
// PROPFIND
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    Zero,
    One,
    Infinity,
}

fn parse_depth(headers: &HeaderMap, default: Depth) -> Result<Depth, DavError> {
    match headers
        .get("depth")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_ascii_lowercase())
    {
        None => Ok(default),
        Some(value) if value == "0" => Ok(Depth::Zero),
        Some(value) if value == "1" => Ok(Depth::One),
        Some(value) if value == "infinity" => Ok(Depth::Infinity),
        Some(_) => Err(DavError::bad_request("Depth must be 0, 1 or infinity")),
    }
}

#[derive(Debug, Clone)]
struct ResourceEntry {
    href: String,
    display_name: String,
    is_collection: bool,
    size_bytes: Option<i64>,
    content_type: Option<String>,
    created_at: Option<DateTime<Utc>>,
    updated_at: Option<DateTime<Utc>>,
    etag: String,
    lock_path: Option<String>,
}

impl ResourceEntry {
    fn from_node(href: String, node: &Node, lock_path: String) -> Self {
        match node {
            Node::Folder(folder) => Self {
                href,
                display_name: folder.name.clone(),
                is_collection: true,
                size_bytes: None,
                content_type: None,
                created_at: Some(folder.created_at),
                updated_at: Some(folder.updated_at),
                etag: format!("\"folder-{}\"", folder.id),
                lock_path: Some(lock_path),
            },
            Node::File(file) => Self {
                href,
                display_name: file.name.clone(),
                is_collection: false,
                size_bytes: Some(file.size_bytes),
                content_type: Some(
                    file.content_type
                        .clone()
                        .filter(|value| !value.trim().is_empty())
                        .unwrap_or_else(|| "application/octet-stream".to_owned()),
                ),
                created_at: Some(file.created_at),
                updated_at: Some(file.updated_at),
                etag: node.etag(),
                lock_path: Some(lock_path),
            },
        }
    }

    fn from_space(href: String, space: &Space) -> Self {
        Self {
            href,
            display_name: space.name.clone(),
            is_collection: true,
            size_bytes: None,
            content_type: None,
            created_at: Some(space.created_at),
            updated_at: Some(space.updated_at),
            etag: format!("\"space-{}\"", space.id),
            lock_path: None,
        }
    }
}

fn join_href(root: &str, segments: &[String], is_folder: bool) -> String {
    let mut href = root.trim_end_matches('/').to_owned();
    if href.is_empty() {
        href.push('/');
    }
    for segment in segments {
        if href.ends_with('/') {
            href.push_str(&encode_segment(segment));
        } else {
            href.push('/');
            href.push_str(&encode_segment(segment));
        }
    }
    if is_folder && !href.ends_with('/') {
        href.push('/');
    }
    href
}

fn http_date(value: DateTime<Utc>) -> String {
    value.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

fn iso_date(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn render_lock(lock: &ActiveLock) -> String {
    let remaining = (lock.expires_at - Utc::now()).num_seconds().max(1);
    let scope = if lock.scope == "shared" {
        "<d:shared/>"
    } else {
        "<d:exclusive/>"
    };
    let owner = lock
        .owner_xml
        .as_deref()
        .map(|owner| format!("<d:owner>{}</d:owner>", xml::escape(owner)))
        .unwrap_or_default();
    let root = format!(
        "<d:lockroot><d:href>{}</d:href></d:lockroot>",
        xml::escape(&lock.node_path)
    );
    format!(
        "<d:activelock><d:locktype><d:write/></d:locktype><d:lockscope>{scope}</d:lockscope>\
         <d:depth>{}</d:depth>{owner}{root}<d:timeout>Second-{remaining}</d:timeout></d:activelock>",
        xml::escape(&lock.depth),
    )
}

fn render_propfind(entries: &[ResourceEntry], locks: &[ActiveLock]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<d:multistatus xmlns:d=\"DAV:\">",
    );
    for entry in entries {
        out.push_str("<d:response><d:href>");
        out.push_str(&xml::escape(&entry.href));
        out.push_str("</d:href><d:propstat><d:prop>");
        out.push_str(&format!(
            "<d:displayname>{}</d:displayname>",
            xml::escape(&entry.display_name)
        ));
        if entry.is_collection {
            out.push_str("<d:resourcetype><d:collection/></d:resourcetype>");
        } else {
            out.push_str("<d:resourcetype/>");
        }
        if let Some(size) = entry.size_bytes {
            out.push_str(&format!("<d:getcontentlength>{size}</d:getcontentlength>"));
        }
        if let Some(content_type) = &entry.content_type {
            out.push_str(&format!(
                "<d:getcontenttype>{}</d:getcontenttype>",
                xml::escape(content_type)
            ));
        }
        if let Some(updated_at) = entry.updated_at {
            out.push_str(&format!(
                "<d:getlastmodified>{}</d:getlastmodified>",
                http_date(updated_at)
            ));
        }
        if let Some(created_at) = entry.created_at {
            out.push_str(&format!(
                "<d:creationdate>{}</d:creationdate>",
                iso_date(created_at)
            ));
        }
        out.push_str(&format!(
            "<d:getetag>{}</d:getetag>",
            xml::escape(&entry.etag)
        ));
        out.push_str(
            "<d:supportedlock>\
             <d:lockentry><d:lockscope><d:exclusive/></d:lockscope><d:locktype><d:write/></d:locktype></d:lockentry>\
             <d:lockentry><d:lockscope><d:shared/></d:lockscope><d:locktype><d:write/></d:locktype></d:lockentry>\
             </d:supportedlock>",
        );
        if let Some(lock_path) = &entry.lock_path {
            let matching: Vec<&ActiveLock> = locks
                .iter()
                .filter(|lock| lock::lock_covers(lock, lock_path))
                .collect();
            if !matching.is_empty() {
                out.push_str("<d:lockdiscovery>");
                for lock in matching {
                    out.push_str(&render_lock(lock));
                }
                out.push_str("</d:lockdiscovery>");
            }
        }
        out.push_str("</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>");
    }
    out.push_str("</d:multistatus>");
    out
}

async fn handle_propfind(
    state: &DavState,
    auth: &DavAuth,
    path: &DavPath,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, DavError> {
    let _ = read_small_body(body, MAX_XML_BODY).await?;
    let depth = parse_depth(headers, Depth::Infinity)?;
    if matches!(path, DavPath::Root) {
        let mut entries = vec![ResourceEntry {
            href: "/dav/".to_owned(),
            display_name: "cloudfile".to_owned(),
            is_collection: true,
            size_bytes: None,
            content_type: None,
            created_at: None,
            updated_at: None,
            etag: "\"dav-root\"".to_owned(),
            lock_path: None,
        }];
        if depth != Depth::Zero {
            if let Ok(personal) = spaces::ensure_personal_space(&state.pool, auth.actor_id).await {
                entries.push(ResourceEntry::from_space("/dav/me/".to_owned(), &personal));
            }
            let spaces = spaces::list_spaces(&state.pool, auth.actor_id)
                .await
                .map_err(crate::path::map_space_error)?;
            for (space, _) in spaces {
                entries.push(ResourceEntry::from_space(
                    format!("/dav/spaces/{}/", space.id),
                    &space,
                ));
            }
        }
        return Ok(xml_multistatus(render_propfind(&entries, &[])));
    }

    let space = require_space(state, auth, path).await?;
    let segments = path_segments(path);
    let locks = lock::active_locks(&state.pool, space.space_id()).await?;
    let mut entries = Vec::new();
    let mut stack: Vec<(Vec<String>, Option<Uuid>, usize)> = Vec::new();

    if segments.is_empty() {
        entries.push(ResourceEntry::from_space(
            space.root_href.clone(),
            &space.space,
        ));
        if depth != Depth::Zero {
            stack.push((Vec::new(), None, 0));
        }
    } else {
        let resolved = resolve_node(&state.pool, auth.actor_id, &space, &segments)
            .await?
            .ok_or_else(DavError::not_found)?;
        let is_folder = resolved.node.is_folder();
        let href = join_href(&space.root_href, &segments, is_folder);
        entries.push(ResourceEntry::from_node(
            href,
            &resolved.node,
            relative_lock_path(&segments),
        ));
        if is_folder && depth != Depth::Zero {
            stack.push((segments.clone(), Some(resolved.node.id()), 0));
        }
    }

    while let Some((prefix, folder_id, level)) = stack.pop() {
        if depth == Depth::One && level >= 1 {
            continue;
        }
        let children = list_children(&state.pool, auth.actor_id, &space, folder_id).await?;
        for node in children {
            if entries.len() >= state.settings.propfind_max_resources {
                return Err(DavError::condition(
                    StatusCode::FORBIDDEN,
                    "propfind-finite-depth",
                    "collection contains too many resources; use Depth: 1",
                ));
            }
            let mut child_segments = prefix.clone();
            child_segments.push(node.name().to_owned());
            let is_folder = node.is_folder();
            let href = join_href(&space.root_href, &child_segments, is_folder);
            entries.push(ResourceEntry::from_node(
                href,
                &node,
                relative_lock_path(&child_segments),
            ));
            if is_folder && depth == Depth::Infinity {
                stack.push((child_segments, Some(node.id()), level + 1));
            }
        }
    }

    Ok(xml_multistatus(render_propfind(&entries, &locks)))
}

fn xml_multistatus(body: String) -> Response {
    Response::builder()
        .status(StatusCode::MULTI_STATUS)
        .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
        .header(header::CONTENT_LENGTH, body.len().to_string())
        .body(Body::from(body))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

// ---------------------------------------------------------------------------
// GET / HEAD
// ---------------------------------------------------------------------------

/// Adapter that makes an axum request body `Sync` (the object storage client
/// requires Sync) without buffering it, preserving streaming backpressure.
struct SyncRequestBody {
    inner: std::sync::Mutex<Body>,
}

impl SyncRequestBody {
    fn new(body: Body) -> Self {
        Self {
            inner: std::sync::Mutex::new(body),
        }
    }
}

impl HttpBody for SyncRequestBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Pin::new(&mut *guard).poll_frame(cx)
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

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

fn stream_body(mut stream: cloudfile_storage::ObjectStream) -> Body {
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

fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    let Some(value) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    value.split(',').map(str::trim).any(|candidate| {
        candidate == "*" || candidate == etag || candidate.strip_prefix("W/") == Some(etag)
    })
}

async fn handle_get_head(
    state: &DavState,
    auth: &DavAuth,
    space: &SpaceContext,
    segments: &[String],
    headers: &HeaderMap,
    head: bool,
) -> Result<Response, DavError> {
    if segments.is_empty() {
        return Err(DavError::method_not_allowed("PROPFIND, OPTIONS"));
    }
    let resolved = resolve_node(&state.pool, auth.actor_id, space, segments)
        .await?
        .ok_or_else(DavError::not_found)?;
    let Node::File(file) = &resolved.node else {
        return Err(DavError::method_not_allowed(
            "PROPFIND, DELETE, MOVE, COPY, OPTIONS",
        ));
    };
    let etag = resolved.node.etag();
    if etag_matches(headers, &etag) {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, &etag)
            .header(header::LAST_MODIFIED, http_date(file.updated_at))
            .body(Body::empty())
            .map_err(|_| DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "response error"));
    }
    let range_header = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let prepared = match download::prepare_proxy_download_with_options(
        &state.pool,
        &state.storage,
        auth.actor_id,
        file.id,
        range_header,
        ProxyDownloadOptions {
            disposition: ContentDispositionMode::Attachment,
            record_audit: !head,
            mode_label: "dav",
            deduper: Some(&state.access_audit_deduper),
        },
    )
    .await
    {
        Ok(prepared) => prepared,
        Err(DownloadError::RangeNotSatisfiable(size)) => {
            return Err(
                DavError::new(StatusCode::RANGE_NOT_SATISFIABLE, "range not satisfiable")
                    .with_header(format!("bytes */{size}")),
            );
        }
        Err(error) => return Err(map_download_error(error)),
    };
    let (status, expected_length) = match prepared.range {
        Some(range) => (StatusCode::PARTIAL_CONTENT, range.length()),
        None => (StatusCode::OK, prepared.size_bytes),
    };
    let mut builder = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, prepared.content_type)
        .header(header::CONTENT_LENGTH, expected_length.to_string())
        .header(header::ETAG, &etag)
        .header(header::LAST_MODIFIED, http_date(file.updated_at));
    if let Some(range) = prepared.range {
        builder = builder.header(
            header::CONTENT_RANGE,
            range.content_range(prepared.size_bytes),
        );
    }
    if head {
        return builder
            .body(Body::empty())
            .map_err(|_| DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "response error"));
    }
    let body = match prepared.object_key {
        None => Body::empty(),
        Some(key) => {
            let stream = state
                .storage
                .get_object_stream(&key, prepared.range.map(|range| (range.start, range.end)))
                .await
                .map_err(|error| {
                    tracing::error!(error = %error, "dav object stream failed");
                    match error {
                        cloudfile_storage::StorageError::NotFound(_) => DavError::not_found(),
                        _ => {
                            DavError::new(StatusCode::BAD_GATEWAY, "object storage request failed")
                        }
                    }
                })?;
            if stream.content_length != expected_length {
                return Err(DavError::new(
                    StatusCode::BAD_GATEWAY,
                    "object storage returned an unexpected content length",
                ));
            }
            stream_body(stream)
        }
    };
    builder
        .body(body)
        .map_err(|_| DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "response error"))
}

fn map_download_error(error: DownloadError) -> DavError {
    match error {
        DownloadError::Database(error) => {
            tracing::error!(error = %error, "dav download database error");
            DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
        }
        DownloadError::Storage(error) => {
            tracing::error!(error = %error, "dav download storage error");
            DavError::new(StatusCode::BAD_GATEWAY, "object storage request failed")
        }
        DownloadError::Metadata(error) => map_metadata_error(error),
        DownloadError::Validation(message) => DavError::bad_request(message),
        DownloadError::NotFound => DavError::not_found(),
        DownloadError::Forbidden => DavError::forbidden("permission denied"),
        DownloadError::Conflict(message) => DavError::conflict(message),
        DownloadError::RangeNotSatisfiable(size) => {
            DavError::new(StatusCode::RANGE_NOT_SATISFIABLE, "range not satisfiable")
                .with_header(format!("bytes */{size}"))
        }
    }
}

// ---------------------------------------------------------------------------
// PUT / MKCOL / DELETE
// ---------------------------------------------------------------------------

fn map_upload_error(error: UploadError) -> DavError {
    match error {
        UploadError::Database(error) => {
            tracing::error!(error = %error, "dav upload database error");
            DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
        }
        UploadError::Storage(error) => {
            tracing::error!(error = %error, "dav upload storage error");
            DavError::new(StatusCode::BAD_GATEWAY, "object storage request failed")
        }
        UploadError::Metadata(error) => map_metadata_error(error),
        UploadError::Validation(message) => DavError::bad_request(message),
        UploadError::NotFound => DavError::not_found(),
        UploadError::Forbidden => DavError::forbidden("permission denied"),
        UploadError::Conflict(message)
        | UploadError::InProgress(message)
        | UploadError::StateConflict(message) => DavError::conflict(message),
        UploadError::RequestTimeout(message) => DavError::new(StatusCode::REQUEST_TIMEOUT, message),
        UploadError::QuotaExceeded(message) => DavError::quota_exceeded(message),
    }
}

fn map_trash_error(error: TrashError) -> DavError {
    match error {
        TrashError::Database(error) => {
            tracing::error!(error = %error, "dav trash database error");
            DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
        }
        TrashError::Validation(message) => DavError::bad_request(message),
        TrashError::NotFound => DavError::not_found(),
        TrashError::Forbidden => DavError::forbidden("permission denied"),
        TrashError::Conflict(message) => DavError::conflict(message),
    }
}

async fn handle_put(
    state: &DavState,
    auth: &DavAuth,
    space: &SpaceContext,
    segments: &[String],
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, DavError> {
    if segments.is_empty() {
        return Err(DavError::method_not_allowed("PROPFIND, OPTIONS"));
    }
    let name = segments.last().expect("name").clone();
    let path = relative_lock_path(segments);
    lock::require_unlocked(&state.pool, space.space_id(), &path, headers, false).await?;

    let length_header = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| DavError::new(StatusCode::LENGTH_REQUIRED, "Content-Length is required"))?;
    let length: u64 = length_header
        .trim()
        .parse()
        .map_err(|_| DavError::bad_request("invalid Content-Length"))?;
    if length > state.settings.max_upload_bytes as u64 {
        return Err(DavError::condition(
            StatusCode::PAYLOAD_TOO_LARGE,
            "max-upload-bytes",
            "upload exceeds the WebDAV size limit",
        ));
    }
    let length_i64 =
        i64::try_from(length).map_err(|_| DavError::bad_request("upload size is out of range"))?;

    let (parent_id, parent_role) = resolve_parent(&state.pool, auth.actor_id, space, segments)
        .await?
        .map_err(|()| DavError::conflict("parent collection does not exist"))?;
    if parent_role < SpaceRole::Editor {
        return Err(DavError::forbidden("editor permission required"));
    }
    let existing = lookup_child(&state.pool, auth.actor_id, space, parent_id, &name).await?;
    let mut target_file_id: Option<Uuid> = None;
    let overwriting = existing.is_some();
    if let Some(existing) = &existing {
        if existing.node.is_folder() {
            return Err(DavError::method_not_allowed(
                "PROPFIND, DELETE, MOVE, COPY, OPTIONS",
            ));
        }
        if existing.role < SpaceRole::Editor {
            return Err(DavError::forbidden("editor permission required"));
        }
        if headers
            .get(header::IF_NONE_MATCH)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.trim() == "*")
        {
            return Err(DavError::precondition_failed(
                "If-None-Match: * rejected because the resource exists",
            ));
        }
        if let Some(if_match) = headers
            .get(header::IF_MATCH)
            .and_then(|value| value.to_str().ok())
        {
            let etag = existing.node.etag();
            let matches = if_match.split(',').map(str::trim).any(|candidate| {
                candidate == "*"
                    || candidate == etag
                    || candidate.strip_prefix("W/") == Some(etag.as_str())
            });
            if !matches {
                return Err(DavError::precondition_failed("If-Match did not match"));
            }
        }
        target_file_id = Some(existing.node.id());
    } else if headers.contains_key(header::IF_MATCH) {
        return Err(DavError::precondition_failed(
            "If-Match rejected because the resource does not exist",
        ));
    }

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(';').next().unwrap_or(value).trim())
        .filter(|value| !value.is_empty())
        .unwrap_or("application/octet-stream")
        .to_owned();

    let _stream_permit = state
        .upload_streams
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            DavError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "too many concurrent upload streams",
            )
        })?;
    let mut upload_settings = state.upload;
    upload_settings.single_threshold_bytes = MAX_SINGLE_UPLOAD;
    upload_settings.direct_upload_enabled = false;
    let session = upload::create_upload(
        &state.pool,
        &state.storage,
        auth.actor_id,
        CreateUpload {
            space_id: space.space_id(),
            parent_id,
            name: name.clone(),
            content_type: Some(content_type),
            size_bytes: length_i64,
            preferred_mode: Some("proxy".to_owned()),
            allow_fallback: false,
            target_file_id,
        },
        upload_settings,
    )
    .await
    .map_err(map_upload_error)?;

    if let Err(error) = upload::upload_single_stream(
        &state.pool,
        &state.storage,
        auth.actor_id,
        session.id,
        SyncRequestBody::new(body),
        length,
        upload_settings,
    )
    .await
    {
        if let Ok(aborted) = upload::abort_upload(&state.pool, auth.actor_id, session.id).await {
            upload::cleanup_terminated_storage(&state.storage, &aborted).await;
        }
        return Err(map_upload_error(error));
    }
    let completed = match upload::complete_upload_with_settings(
        &state.pool,
        &state.storage,
        auth.actor_id,
        session.id,
        upload_settings,
    )
    .await
    {
        Ok(completed) => completed,
        Err(error) => {
            if let Ok(aborted) = upload::abort_upload(&state.pool, auth.actor_id, session.id).await
            {
                upload::cleanup_terminated_storage(&state.storage, &aborted).await;
            }
            return Err(map_upload_error(error));
        }
    };
    let etag = Node::File(completed.file.clone()).etag();
    let status = if overwriting {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::CREATED
    };
    Response::builder()
        .status(status)
        .header(header::ETAG, etag)
        .header(header::LAST_MODIFIED, http_date(completed.file.updated_at))
        .header(header::CONTENT_LENGTH, "0")
        .body(Body::empty())
        .map_err(|_| DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "response error"))
}

async fn handle_mkcol(
    state: &DavState,
    auth: &DavAuth,
    space: &SpaceContext,
    segments: &[String],
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, DavError> {
    let body = read_small_body(body, MAX_XML_BODY).await?;
    if !body.is_empty() {
        return Err(DavError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "MKCOL request body is not supported",
        ));
    }
    if segments.is_empty() {
        return Err(DavError::method_not_allowed("PROPFIND, OPTIONS"));
    }
    let name = segments.last().expect("name").clone();
    let path = relative_lock_path(segments);
    lock::require_unlocked(&state.pool, space.space_id(), &path, headers, false).await?;
    let (parent_id, parent_role) = resolve_parent(&state.pool, auth.actor_id, space, segments)
        .await?
        .map_err(|()| DavError::conflict("parent collection does not exist"))?;
    if parent_role < SpaceRole::Editor {
        return Err(DavError::forbidden("editor permission required"));
    }
    if lookup_child(&state.pool, auth.actor_id, space, parent_id, &name)
        .await?
        .is_some()
    {
        return Err(DavError::method_not_allowed(
            "PROPFIND, DELETE, MOVE, COPY, OPTIONS",
        ));
    }
    match metadata::create_folder(
        &state.pool,
        auth.actor_id,
        space.space_id(),
        parent_id,
        &name,
    )
    .await
    {
        Ok(_) => {}
        Err(metadata::MetadataError::Conflict(message)) => {
            return Err(DavError::new(StatusCode::METHOD_NOT_ALLOWED, message));
        }
        Err(error) => return Err(map_metadata_error(error)),
    }
    Response::builder()
        .status(StatusCode::CREATED)
        .header(header::CONTENT_LENGTH, "0")
        .body(Body::empty())
        .map_err(|_| DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "response error"))
}

async fn handle_delete(
    state: &DavState,
    auth: &DavAuth,
    space: &SpaceContext,
    segments: &[String],
    headers: &HeaderMap,
) -> Result<Response, DavError> {
    if segments.is_empty() {
        return Err(DavError::forbidden("cannot delete a space root"));
    }
    let resolved = resolve_node(&state.pool, auth.actor_id, space, segments)
        .await?
        .ok_or_else(DavError::not_found)?;
    if resolved.role < SpaceRole::Editor {
        return Err(DavError::forbidden("editor permission required"));
    }
    let path = relative_lock_path(segments);
    lock::require_unlocked(&state.pool, space.space_id(), &path, headers, true).await?;
    let result = match &resolved.node {
        Node::File(file) => trash::trash_file(&state.pool, auth.actor_id, file.id)
            .await
            .map_err(map_trash_error),
        Node::Folder(folder) => trash::trash_folder(&state.pool, auth.actor_id, folder.id)
            .await
            .map_err(map_trash_error),
    };
    result?;
    Ok(Response::builder()
        .status(StatusCode::NO_CONTENT)
        .header(header::CONTENT_LENGTH, "0")
        .body(Body::empty())
        .unwrap_or_else(|_| Response::new(Body::empty())))
}

// ---------------------------------------------------------------------------
// MOVE / COPY
// ---------------------------------------------------------------------------

fn map_copy_error(error: CopyError) -> DavError {
    match error {
        CopyError::Database(error) => {
            tracing::error!(error = %error, "dav copy database error");
            DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
        }
        CopyError::Storage(error) => {
            tracing::error!(error = %error, "dav copy storage error");
            DavError::new(StatusCode::BAD_GATEWAY, "object storage request failed")
        }
        CopyError::Metadata(error) => map_metadata_error(error),
        CopyError::Space(error) => crate::path::map_space_error(error),
        CopyError::Quota(error) => {
            tracing::error!(error = %error, "dav copy quota error");
            DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "quota error")
        }
        CopyError::Validation(message) => DavError::bad_request(message),
        CopyError::NotFound => DavError::not_found(),
        CopyError::Forbidden => DavError::forbidden("permission denied"),
        CopyError::Conflict(message) => DavError::conflict(message),
        CopyError::QuotaExceeded(message) => DavError::quota_exceeded(message),
    }
}

fn destination_path(headers: &HeaderMap) -> Result<String, DavError> {
    let raw = headers
        .get("destination")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| DavError::bad_request("Destination header is required"))?;
    let raw = raw
        .strip_prefix('<')
        .and_then(|value| value.strip_suffix('>'))
        .unwrap_or(raw)
        .trim();
    if raw.starts_with("http://") || raw.starts_with("https://") {
        let url = url::Url::parse(raw).map_err(|_| DavError::bad_request("invalid Destination"))?;
        Ok(url.path().to_owned())
    } else if raw.starts_with('/') {
        Ok(raw.to_owned())
    } else {
        Err(DavError::bad_request("invalid Destination"))
    }
}

async fn handle_move_copy(
    state: &DavState,
    auth: &DavAuth,
    space: &SpaceContext,
    segments: &[String],
    headers: &HeaderMap,
    body: Body,
    is_move: bool,
) -> Result<Response, DavError> {
    let _ = read_small_body(body, MAX_XML_BODY).await?;
    if segments.is_empty() {
        return Err(DavError::forbidden("cannot move or copy a space root"));
    }
    let dest_uri_path = destination_path(headers)?;
    let dest_path = parse_dav_path(&dest_uri_path)?;
    let dest_space = match space_context(&state.pool, auth.actor_id, &dest_path).await? {
        Some(dest_space) => dest_space,
        None => return Err(DavError::forbidden("invalid destination")),
    };
    if dest_space.space_id() != space.space_id() {
        return Err(DavError::forbidden(
            "cross-space MOVE/COPY is not supported by this WebDAV gateway",
        ));
    }
    let dest_segments = path_segments(&dest_path);
    if dest_segments.is_empty() {
        return Err(DavError::forbidden("destination must name a resource"));
    }
    let source = resolve_node(&state.pool, auth.actor_id, space, segments)
        .await?
        .ok_or_else(DavError::not_found)?;
    if source.role < SpaceRole::Editor {
        return Err(DavError::forbidden("editor permission required"));
    }
    if dest_segments == segments {
        return Err(DavError::forbidden("source and destination are the same"));
    }
    if source.node.is_folder()
        && dest_segments.len() > segments.len()
        && dest_segments[..segments.len()] == segments[..]
    {
        return Err(DavError::forbidden(
            "cannot move or copy a collection into itself",
        ));
    }
    let source_path = relative_lock_path(segments);
    let dest_path_lock = relative_lock_path(&dest_segments);
    lock::require_unlocked(
        &state.pool,
        space.space_id(),
        &source_path,
        headers,
        source.node.is_folder(),
    )
    .await?;
    lock::require_unlocked(
        &state.pool,
        space.space_id(),
        &dest_path_lock,
        headers,
        true,
    )
    .await?;

    let (dest_parent_id, dest_parent_role) =
        resolve_parent(&state.pool, auth.actor_id, &dest_space, &dest_segments)
            .await?
            .map_err(|()| DavError::conflict("destination parent collection does not exist"))?;
    if dest_parent_role < SpaceRole::Editor {
        return Err(DavError::forbidden("editor permission required"));
    }
    let dest_name = dest_segments.last().expect("dest name").clone();
    let existing_dest = lookup_child(
        &state.pool,
        auth.actor_id,
        &dest_space,
        dest_parent_id,
        &dest_name,
    )
    .await?;
    let overwrite = headers
        .get("overwrite")
        .and_then(|value| value.to_str().ok())
        .map(|value| !value.eq_ignore_ascii_case("F"))
        .unwrap_or(true);
    if existing_dest.is_some() && !overwrite {
        return Err(DavError::precondition_failed(
            "Overwrite: F rejected because destination exists",
        ));
    }
    if let Some(existing) = &existing_dest {
        if existing.node.id() == source.node.id() {
            return Err(DavError::forbidden("source and destination are the same"));
        }
        if existing.role < SpaceRole::Editor {
            return Err(DavError::forbidden("editor permission required"));
        }
    }
    let overwritten = existing_dest.is_some();
    if let Some(existing) = &existing_dest {
        match &existing.node {
            Node::File(file) => trash::trash_file(&state.pool, auth.actor_id, file.id)
                .await
                .map_err(map_trash_error)?,
            Node::Folder(folder) => trash::trash_folder(&state.pool, auth.actor_id, folder.id)
                .await
                .map_err(map_trash_error)?,
        }
    }

    if is_move {
        move_node(
            state,
            auth,
            space,
            segments,
            &source,
            &dest_space,
            dest_parent_id,
            &dest_name,
        )
        .await?;
        lock::rewrite_paths_on_move(&state.pool, space.space_id(), &source_path, &dest_path_lock)
            .await?;
        return Ok(empty_status(if overwritten {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::CREATED
        }));
    }

    let depth = parse_depth(headers, Depth::Infinity)?;
    let copy_settings = state.upload;
    match &source.node {
        Node::File(file) => {
            copy::copy_file(
                &state.pool,
                &state.storage,
                auth.actor_id,
                file.id,
                Some(dest_space.space_id()),
                dest_parent_id,
                Some(&dest_name),
                copy_settings.default_space_quota_bytes.max(1),
            )
            .await
            .map_err(map_copy_error)?;
        }
        Node::Folder(folder) => {
            if depth != Depth::Zero {
                let count = subtree_count(&state.pool, space.space_id(), folder.id).await?;
                if count > state.settings.copy_max_resources as i64 {
                    return Err(DavError::quota_exceeded(
                        "collection is too large for synchronous COPY",
                    ));
                }
            }
            let created = metadata::create_folder(
                &state.pool,
                auth.actor_id,
                dest_space.space_id(),
                dest_parent_id,
                &dest_name,
            )
            .await
            .map_err(map_metadata_error)?;
            if depth != Depth::Zero {
                copy_folder_contents(
                    state,
                    auth,
                    space.space_id(),
                    folder.id,
                    created.id,
                    copy_settings.default_space_quota_bytes.max(1),
                )
                .await?;
            }
        }
    }
    Ok(empty_status(if overwritten {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::CREATED
    }))
}

fn empty_status(status: StatusCode) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_LENGTH, "0")
        .body(Body::empty())
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

async fn subtree_count(
    pool: &sqlx::PgPool,
    space_id: Uuid,
    folder_id: Uuid,
) -> Result<i64, DavError> {
    let (folders, files): (i64, i64) = sqlx::query_as(
        "WITH RECURSIVE sub AS ( \
             SELECT id FROM node WHERE id = $1 AND space_id = $2 AND kind = 'folder' \
               AND deleted_at IS NULL \
             UNION ALL \
             SELECT f.id FROM node f JOIN sub ON f.parent_id = sub.id \
             WHERE f.space_id = $2 AND f.kind = 'folder' AND f.deleted_at IS NULL \
         ) \
         SELECT (SELECT count(*) FROM sub)::bigint, \
                (SELECT count(*) FROM node WHERE space_id = $2 AND kind = 'file' \
                 AND deleted_at IS NULL AND parent_id IN (SELECT id FROM sub))::bigint",
    )
    .bind(folder_id)
    .bind(space_id)
    .fetch_one(pool)
    .await
    .map_err(dav_db_error)?;
    Ok(folders + files)
}

#[allow(clippy::too_many_arguments)]
async fn move_node(
    state: &DavState,
    auth: &DavAuth,
    source_space: &SpaceContext,
    segments: &[String],
    source: &ResolvedNode,
    dest_space: &SpaceContext,
    dest_parent_id: Option<Uuid>,
    dest_name: &str,
) -> Result<(), DavError> {
    let _ = dest_space;
    let current_parent = match &source.node {
        Node::File(file) => file.parent_id,
        Node::Folder(folder) => folder.parent_id,
    };
    let current_name = source.node.name().to_owned();
    let same_parent = current_parent == dest_parent_id;
    let same_name = current_name == dest_name;
    if same_parent && !same_name {
        match &source.node {
            Node::File(file) => {
                metadata::rename_file(&state.pool, auth.actor_id, file.id, dest_name)
                    .await
                    .map_err(map_metadata_error)?;
            }
            Node::Folder(folder) => {
                metadata::rename_folder(&state.pool, auth.actor_id, folder.id, dest_name)
                    .await
                    .map_err(map_metadata_error)?;
            }
        }
        return Ok(());
    }
    if !same_parent && same_name {
        match &source.node {
            Node::File(file) => {
                metadata::move_file(&state.pool, auth.actor_id, file.id, dest_parent_id)
                    .await
                    .map_err(map_metadata_error)?;
            }
            Node::Folder(folder) => {
                metadata::move_folder(&state.pool, auth.actor_id, folder.id, dest_parent_id)
                    .await
                    .map_err(map_metadata_error)?;
            }
        }
        return Ok(());
    }
    // Rename first, then move; roll back the name on failure best-effort.
    match &source.node {
        Node::File(file) => {
            metadata::rename_file(&state.pool, auth.actor_id, file.id, dest_name)
                .await
                .map_err(map_metadata_error)?;
            if let Err(error) =
                metadata::move_file(&state.pool, auth.actor_id, file.id, dest_parent_id).await
            {
                let _ =
                    metadata::rename_file(&state.pool, auth.actor_id, file.id, &current_name).await;
                return Err(map_metadata_error(error));
            }
        }
        Node::Folder(folder) => {
            metadata::rename_folder(&state.pool, auth.actor_id, folder.id, dest_name)
                .await
                .map_err(map_metadata_error)?;
            if let Err(error) =
                metadata::move_folder(&state.pool, auth.actor_id, folder.id, dest_parent_id).await
            {
                let _ =
                    metadata::rename_folder(&state.pool, auth.actor_id, folder.id, &current_name)
                        .await;
                return Err(map_metadata_error(error));
            }
        }
    }
    let _ = segments;
    let _ = source_space;
    Ok(())
}

async fn copy_folder_contents(
    state: &DavState,
    auth: &DavAuth,
    space_id: Uuid,
    source_folder_id: Uuid,
    dest_folder_id: Uuid,
    default_quota: i64,
) -> Result<(), DavError> {
    let children = metadata::list_folder_entries(&state.pool, auth.actor_id, source_folder_id)
        .await
        .map_err(map_metadata_error)?;
    for entry in children {
        match entry {
            metadata::DirectoryEntry::Folder(folder) => {
                let created = metadata::create_folder(
                    &state.pool,
                    auth.actor_id,
                    space_id,
                    Some(dest_folder_id),
                    &folder.name,
                )
                .await
                .map_err(map_metadata_error)?;
                Box::pin(copy_folder_contents(
                    state,
                    auth,
                    space_id,
                    folder.id,
                    created.id,
                    default_quota,
                ))
                .await?;
            }
            metadata::DirectoryEntry::File(file) => {
                copy::copy_file(
                    &state.pool,
                    &state.storage,
                    auth.actor_id,
                    file.id,
                    Some(space_id),
                    Some(dest_folder_id),
                    Some(&file.name),
                    default_quota,
                )
                .await
                .map_err(map_copy_error)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// LOCK / UNLOCK
// ---------------------------------------------------------------------------

fn parse_timeout(headers: &HeaderMap, settings: &DavSettings) -> i64 {
    let default = settings.default_lock_seconds;
    let Some(raw) = headers.get("timeout").and_then(|value| value.to_str().ok()) else {
        return default;
    };
    for candidate in raw.split(',') {
        let candidate = candidate.trim();
        if candidate.eq_ignore_ascii_case("infinite") {
            return settings.max_lock_seconds;
        }
        if let Some(seconds) = candidate
            .strip_prefix("Second-")
            .or_else(|| candidate.strip_prefix("second-"))
            .and_then(|value| value.trim().parse::<i64>().ok())
        {
            return seconds.clamp(1, settings.max_lock_seconds);
        }
    }
    default
}

fn lock_xml(lock: &ActiveLock) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<d:prop xmlns:d=\"DAV:\"><d:lockdiscovery>{}</d:lockdiscovery></d:prop>",
        render_lock(lock)
    )
}

async fn handle_lock(
    state: &DavState,
    auth: &DavAuth,
    space: &SpaceContext,
    segments: &[String],
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, DavError> {
    let body = read_small_body(body, MAX_XML_BODY).await?;
    let body_text = String::from_utf8_lossy(&body);
    if segments.is_empty() {
        return Err(DavError::forbidden("cannot lock a space root"));
    }
    let name = segments.last().expect("name").clone();
    let path = relative_lock_path(segments);
    let (parent_id, parent_role) = resolve_parent(&state.pool, auth.actor_id, space, segments)
        .await?
        .map_err(|()| DavError::conflict("parent collection does not exist"))?;
    if parent_role < SpaceRole::Editor {
        return Err(DavError::forbidden("editor permission required"));
    }
    let existing = lookup_child(&state.pool, auth.actor_id, space, parent_id, &name).await?;
    if let Some(existing) = &existing
        && existing.role < SpaceRole::Editor
    {
        return Err(DavError::forbidden("editor permission required"));
    }
    let timeout_seconds = parse_timeout(headers, &state.settings);

    if headers.contains_key("if")
        && let Some(lock) = lock::refresh_lock(
            &state.pool,
            space.space_id(),
            &path,
            headers,
            timeout_seconds,
        )
        .await?
    {
        let raw_tokens = lock::raw_lock_tokens(headers);
        let token = raw_tokens.into_iter().next().unwrap_or_default();
        let mut builder = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/xml; charset=utf-8");
        if !token.is_empty() {
            builder = builder.header("Lock-Token", format!("<{token}>"));
        }
        return builder
            .body(Body::from(lock_xml(&lock)))
            .map_err(|_| DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "response error"));
    }

    let shared = xml::has_element(&body_text, "shared");
    let scope = if shared { "shared" } else { "exclusive" };
    let is_folder = existing.as_ref().is_some_and(|node| node.node.is_folder());
    let requested_depth = headers
        .get("depth")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_ascii_lowercase());
    let depth = match requested_depth.as_deref() {
        Some("0") => "0",
        Some("infinity") => "infinity",
        Some(_) => return Err(DavError::bad_request("Depth must be 0 or infinity")),
        None if is_folder || existing.is_none() => "infinity",
        None => "0",
    };
    let depth = if !is_folder && existing.is_some() && depth == "infinity" {
        // Locking a file with infinity is harmless but normalized to 0.
        "0"
    } else {
        depth
    };
    let owner = xml::first_element_inner(&body_text, "owner")
        .map(|fragment| xml::plain_text(&fragment))
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(512).collect::<String>());
    let (lock, token) = lock::create_lock(
        &state.pool,
        lock::NewLock {
            tenant_id: space.tenant_id(),
            space_id: space.space_id(),
            path: &path,
            node_id: existing.as_ref().map(|node| node.node.id()),
            owner_user_id: auth.actor_id,
            owner_xml: owner.as_deref(),
            scope,
            depth,
            timeout_seconds,
        },
    )
    .await?;
    let status = if existing.is_some() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
        .header("Lock-Token", format!("<{token}>"))
        .body(Body::from(lock_xml(&lock)))
        .map_err(|_| DavError::new(StatusCode::INTERNAL_SERVER_ERROR, "response error"))
}

async fn handle_unlock(
    state: &DavState,
    auth: &DavAuth,
    space: &SpaceContext,
    segments: &[String],
    headers: &HeaderMap,
) -> Result<Response, DavError> {
    let _ = auth;
    if segments.is_empty() {
        return Err(DavError::forbidden("cannot unlock a space root"));
    }
    let path = relative_lock_path(segments);
    lock::unlock(&state.pool, space.space_id(), &path, headers).await?;
    Ok(empty_status(StatusCode::NO_CONTENT))
}
