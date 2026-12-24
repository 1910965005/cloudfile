//! Request context middleware: request IDs, tracing span, rate limiting,
//! concurrency protection and Prometheus HTTP metrics.

use std::{net::SocketAddr, time::Instant};

use axum::{
    Json,
    extract::{ConnectInfo, MatchedPath, Request, State},
    http::{HeaderName, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tracing::Instrument;
use uuid::Uuid;

use crate::{
    http::error::{ErrorDetail, ErrorResponse},
    rate_limit::classify_path,
    state::AppState,
};

pub const REQUEST_ID_HEADER: &str = "x-request-id";

fn resolve_request_id(request: &Request) -> String {
    if let Some(value) = request
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
    {
        let trimmed = value.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 128
            && trimmed
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':'))
        {
            return trimmed.to_owned();
        }
    }
    Uuid::now_v7().to_string()
}

fn client_key(request: &Request) -> String {
    if let Some(ConnectInfo(address)) = request.extensions().get::<ConnectInfo<SocketAddr>>() {
        return address.ip().to_string();
    }
    if let Some(forwarded) = request
        .headers()
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return format!("xff:{forwarded}");
    }
    if let Some(real_ip) = request
        .headers()
        .get("x-real-ip")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return format!("real:{real_ip}");
    }
    "local".to_owned()
}

fn with_request_id(mut response: Response, request_id: &str) -> Response {
    if let Ok(value) = HeaderValue::from_str(request_id) {
        response
            .headers_mut()
            .insert(HeaderName::from_static(REQUEST_ID_HEADER), value);
    }
    response
}

fn error_response(
    status: StatusCode,
    code: &'static str,
    message: &'static str,
    retry_after: Option<u64>,
    request_id: &str,
) -> Response {
    let mut response = (
        status,
        Json(ErrorResponse {
            error: ErrorDetail {
                code: code.to_owned(),
                message: message.to_owned(),
            },
        }),
    )
        .into_response();
    if let Some(seconds) = retry_after
        && let Ok(value) = HeaderValue::from_str(&seconds.to_string())
    {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    with_request_id(response, request_id)
}

pub async fn observe_request(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let request_id = resolve_request_id(&request);
    let method = request.method().as_str().to_owned();
    let path = request.uri().path().to_owned();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| matched.as_str().to_owned())
        .unwrap_or_else(|| "unmatched".to_owned());
    let category = classify_path(&path);
    let client = client_key(&request);
    let request_id_for_span = request_id.clone();
    let span = tracing::info_span!(
        "http_request",
        request_id = %request_id_for_span,
        method = %method,
        route = %route,
    );

    let future = async move {
        let started = Instant::now();
        let (response, permit) = if category == "system" {
            (next.run(request).await, None)
        } else if let Err(retry_after) = state.rate_limiter().check(&client, category) {
            state.metrics().record_rate_limited();
            (
                error_response(
                    StatusCode::TOO_MANY_REQUESTS,
                    "rate_limited",
                    "too many requests; retry later",
                    Some(retry_after),
                    &request_id,
                ),
                None,
            )
        } else {
            match state.rate_limiter().try_acquire_slot() {
                Err(_) => (
                    error_response(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "server_busy",
                        "server is handling too many concurrent requests",
                        Some(1),
                        &request_id,
                    ),
                    None,
                ),
                Ok(permit) => {
                    let response = next.run(request).await;
                    (response, permit)
                }
            }
        };
        state.metrics().record_http(
            &method,
            &route,
            response.status().as_u16(),
            started.elapsed(),
        );
        drop(permit);
        with_request_id(response, &request_id)
    };
    future.instrument(span).await
}
