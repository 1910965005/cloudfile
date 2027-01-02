use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    copy_job::CopyJobError, download::DownloadError, file_request::FileRequestError,
    identity::IdentityError, metadata::MetadataError, oidc::OidcError, preview::PreviewError,
    quota::QuotaError, share::ShareError, spaces::SpaceError, sync::SyncError, trash::TrashError,
    trash_batch::TrashBatchError, upload::UploadError, version::VersionError,
    webhook::WebhookError,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorResponse {
    pub error: ErrorDetail,
}

/// Uniform API error with an HTTP status, stable machine code and message.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    retry_after: Option<u64>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            retry_after: None,
        }
    }

    pub fn with_retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds.max(1));
        self
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }

    pub fn unauthenticated() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "authentication is required",
        )
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }

    pub fn insufficient_scope(scope: &str) -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            format!("API token does not include scope '{scope}'"),
        )
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", message)
    }

    pub fn service_unavailable(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "service_unavailable",
            message,
        )
    }

    pub fn bad_gateway(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, "upstream_error", message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (
            self.status,
            Json(ErrorResponse {
                error: ErrorDetail {
                    code: self.code.to_owned(),
                    message: self.message,
                },
            }),
        )
            .into_response();
        if let Some(seconds) = self.retry_after
            && let Ok(value) = HeaderValue::from_str(&seconds.to_string())
        {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        response
    }
}

impl From<IdentityError> for ApiError {
    fn from(error: IdentityError) -> Self {
        match error {
            IdentityError::Database(error) => {
                tracing::error!(error = %error, "identity database operation failed");
                Self::internal("internal server error")
            }
            IdentityError::Crypto(message) => {
                tracing::error!(error = %message, "identity cryptography failed");
                Self::internal("internal server error")
            }
            IdentityError::Validation(message) => Self::bad_request(message),
            IdentityError::InvalidCredentials => Self::new(
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                "invalid username or password",
            ),
            IdentityError::NotFound => Self::not_found("resource not found"),
            IdentityError::Forbidden => Self::forbidden("permission denied"),
            IdentityError::Conflict(message) => Self::conflict(message),
        }
    }
}

impl From<SpaceError> for ApiError {
    fn from(error: SpaceError) -> Self {
        match error {
            SpaceError::Database(error) => {
                tracing::error!(error = %error, "space database operation failed");
                Self::internal("internal server error")
            }
            SpaceError::Validation(message) => Self::bad_request(message),
            SpaceError::NotFound => Self::not_found("resource not found"),
            SpaceError::Forbidden => Self::forbidden("permission denied"),
            SpaceError::Conflict(message) => Self::conflict(message),
        }
    }
}

impl From<MetadataError> for ApiError {
    fn from(error: MetadataError) -> Self {
        match error {
            MetadataError::Database(error) => {
                tracing::error!(error = %error, "metadata database operation failed");
                Self::internal("internal server error")
            }
            MetadataError::Validation(message) => Self::bad_request(message),
            MetadataError::NotFound => Self::not_found("resource not found"),
            MetadataError::Forbidden => Self::forbidden("permission denied"),
            MetadataError::Conflict(message) => Self::conflict(message),
        }
    }
}

impl From<OidcError> for ApiError {
    fn from(error: OidcError) -> Self {
        match error {
            OidcError::Database(error) => {
                tracing::error!(error = %error, "OIDC database operation failed");
                Self::internal("internal server error")
            }
            OidcError::Config(message) => {
                tracing::error!(error = %message, "OIDC is misconfigured");
                Self::internal("OIDC is not configured correctly")
            }
            OidcError::Http(message) => {
                tracing::warn!(error = %message, "OIDC provider request failed");
                Self::bad_gateway("OIDC provider is unavailable")
            }
            OidcError::ProviderNotFound => Self::not_found("OIDC provider not found"),
            OidcError::InvalidFlow => {
                Self::bad_request("login flow is invalid or has expired; start again")
            }
            OidcError::InvalidToken(message) => {
                tracing::warn!(error = %message, "OIDC ID token rejected");
                Self::new(
                    StatusCode::UNAUTHORIZED,
                    "invalid_token",
                    "OIDC identity token could not be verified",
                )
            }
            OidcError::Forbidden => Self::forbidden("OIDC login is not permitted"),
            OidcError::Session(message) => {
                tracing::error!(error = %message, "OIDC session creation failed");
                Self::internal("internal server error")
            }
        }
    }
}

