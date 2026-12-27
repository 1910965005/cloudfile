//! Request context middleware: request IDs, tracing span, rate limiting,
//! concurrency protection and Prometheus HTTP metrics.

use std::{
    net::{IpAddr, SocketAddr},
    time::Instant,
};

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

fn is_trusted_proxy(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
    }
}

fn parse_forwarded_ip(value: &str) -> Option<IpAddr> {
    value.trim().parse::<IpAddr>().ok()
}

fn client_key(request: &Request) -> String {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|address| address.ip());
    if let Some(peer_ip) = peer {
        if is_trusted_proxy(peer_ip) {
            // The bundled reverse proxy overwrites X-Real-IP with the real
            // client. For X-Forwarded-For, trust only the right-most entry
            // appended by the proxy, never attacker-controlled left entries.
            if let Some(real_ip) = request
                .headers()
                .get("x-real-ip")
                .and_then(|value| value.to_str().ok())
                .and_then(parse_forwarded_ip)
            {
                return real_ip.to_string();
            }
            if let Some(forwarded) = request
                .headers()
                .get("x-forwarded-for")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit(',').next())
                .and_then(parse_forwarded_ip)
            {
                return forwarded.to_string();
            }
        }
        return peer_ip.to_string();
    }
    // In-process tests and non-socket transports have no peer address.
    if let Some(forwarded) = request
        .headers()
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.rsplit(',').next())
        .and_then(parse_forwarded_ip)
    {
        return forwarded.to_string();
    }
    if let Some(real_ip) = request
        .headers()
        .get("x-real-ip")
        .and_then(|value| value.to_str().ok())
        .and_then(parse_forwarded_ip)
    {
        return real_ip.to_string();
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
        } else if let Err(retry_after) = state.rate_limiter().check_async(&client, category).await {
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
