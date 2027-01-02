//! File download policy, permission checks, range parsing and audit
//! (architecture D3/D6, sections 6.6 and 11).

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use cloudfile_storage::{PresignedRequest, S3Storage, StorageError};

use crate::{
    audit::{self, AuditEntry},
    metadata::{self, File, MetadataError},
};

const PRESIGN_TTL_MINUTES: i64 = 15;
const MAX_PRESIGN_TTL_MINUTES: i64 = 7 * 24 * 60;

#[derive(Debug)]
pub enum DownloadError {
    Database(sqlx::Error),
    Storage(StorageError),
    Metadata(MetadataError),
    Validation(String),
    NotFound,
    Forbidden,
    Conflict(String),
    RangeNotSatisfiable(u64),
}

impl From<sqlx::Error> for DownloadError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<StorageError> for DownloadError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<MetadataError> for DownloadError {
    fn from(error: MetadataError) -> Self {
        match error {
            MetadataError::Database(error) => Self::Database(error),
            MetadataError::Validation(message) => Self::Validation(message),
            MetadataError::NotFound => Self::NotFound,
            MetadataError::Forbidden => Self::Forbidden,
            MetadataError::Conflict(message) => Self::Conflict(message),
        }
    }
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            Self::Storage(error) => write!(f, "storage error: {error}"),
            Self::Metadata(error) => write!(f, "metadata error: {error}"),
            Self::Validation(message) | Self::Conflict(message) => f.write_str(message),
            Self::NotFound => f.write_str("file not found"),
            Self::Forbidden => f.write_str("permission denied"),
            Self::RangeNotSatisfiable(_) => f.write_str("range not satisfiable"),
        }
    }
}

impl std::error::Error for DownloadError {}

/// Download policy values from D3/O3, configurable per deployment and test.
#[derive(Debug, Clone, Copy)]
pub struct DownloadSettings {
    pub direct_download_enabled: bool,
    pub presign_ttl_minutes: i64,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            direct_download_enabled: true,
            presign_ttl_minutes: PRESIGN_TTL_MINUTES,
        }
    }
}

impl DownloadSettings {
    pub fn sanitized(mut self) -> Self {
        self.presign_ttl_minutes = self.presign_ttl_minutes.clamp(1, MAX_PRESIGN_TTL_MINUTES);
        self
    }
}

#[derive(Debug, Clone)]
pub struct PresignedDownload {
    pub method: &'static str,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct DownloadPlan {
    pub file: File,
    pub mode: String,
    pub requested_mode: Option<String>,
    pub fallback_used: bool,
    pub presigned: Option<PresignedDownload>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedRange {
    pub start: u64,
    pub end: u64,
}

impl ResolvedRange {
    pub fn content_range(self, total_size: u64) -> String {
        format!("bytes {}-{}/{}", self.start, self.end, total_size)
    }