impl From<DownloadError> for ApiError {
    fn from(error: DownloadError) -> Self {
        match error {
            DownloadError::Database(error) => {
                tracing::error!(error = %error, "download database operation failed");
                Self::internal("internal server error")
            }
            DownloadError::Storage(error) => {
                tracing::warn!(error = %error, "download storage operation failed");
                match error {
                    cloudfile_storage::StorageError::NotFound(_) => {
                        Self::not_found("file content not found")
                    }
                    cloudfile_storage::StorageError::InvalidConfig(message) => {
                        tracing::error!(error = %message, "storage configuration is invalid");
                        Self::internal("storage is not configured correctly")
                    }
                    _ => Self::bad_gateway("object storage request failed"),
                }
            }
            DownloadError::Metadata(error) => Self::from(error),
            DownloadError::Validation(message) => Self::bad_request(message),
            DownloadError::NotFound => Self::not_found("resource not found"),
            DownloadError::Forbidden => Self::forbidden("permission denied"),
            DownloadError::Conflict(message) => Self::conflict(message),
            DownloadError::RangeNotSatisfiable(_) => Self::new(
                StatusCode::RANGE_NOT_SATISFIABLE,
                "range_not_satisfiable",
                "requested range is not satisfiable",
            ),
        }
    }
}

impl From<PreviewError> for ApiError {
    fn from(error: PreviewError) -> Self {
        match error {
            PreviewError::Database(error) => {
                tracing::error!(error = %error, "preview database operation failed");
                Self::internal("internal server error")
            }
            PreviewError::Storage(error) => {
                tracing::warn!(error = %error, "preview storage operation failed");
                match error {
                    cloudfile_storage::StorageError::NotFound(_) => {
                        Self::not_found("preview content not found")
                    }
                    cloudfile_storage::StorageError::InvalidConfig(message) => {
                        tracing::error!(error = %message, "storage configuration is invalid");
                        Self::internal("storage is not configured correctly")
                    }
                    _ => Self::bad_gateway("object storage request failed"),
                }
            }
            PreviewError::Metadata(error) => Self::from(error),
            PreviewError::Validation(message) => Self::bad_request(message),
            PreviewError::NotFound => Self::not_found("resource not found"),
            PreviewError::Unsupported => Self::new(
                StatusCode::NOT_FOUND,
                "preview_unavailable",
                "preview is not available for this file",
            ),
            PreviewError::NotReady => Self::new(
                StatusCode::NOT_FOUND,
                "preview_not_ready",
                "preview is still being generated",
            ),
        }
    }
}

impl From<crate::authz::AuthzError> for ApiError {
    fn from(error: crate::authz::AuthzError) -> Self {
        match error {
            crate::authz::AuthzError::Database(error) => {
                tracing::error!(error = %error, "authorization database operation failed");
                Self::internal("internal server error")
            }
            crate::authz::AuthzError::Validation(message) => Self::bad_request(message),
            crate::authz::AuthzError::NotFound => Self::not_found("resource not found"),
            crate::authz::AuthzError::Forbidden => Self::forbidden("permission denied"),
        }
    }
}

impl From<SyncError> for ApiError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Database(error) => {
                tracing::error!(error = %error, "sync database operation failed");
                Self::internal("internal server error")
            }
            SyncError::Metadata(error) => Self::from(error),
            SyncError::Space(error) => Self::from(error),
            SyncError::Validation(message) => Self::bad_request(message),
            SyncError::InvalidCursor => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_cursor",
                "sync cursor is invalid",
            ),
            SyncError::InvalidPageToken => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_page_token",
                "snapshot page token is invalid",
            ),
            SyncError::ResetRequired => Self::new(
                StatusCode::GONE,
                "sync_reset_required",
                "sync cursor expired or generation changed; restart from snapshot",
            ),
        }
    }
}

impl From<UploadError> for ApiError {
    fn from(error: UploadError) -> Self {
        match error {
            UploadError::Database(error) => {
                tracing::error!(error = %error, "upload database operation failed");
                Self::internal("internal server error")
            }
            UploadError::Storage(error) => {
                tracing::warn!(error = %error, "upload storage operation failed");
                match error {
                    cloudfile_storage::StorageError::NotFound(_) => {
                        Self::not_found("object not found")
                    }
                    cloudfile_storage::StorageError::InvalidConfig(message) => {
                        tracing::error!(error = %message, "storage configuration is invalid");
                        Self::internal("storage is not configured correctly")
                    }
                    _ => Self::bad_gateway("object storage request failed"),
                }
            }
            UploadError::Metadata(error) => Self::from(error),
            UploadError::Validation(message) => Self::bad_request(message),
            UploadError::NotFound => Self::not_found("resource not found"),
            UploadError::Forbidden => Self::forbidden("permission denied"),
            UploadError::Conflict(message) => Self::conflict(message),
            UploadError::InProgress(message) => {
                Self::new(StatusCode::CONFLICT, "upload_in_progress", message)
            }
            UploadError::StateConflict(message) => {
                Self::new(StatusCode::CONFLICT, "upload_state_conflict", message)
            }
            UploadError::RequestTimeout(message) => {
                Self::new(StatusCode::REQUEST_TIMEOUT, "request_timeout", message)
            }
            UploadError::QuotaExceeded(message) => {
                Self::new(StatusCode::CONFLICT, "quota_exceeded", message)
            }
        }
    }
}

