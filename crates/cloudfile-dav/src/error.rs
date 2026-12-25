use axum::{
    body::Body,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

#[derive(Debug, Clone)]
pub struct DavError {
    pub status: StatusCode,
    pub condition: Option<&'static str>,
    pub message: String,
    pub allow: Option<&'static str>,
    pub authenticate: bool,
    pub content_range: Option<String>,
}

impl DavError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            condition: None,
            message: message.into(),
            allow: None,
            authenticate: false,
            content_range: None,
        }
    }

    pub fn condition(
        status: StatusCode,
        condition: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            condition: Some(condition),
            message: message.into(),
            allow: None,
            authenticate: false,
            content_range: None,
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "resource not found")
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::condition(StatusCode::CONFLICT, "cannot-create-or-modify", message)
    }

    pub fn locked(message: impl Into<String>) -> Self {
        Self::condition(StatusCode::LOCKED, "lock-token-submitted", message)
    }

    pub fn precondition_failed(message: impl Into<String>) -> Self {
        Self::new(StatusCode::PRECONDITION_FAILED, message)
    }

    pub fn quota_exceeded(message: impl Into<String>) -> Self {
        Self::condition(
            StatusCode::INSUFFICIENT_STORAGE,
            "quota-not-exceeded",
            message,
        )
    }

    pub fn unauthorized() -> Self {
        let mut error = Self::new(StatusCode::UNAUTHORIZED, "authentication required");
        error.authenticate = true;
        error
    }

    pub fn method_not_allowed(allow: &'static str) -> Self {
        let mut error = Self::new(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
        error.allow = Some(allow);
        error
    }

    pub fn with_allow(mut self, allow: &'static str) -> Self {
        self.allow = Some(allow);
        self
    }

    pub fn with_header(mut self, content_range: String) -> Self {
        self.content_range = Some(content_range);
        self
    }
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

impl IntoResponse for DavError {
    fn into_response(self) -> Response {
        let body = match self.condition {
            Some(condition) => format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<d:error xmlns:d=\"DAV:\"><d:{condition}/><d:responsedescription>{}</d:responsedescription></d:error>",
                escape_xml(&self.message)
            ),
            None => String::new(),
        };
        let mut builder = Response::builder()
            .status(self.status)
            .header(header::CONTENT_TYPE, "application/xml; charset=utf-8");
        if let Some(allow) = self.allow {
            builder = builder.header(header::ALLOW, allow);
        }
        if self.authenticate {
            builder = builder.header(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Basic realm=\"cloudfile\", charset=\"UTF-8\""),
            );
        }
        if let Some(range) = self.content_range {
            builder = builder.header(header::CONTENT_RANGE, range);
        }
        builder
            .body(Body::from(body))
            .unwrap_or_else(|_| Response::new(Body::empty()))
    }
}