    pub fn length(self) -> u64 {
        self.end - self.start + 1
    }
}

#[derive(Debug, Clone)]
pub struct ProxyDownload {
    pub file: File,
    pub object_key: Option<String>,
    pub size_bytes: u64,
    pub content_type: String,
    pub content_disposition: String,
    pub range: Option<ResolvedRange>,
}

#[derive(Debug, FromRow)]
struct BlobRow {
    bucket: String,
    object_key: String,
    size_bytes: i64,
    status: String,
    content_type: Option<String>,
}

struct ResolvedTarget {
    file: File,
    blob: Option<BlobRow>,
}

fn choose_download_mode(
    preferred: Option<&str>,
    allow_fallback: bool,
    settings: DownloadSettings,
) -> Result<(String, Option<String>, bool), DownloadError> {
    let requested = match preferred.map(str::trim) {
        None | Some("") => None,
        Some("proxy") => Some("proxy"),
        Some("direct") => Some("direct"),
        Some(other) => {
            return Err(DownloadError::Validation(format!(
                "preferredMode must be proxy or direct, got {other}"
            )));
        }
    };
    match requested {
        None | Some("proxy") => Ok(("proxy".to_owned(), requested.map(str::to_owned), false)),
        Some("direct") if settings.direct_download_enabled => {
            Ok(("direct".to_owned(), Some("direct".to_owned()), false))
        }
        Some("direct") if allow_fallback => {
            Ok(("proxy".to_owned(), Some("direct".to_owned()), true))
        }
        Some("direct") => Err(DownloadError::Validation(
            "direct download mode is not enabled and allowFallback is false".to_owned(),
        )),
        _ => unreachable!(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentDispositionMode {
    Attachment,
    Inline,
}

pub(crate) fn parse_disposition_mode(
    raw: Option<&str>,
) -> Result<ContentDispositionMode, DownloadError> {
    match raw.map(str::trim) {
        None | Some("") => Ok(ContentDispositionMode::Attachment),
        Some(value) if value.eq_ignore_ascii_case("attachment") => {
            Ok(ContentDispositionMode::Attachment)
        }
        Some(value) if value.eq_ignore_ascii_case("inline") => Ok(ContentDispositionMode::Inline),
        Some(other) => Err(DownloadError::Validation(format!(
            "disposition must be attachment or inline, got {other}"
        ))),
    }
}

fn normalized_mime(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

pub(crate) fn is_inline_allowed(content_type: &str) -> bool {
    matches!(
        normalized_mime(content_type).as_str(),
        "application/pdf"
            | "video/mp4"
            | "video/webm"
            | "video/ogg"
            | "audio/mpeg"
            | "audio/mp4"
            | "audio/ogg"
            | "audio/wav"
            | "audio/webm"
            | "audio/flac"
            | "image/jpeg"
            | "image/png"
            | "image/webp"
            | "image/gif"
            | "text/plain"
    )
}

pub(crate) fn needs_inline_sandbox_csp(content_type: &str) -> bool {
    matches!(
        normalized_mime(content_type).as_str(),
        "application/pdf" | "text/plain"
    )
}

fn format_content_disposition(kind: &str, name: &str) -> String {
    let fallback: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_graphic() && !matches!(character, '"' | '\\' | ';') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let fallback = if fallback.is_empty() {
        "download".to_owned()
    } else {
        fallback
    };
    let mut encoded = String::new();
    for byte in name.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(*byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    if encoded.is_empty() {
        encoded.push_str("download");
    }
    format!("{kind}; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

pub(crate) fn content_disposition(name: &str) -> String {
    format_content_disposition("attachment", name)
}

pub(crate) fn content_disposition_for(
    name: &str,
    content_type: &str,
    requested: ContentDispositionMode,
) -> (String, bool) {
    let inline =
        matches!(requested, ContentDispositionMode::Inline) && is_inline_allowed(content_type);
    let kind = if inline { "inline" } else { "attachment" };
    (format_content_disposition(kind, name), inline)
}

pub(crate) fn parse_range_header(
    header: Option<&str>,
    size: u64,
) -> Result<Option<ResolvedRange>, DownloadError> {
    let Some(raw) = header.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let Some(spec) = raw.strip_prefix("bytes=") else {
        return Err(DownloadError::Validation(
            "Range header must use bytes unit".to_owned(),
        ));
    };
    if spec.contains(',') {
        return Err(DownloadError::Validation(
            "multiple byte ranges are not supported".to_owned(),
        ));
    }
    let Some((start_raw, end_raw)) = spec.split_once('-') else {
        return Err(DownloadError::Validation("invalid Range header".to_owned()));
    };
    let start_raw = start_raw.trim();
    let end_raw = end_raw.trim();
    if start_raw.is_empty() && end_raw.is_empty() {
        return Err(DownloadError::Validation("invalid Range header".to_owned()));
    }
    if size == 0 {
        return Err(DownloadError::RangeNotSatisfiable(0));
    }
    if start_raw.is_empty() {
        let suffix = end_raw
            .parse::<u64>()
            .map_err(|_| DownloadError::Validation("invalid Range header".to_owned()))?;
        if suffix == 0 {
            return Err(DownloadError::RangeNotSatisfiable(size));
        }
        return Ok(Some(ResolvedRange {
            start: size.saturating_sub(suffix),
            end: size - 1,
        }));
    }
    let start = start_raw
        .parse::<u64>()
        .map_err(|_| DownloadError::Validation("invalid Range header".to_owned()))?;
    if start >= size {
        return Err(DownloadError::RangeNotSatisfiable(size));
    }
    let end = if end_raw.is_empty() {
        size - 1
    } else {
        let end = end_raw
            .parse::<u64>()
            .map_err(|_| DownloadError::Validation("invalid Range header".to_owned()))?;
        if end < start {
            return Err(DownloadError::Validation(
                "range end must not precede range start".to_owned(),
            ));
        }
        end.min(size - 1)
    };
    Ok(Some(ResolvedRange { start, end }))
}

fn presigned_download(request: PresignedRequest, expires_at: DateTime<Utc>) -> PresignedDownload {
    PresignedDownload {
        method: request.method,
        url: request.url,
        headers: request.headers.into_iter().collect(),
        expires_at,
    }
}

fn effective_content_type(file: &File, blob: Option<&BlobRow>) -> String {
    file.content_type
        .as_deref()
        .or_else(|| blob.and_then(|blob| blob.content_type.as_deref()))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("application/octet-stream")
        .to_owned()
}

async fn resolve_target(
    pool: &PgPool,
    actor_id: Uuid,
    file_id: Uuid,
) -> Result<ResolvedTarget, DownloadError> {
    let file = metadata::get_file(pool, actor_id, file_id).await?;
    let blob = match file.blob_id {
        None => {
            if file.size_bytes != 0 {
                return Err(DownloadError::Conflict(
                    "file metadata does not reference stored content".to_owned(),
                ));
            }
            None
        }
        Some(blob_id) => {
            let blob = sqlx::query_as::<_, BlobRow>(
                "SELECT bucket, object_key, size_bytes, status, content_type \
                 FROM blob WHERE id = $1 AND tenant_id = $2",
            )
            .bind(blob_id)
            .bind(file.tenant_id)
            .fetch_optional(pool)
            .await?
            .ok_or(DownloadError::NotFound)?;
            if blob.status != "committed" {
                return Err(DownloadError::NotFound);
            }
            if blob.size_bytes != file.size_bytes {
                return Err(DownloadError::Conflict(
                    "file metadata size does not match stored content".to_owned(),
                ));
            }
            Some(blob)
        }
    };
    Ok(ResolvedTarget { file, blob })
}

#[allow(clippy::too_many_arguments)]
async fn audit_download(
    pool: &PgPool,
    actor_id: Uuid,
    file: &File,
    action: &str,
    intent: &str,
    mode: &str,
    range: Option<ResolvedRange>,
) -> Result<(), DownloadError> {
    let metadata = match range {
        Some(range) => json!({
            "intent": intent,
            "mode": mode,
            "sizeBytes": file.size_bytes,
            "range": { "start": range.start, "end": range.end },
        }),
        None => json!({
            "intent": intent,
            "mode": mode,
            "sizeBytes": file.size_bytes,
        }),
    };
    let mut conn = pool.acquire().await?;
    audit::record(
        &mut conn,
        &AuditEntry::new(action)
            .tenant(file.tenant_id)
            .actor(actor_id)
            .target("file", file.id)
            .metadata(metadata),
    )
    .await?;
    Ok(())
}

/// Options controlling content disposition and access audit recording for
/// proxied downloads (API content streaming, inline preview, WebDAV GET/HEAD).
#[derive(Debug, Clone, Copy)]
pub struct ProxyDownloadOptions<'a> {
    pub disposition: ContentDispositionMode,
    pub record_audit: bool,
    pub mode_label: &'a str,
    pub deduper: Option<&'a audit::AccessAuditDeduper>,
}

impl Default for ProxyDownloadOptions<'_> {
    fn default() -> Self {
        Self {
            disposition: ContentDispositionMode::Attachment,
            record_audit: true,
            mode_label: "proxy",
            deduper: None,
        }
    }
}

/// Decide the download mode for a file and, for direct mode, issue a
/// short-lived presigned GET URL. Proxy plans are executed by the content
/// endpoint so Range and streaming stay on the API path.
#[allow(clippy::too_many_arguments)]
pub async fn plan_download(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    file_id: Uuid,
    preferred_mode: Option<&str>,
    allow_fallback: bool,
    settings: DownloadSettings,
) -> Result<DownloadPlan, DownloadError> {
    plan_download_with_deduper(
        pool,
        storage,
        actor_id,
        file_id,
        preferred_mode,
        allow_fallback,
        settings,
        None,
    )
    .await
}

/// Decide the download mode for a file, optionally deduplicating direct
/// `file.downloaded` audit records within the configured window.
#[allow(clippy::too_many_arguments)]
pub async fn plan_download_with_deduper(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    file_id: Uuid,
    preferred_mode: Option<&str>,
    allow_fallback: bool,
    settings: DownloadSettings,
    deduper: Option<&audit::AccessAuditDeduper>,
) -> Result<DownloadPlan, DownloadError> {
    let settings = settings.sanitized();
    let (mode, requested_mode, fallback_used) =
        choose_download_mode(preferred_mode, allow_fallback, settings)?;
    let target = resolve_target(pool, actor_id, file_id).await?;

    if mode == "direct" {
        let blob = target.blob.as_ref().ok_or_else(|| {
            DownloadError::Validation(
                "file has no stored object for direct download; use proxy download".to_owned(),
            )
        })?;
        if blob.bucket != storage.bucket() {
            return Err(DownloadError::Storage(StorageError::InvalidConfig(
                "file blob is stored in a different bucket".to_owned(),
            )));
        }
        let content_type = effective_content_type(&target.file, Some(blob));
        let disposition = content_disposition(&target.file.name);
        let ttl = std::time::Duration::from_secs(
            u64::try_from(settings.presign_ttl_minutes * 60).unwrap_or(900),
        );
        let signed = storage
            .presign_get_with_options(
                &blob.object_key,
                Some(&disposition),
                Some(&content_type),
                ttl,
            )
            .await?;
        let should_audit = match deduper {
            Some(deduper) => {
                deduper
                    .should_record(
                        target.file.tenant_id,
                        actor_id,
                        target.file.id,
                        "file.downloaded",
                    )
                    .await
            }
            None => true,
        };
        if should_audit {
            audit_download(
                pool,
                actor_id,
                &target.file,
                "file.downloaded",
                "download",
                "direct",
                None,
            )
            .await?;
        }
        Ok(DownloadPlan {
            file: target.file,
            mode,
            requested_mode,
            fallback_used,
            presigned: Some(presigned_download(
                signed,
                Utc::now() + Duration::minutes(settings.presign_ttl_minutes),
            )),
        })
    } else {
        Ok(DownloadPlan {
            file: target.file,
            mode,
            requested_mode,
            fallback_used,
            presigned: None,
        })
    }
}

/// Authorize and prepare a proxy download, validating any Range header.
pub async fn prepare_proxy_download(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    file_id: Uuid,
    range_header: Option<&str>,
) -> Result<ProxyDownload, DownloadError> {
    prepare_proxy_download_with_options(
        pool,
        storage,
        actor_id,
        file_id,
        range_header,
        ProxyDownloadOptions::default(),
    )
    .await
}

/// Authorize and prepare a proxy download with explicit disposition and
/// deduplicated preview/download audit behavior.
pub async fn prepare_proxy_download_with_options(
    pool: &PgPool,
    storage: &S3Storage,
    actor_id: Uuid,
    file_id: Uuid,
    range_header: Option<&str>,
    options: ProxyDownloadOptions<'_>,
) -> Result<ProxyDownload, DownloadError> {
    let target = resolve_target(pool, actor_id, file_id).await?;
    let (object_key, size_bytes) = match target.blob.as_ref() {
        Some(blob) => {
            if blob.bucket != storage.bucket() {
                return Err(DownloadError::Storage(StorageError::InvalidConfig(
                    "file blob is stored in a different bucket".to_owned(),
                )));
            }
            (
                Some(blob.object_key.clone()),
                u64::try_from(blob.size_bytes).map_err(|_| {
                    DownloadError::Conflict("stored object size is invalid".to_owned())
                })?,
            )
        }
        None => (None, 0),
    };
    let range = parse_range_header(range_header, size_bytes)?;
    let content_type = effective_content_type(&target.file, target.blob.as_ref());
    let (content_disposition, is_inline) =
        content_disposition_for(&target.file.name, &content_type, options.disposition);
    if options.record_audit && range.is_none_or(|r| r.start == 0) {
        let (action, intent) = if is_inline {
            ("file.previewed", "preview")
        } else {
            ("file.downloaded", "download")
        };
        let should_audit = match options.deduper {
            Some(deduper) => {
                deduper
                    .should_record(target.file.tenant_id, actor_id, target.file.id, action)
                    .await
            }
            None => true,
        };
        if should_audit {
            audit_download(
                pool,
                actor_id,
                &target.file,
                action,
                intent,
                options.mode_label,
                range,
            )
            .await?;
        }
    }
    Ok(ProxyDownload {
        content_type,
        content_disposition,
        file: target.file,
        object_key,
        size_bytes,
        range,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_mode_selection_matches_server_policy() {
        let enabled = DownloadSettings::default();
        assert_eq!(
            choose_download_mode(None, false, enabled).expect("proxy default"),
            ("proxy".to_owned(), None, false)
        );
        assert_eq!(
            choose_download_mode(Some("direct"), false, enabled).expect("direct allowed"),
            ("direct".to_owned(), Some("direct".to_owned()), false)
        );
        let disabled = DownloadSettings {
            direct_download_enabled: false,
            ..enabled
        };
        assert!(matches!(
            choose_download_mode(Some("direct"), false, disabled),
            Err(DownloadError::Validation(_))
        ));
        assert_eq!(
            choose_download_mode(Some("direct"), true, disabled).expect("fallback"),
            ("proxy".to_owned(), Some("direct".to_owned()), true)
        );
    }

    #[test]
    fn range_parsing_resolves_standard_forms() {
        assert_eq!(parse_range_header(None, 11).expect("no range"), None);
        assert_eq!(
            parse_range_header(Some("bytes=0-4"), 11).expect("bounded"),
            Some(ResolvedRange { start: 0, end: 4 })
        );
        assert_eq!(
            parse_range_header(Some("bytes=6-"), 11).expect("open ended"),
            Some(ResolvedRange { start: 6, end: 10 })
        );
        assert_eq!(
            parse_range_header(Some("bytes=-5"), 11).expect("suffix"),
            Some(ResolvedRange { start: 6, end: 10 })
        );
        assert_eq!(
            parse_range_header(Some("bytes=8-99"), 11).expect("clamped"),
            Some(ResolvedRange { start: 8, end: 10 })
        );
        assert_eq!(
            parse_range_header(Some("bytes=-99"), 11).expect("large suffix"),
            Some(ResolvedRange { start: 0, end: 10 })
        );
        assert!(matches!(
            parse_range_header(Some("bytes=11-"), 11),
            Err(DownloadError::RangeNotSatisfiable(11))
        ));
        assert!(matches!(
            parse_range_header(Some("bytes=0-1"), 0),
            Err(DownloadError::RangeNotSatisfiable(0))
        ));
        assert!(matches!(
            parse_range_header(Some("bytes=0-1,3-4"), 11),
            Err(DownloadError::Validation(_))
        ));
        assert!(matches!(
            parse_range_header(Some("items=0-1"), 11),
            Err(DownloadError::Validation(_))
        ));
    }

    #[test]
    fn content_disposition_encodes_unicode_names() {
        let header = content_disposition("报告 final.txt");
        assert!(header.contains("attachment;"));
        assert!(header.contains("filename*=UTF-8''%E6%8A%A5%E5%91%8A%20final.txt"));
        assert!(!header.contains('\n'));
    }

    #[test]
    fn parse_disposition_mode_accepts_known_values_only() {
        assert_eq!(
            parse_disposition_mode(None).expect("default attachment"),
            ContentDispositionMode::Attachment
        );
        assert_eq!(
            parse_disposition_mode(Some("")).expect("empty attachment"),
            ContentDispositionMode::Attachment
        );
        assert_eq!(
            parse_disposition_mode(Some("attachment")).expect("attachment"),
            ContentDispositionMode::Attachment
        );
        assert_eq!(
            parse_disposition_mode(Some("inline")).expect("inline"),
            ContentDispositionMode::Inline
        );
        assert_eq!(
            parse_disposition_mode(Some("INLINE")).expect("inline uppercase"),
            ContentDispositionMode::Inline
        );
        assert!(matches!(
            parse_disposition_mode(Some("bogus")),
            Err(DownloadError::Validation(_))
        ));
    }

    #[test]
    fn content_disposition_for_enforces_inline_allowlist() {
        let (pdf_header, pdf_inline) =
            content_disposition_for("doc.pdf", "application/pdf", ContentDispositionMode::Inline);
        assert!(pdf_inline);
        assert!(pdf_header.starts_with("inline;"));
        assert!(needs_inline_sandbox_csp("application/pdf"));

        let (mp4_header, mp4_inline) =
            content_disposition_for("clip.mp4", "video/mp4", ContentDispositionMode::Inline);
        assert!(mp4_inline);
        assert!(mp4_header.starts_with("inline;"));
        assert!(!needs_inline_sandbox_csp("video/mp4"));

        let (txt_header, txt_inline) = content_disposition_for(
            "notes.txt",
            "text/plain; charset=utf-8",
            ContentDispositionMode::Inline,
        );
        assert!(txt_inline);
        assert!(txt_header.starts_with("inline;"));
        assert!(needs_inline_sandbox_csp("text/plain; charset=utf-8"));

        for dangerous in [
            "text/html",
            "image/svg+xml",
            "application/javascript",
            "text/xml",
        ] {
            let (header, is_inline) =
                content_disposition_for("payload", dangerous, ContentDispositionMode::Inline);
            assert!(!is_inline, "{dangerous} must not be inline");
            assert!(
                header.starts_with("attachment;"),
                "{dangerous} must fall back to attachment"
            );
        }

        let (pdf_att, pdf_att_inline) = content_disposition_for(
            "doc.pdf",
            "application/pdf",
            ContentDispositionMode::Attachment,
        );
        assert!(!pdf_att_inline);
        assert!(pdf_att.starts_with("attachment;"));
    }
}