impl From<QuotaError> for ApiError {
    fn from(error: QuotaError) -> Self {
        match error {
            QuotaError::Database(error) => {
                tracing::error!(error = %error, "quota database operation failed");
                Self::internal("internal server error")
            }
            QuotaError::Validation(message) => Self::bad_request(message),
            QuotaError::NotFound => Self::not_found("resource not found"),
        }
    }
}

impl From<TrashError> for ApiError {
    fn from(error: TrashError) -> Self {
        match error {
            TrashError::Database(error) => {
                tracing::error!(error = %error, "trash database operation failed");
                Self::internal("internal server error")
            }
            TrashError::Validation(message) => Self::bad_request(message),
            TrashError::NotFound => Self::not_found("resource not found"),
            TrashError::Forbidden => Self::forbidden("permission denied"),
            TrashError::Conflict(message) => Self::conflict(message),
        }
    }
}

impl From<ShareError> for ApiError {
    fn from(error: ShareError) -> Self {
        match error {
            ShareError::Database(error) => {
                tracing::error!(error = %error, "share link database operation failed");
                Self::internal("internal server error")
            }
            ShareError::Space(error) => Self::from(error),
            ShareError::Validation(message) => Self::bad_request(message),
            ShareError::NotFound => Self::not_found("resource not found"),
            ShareError::Forbidden => Self::forbidden("permission denied"),
            ShareError::PasswordRequired => Self::new(
                StatusCode::UNAUTHORIZED,
                "share_password_required",
                "share password is required",
            ),
            ShareError::InvalidPassword => Self::new(
                StatusCode::UNAUTHORIZED,
                "invalid_share_password",
                "invalid share password",
            ),
            ShareError::Random(message) => {
                tracing::error!(error = %message, "share token generation failed");
                Self::internal("internal server error")
            }
            ShareError::TooLarge(message) => {
                Self::new(StatusCode::PAYLOAD_TOO_LARGE, "archive_too_large", message)
            }
            ShareError::RangeNotSatisfiable(_) => Self::new(
                StatusCode::RANGE_NOT_SATISFIABLE,
                "range_not_satisfiable",
                "range not satisfiable",
            ),
        }
    }
}

impl From<VersionError> for ApiError {
    fn from(error: VersionError) -> Self {
        match error {
            VersionError::Database(error) => {
                tracing::error!(error = %error, "version database operation failed");
                Self::internal("internal server error")
            }
            VersionError::Validation(message) => Self::bad_request(message),
            VersionError::NotFound => Self::not_found("resource not found"),
            VersionError::Forbidden => Self::forbidden("permission denied"),
            VersionError::Conflict(message) => Self::conflict(message),
            VersionError::QuotaExceeded(message) => {
                Self::new(StatusCode::CONFLICT, "quota_exceeded", message)
            }
        }
    }
}

impl From<CopyJobError> for ApiError {
    fn from(error: CopyJobError) -> Self {
        match error {
            CopyJobError::Database(error) => {
                tracing::error!(error = %error, "copy job database operation failed");
                Self::internal("internal server error")
            }
            CopyJobError::Storage(error) => {
                tracing::error!(error = %error, "copy job storage operation failed");
                Self::bad_gateway("object storage request failed")
            }
            CopyJobError::Metadata(error) => Self::from(error),
            CopyJobError::Space(error) => Self::from(error),
            CopyJobError::Sync(error) => Self::from(error),
            CopyJobError::Validation(message) => Self::bad_request(message),
            CopyJobError::NotFound => Self::not_found("resource not found"),
            CopyJobError::Forbidden => Self::forbidden("permission denied"),
            CopyJobError::Conflict(message) => Self::conflict(message),
            CopyJobError::QuotaExceeded(message) => {
                Self::new(StatusCode::CONFLICT, "quota_exceeded", message)
            }
            CopyJobError::Cancelled => Self::conflict("copy job was cancelled"),
        }
    }
}

impl From<TrashBatchError> for ApiError {
    fn from(error: TrashBatchError) -> Self {
        match error {
            TrashBatchError::Database(error) => {
                tracing::error!(error = %error, "trash batch database operation failed");
                Self::internal("internal server error")
            }
            TrashBatchError::Validation(message) => Self::bad_request(message),
            TrashBatchError::NotFound => Self::not_found("resource not found"),
            TrashBatchError::Forbidden => Self::forbidden("permission denied"),
            TrashBatchError::Conflict(message) => Self::conflict(message),
        }
    }
}

impl From<FileRequestError> for ApiError {
    fn from(error: FileRequestError) -> Self {
        match error {
            FileRequestError::Database(error) => {
                tracing::error!(error = %error, "file request database operation failed");
                Self::internal("internal server error")
            }
            FileRequestError::Storage(error) => {
                tracing::error!(error = %error, "file request storage operation failed");
                Self::bad_gateway("object storage request failed")
            }
            FileRequestError::Upload(error) => Self::from(error),
            FileRequestError::Validation(message) => Self::bad_request(message),
            FileRequestError::NotFound => Self::not_found("resource not found"),
            FileRequestError::Forbidden => Self::forbidden("permission denied"),
            FileRequestError::Conflict(message) => Self::conflict(message),
            FileRequestError::RequestTimeout(message) => {
                Self::new(StatusCode::REQUEST_TIMEOUT, "request_timeout", message)
            }
            FileRequestError::TooLarge(message) => {
                Self::new(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large", message)
            }
            FileRequestError::QuotaExceeded(message) => {
                Self::new(StatusCode::INSUFFICIENT_STORAGE, "quota_exceeded", message)
            }
        }
    }
}

impl From<WebhookError> for ApiError {
    fn from(error: WebhookError) -> Self {
        match error {
            WebhookError::Database(error) => {
                tracing::error!(error = %error, "webhook database operation failed");
                Self::internal("internal server error")
            }
            WebhookError::Validation(message) => Self::bad_request(message),
            WebhookError::NotFound => Self::not_found("resource not found"),
            WebhookError::Conflict(message) => Self::conflict(message),
        }
    }
}

impl From<crate::comments::CommentError> for ApiError {
    fn from(error: crate::comments::CommentError) -> Self {
        use crate::comments::CommentError;
        match error {
            CommentError::Database(error) => {
                tracing::error!(error = %error, "comment database operation failed");
                Self::internal("internal server error")
            }
            CommentError::Validation(message) => Self::bad_request(message),
            CommentError::NotFound => Self::not_found("resource not found"),
            CommentError::Forbidden => Self::forbidden("permission denied"),
        }
    }
}

impl From<crate::favorites::FavoriteError> for ApiError {
    fn from(error: crate::favorites::FavoriteError) -> Self {
        use crate::favorites::FavoriteError;
        match error {
            FavoriteError::Database(error) => {
                tracing::error!(error = %error, "favorite database operation failed");
                Self::internal("internal server error")
            }
            FavoriteError::Validation(message) => Self::bad_request(message),
            FavoriteError::NotFound => Self::not_found("resource not found"),
            FavoriteError::Forbidden => Self::forbidden("permission denied"),
        }
    }
}

impl From<crate::tags::TagError> for ApiError {
    fn from(error: crate::tags::TagError) -> Self {
        use crate::tags::TagError;
        match error {
            TagError::Database(error) => {
                tracing::error!(error = %error, "tag database operation failed");
                Self::internal("internal server error")
            }
            TagError::Validation(message) => Self::bad_request(message),
            TagError::NotFound => Self::not_found("resource not found"),
            TagError::Forbidden => Self::forbidden("permission denied"),
            TagError::Conflict(message) => Self::conflict(message),
        }
    }
}

impl From<crate::totp::TotpError> for ApiError {
    fn from(error: crate::totp::TotpError) -> Self {
        use crate::totp::TotpError;
        match error {
            TotpError::Database(error) => {
                tracing::error!(error = %error, "TOTP database operation failed");
                Self::internal("internal server error")
            }
            TotpError::Validation(message) => Self::bad_request(message),
            TotpError::InvalidCode => Self::new(
                StatusCode::UNAUTHORIZED,
                "invalid_mfa_code",
                "invalid TOTP or recovery code",
            ),
            TotpError::Expired => Self::new(
                StatusCode::UNAUTHORIZED,
                "mfa_challenge_expired",
                "MFA challenge is invalid or expired; sign in again",
            ),
            TotpError::RateLimited(seconds) => Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                "mfa_challenge_rate_limited",
                "too many invalid MFA attempts; sign in again later",
            )
            .with_retry_after(seconds),
            TotpError::SetupExpired => Self::new(
                StatusCode::BAD_REQUEST,
                "totp_setup_expired",
                "TOTP setup has expired; start setup again",
            ),
            TotpError::Conflict(message) => Self::conflict(message),
            TotpError::NotFound => Self::not_found("resource not found"),
            TotpError::Forbidden => Self::forbidden("TOTP is disabled"),
            TotpError::Config(message) => {
                tracing::error!(error = %message, "TOTP configuration error");
                Self::service_unavailable("TOTP is not configured correctly")
            }
        }
    }
}
