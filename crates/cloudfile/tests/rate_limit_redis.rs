use std::{net::SocketAddr, time::Duration};

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use cloudfile::{
    metrics::{DbMetrics, Metrics},
    rate_limit::{RateLimitSettings, RateLimiter},
    router,
    state::AppState,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};
use tower::ServiceExt;
use uuid::Uuid;

fn redis_url() -> String {
    std::env::var("CLOUDFILE_TEST_REDIS_URL")
        .expect("CLOUDFILE_TEST_REDIS_URL must be set for Redis integration tests")
}

fn settings(enabled: bool, api_per_minute: u32) -> RateLimitSettings {
    RateLimitSettings {
        enabled,
        api_per_minute,
        auth_per_minute: api_per_minute,
        upload_per_minute: api_per_minute,
        download_per_minute: api_per_minute,
        preview_per_minute: api_per_minute,
        max_concurrent_requests: 16,
    }
}

async fn start_toggle_proxy(target: SocketAddr) -> (SocketAddr, watch::Sender<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("proxy binds an ephemeral port");
    let address = listener.local_addr().expect("proxy local address");
    let (enabled, _) = watch::channel(true);
    let task_enabled = enabled.clone();
    tokio::spawn(async move {
        let listener_state = task_enabled.subscribe();
        loop {
            let Ok((mut inbound, _)) = listener.accept().await else {
                break;
            };
            if !*listener_state.borrow() {
                drop(inbound);
                continue;
            }
            let mut connection_state = task_enabled.subscribe();
            tokio::spawn(async move {
                let Ok(mut outbound) = TcpStream::connect(target).await else {
                    return;
                };
                let mut inbound_buffer = [0_u8; 4096];
                let mut outbound_buffer = [0_u8; 4096];
                loop {
                    tokio::select! {
                        result = inbound.read(&mut inbound_buffer) => {
                            match result {
                                Ok(0) | Err(_) => break,
                                Ok(read) => {
                                    if outbound.write_all(&inbound_buffer[..read]).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        result = outbound.read(&mut outbound_buffer) => {
                            match result {
                                Ok(0) | Err(_) => break,
                                Ok(read) => {
                                    if inbound.write_all(&outbound_buffer[..read]).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        changed = connection_state.changed() => {
                            if changed.is_err() || !*connection_state.borrow() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    (address, enabled)
}

#[tokio::test]
async fn two_limiters_share_one_redis_bucket() {
    let prefix = format!("test-shared-{}", Uuid::now_v7());
    let limiter_a = RateLimiter::with_redis_url(
        settings(true, 2),
        Metrics::new(),
        Some(&redis_url()),
        &prefix,
        true,
    );
    let limiter_b = RateLimiter::with_redis_url(
        settings(true, 2),
        Metrics::new(),
        Some(&redis_url()),
        &prefix,
        true,
    );
    let client = format!("client-{}", Uuid::now_v7());

    assert!(limiter_a.check_async(&client, "api").await.is_ok());
    assert!(limiter_b.check_async(&client, "api").await.is_ok());
    let retry_after = limiter_b
        .check_async(&client, "api")
        .await
        .expect_err("third request must be limited across instances");
    assert!(retry_after >= 1);
    assert!(
        limiter_a.check_async("another-client", "api").await.is_ok(),
        "different clients must not share a bucket"
    );
}

#[tokio::test]
async fn redis_backed_routers_share_429_response_across_instances() {
    let prefix = format!("test-http-{}", Uuid::now_v7());
    let limiter_a = RateLimiter::with_redis_url(
        settings(true, 2),
        Metrics::new(),
        Some(&redis_url()),
        &prefix,
        true,
    );
    let limiter_b = RateLimiter::with_redis_url(
        settings(true, 2),
        Metrics::new(),
        Some(&redis_url()),
        &prefix,
        true,
    );
    let app_a = router(AppState::new().with_rate_limiter(limiter_a));
    let app_b = router(AppState::new().with_rate_limiter(limiter_b));
    let client = format!("203.0.113.{}", (Uuid::now_v7().as_u128() % 200) + 10);

    for app in [app_a.clone(), app_b.clone()] {
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/system/info")
                    .header("x-forwarded-for", &client)
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("request succeeds");
        assert_eq!(response.status(), StatusCode::OK);
    }

    let response = app_a
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/info")
                .header("x-forwarded-for", &client)
                .body(Body::empty())
                .expect("valid request"),
        )
        .await
        .expect("request succeeds");
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|seconds| seconds >= 1)
    );
}

#[tokio::test]
async fn redis_failure_falls_back_to_memory_and_records_metrics() {
    let metrics = Metrics::new();
    let limiter = RateLimiter::with_redis_url(
        settings(true, 1),
        metrics.clone(),
        Some("redis://127.0.0.1:1/0"),
        &format!("test-fallback-{}", Uuid::now_v7()),
        false,
    );
    let client = format!("fallback-{}", Uuid::now_v7());

    assert!(limiter.check_async(&client, "api").await.is_ok());
    let retry_after = limiter
        .check_async(&client, "api")
        .await
        .expect_err("fallback memory bucket must enforce the limit");
    assert!(retry_after >= 1);

    let rendered = metrics.render(&DbMetrics::default());
    assert!(rendered.contains("cloudfile_rate_limit_fallback_total 2"));
    assert!(rendered.contains("cloudfile_redis_errors_total 2"));
}

#[tokio::test]
async fn shared_redis_limit_ignores_spoofed_forwarded_headers() {
    let limiter = RateLimiter::with_redis_url(
        settings(true, 2),
        Metrics::new(),
        Some(&redis_url()),
        &format!("test-spoof-{}", Uuid::now_v7()),
        true,
    );
    let app = router(AppState::new().with_rate_limiter(limiter));
    let public_peer: SocketAddr = "198.51.100.10:40000".parse().expect("peer address");

    for spoof in ["198.51.100.1", "198.51.100.2"] {
        let mut request = Request::builder()
            .uri("/api/v1/system/info")
            .header("x-forwarded-for", spoof)
            .body(Body::empty())
            .expect("valid request");
        request.extensions_mut().insert(ConnectInfo(public_peer));
        let response = app
            .clone()
            .oneshot(request)
            .await
            .expect("request succeeds");
        assert_eq!(response.status(), StatusCode::OK);
    }

    let mut request = Request::builder()
        .uri("/api/v1/system/info")
        .header("x-forwarded-for", "198.51.100.3")
        .body(Body::empty())
        .expect("valid request");
    request.extensions_mut().insert(ConnectInfo(public_peer));
    let response = app.oneshot(request).await.expect("request succeeds");
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn redis_backend_reconnects_after_proxy_outage() {
    let redis = url::Url::parse(&redis_url()).expect("valid Redis test URL");
    let target: SocketAddr = format!(
        "{}:{}",
        redis.host_str().expect("Redis host"),
        redis.port_or_known_default().expect("Redis port")
    )
    .parse()
    .expect("Redis socket address");
    let (proxy_addr, enabled) = start_toggle_proxy(target).await;
    let metrics = Metrics::new();
    let limiter = RateLimiter::with_redis_url(
        settings(true, 1),
        metrics.clone(),
        Some(&format!("redis://{proxy_addr}/0")),
        &format!("test-recover-{}", Uuid::now_v7()),
        true,
    );
    let client = format!("recover-{}", Uuid::now_v7());

    assert!(
        limiter.check_async(&client, "api").await.is_ok(),
        "initial request uses Redis"
    );

    enabled.send(false).expect("proxy has a listener");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        limiter.check_async(&client, "api").await.is_ok(),
        "first request after outage uses the local fallback"
    );
    let rendered = metrics.render(&DbMetrics::default());
    assert!(rendered.contains("cloudfile_rate_limit_fallback_total 1"));

    enabled.send(true).expect("proxy still running");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let result = limiter.check_async(&client, "api").await;
    assert!(
        result.is_err(),
        "reconnected Redis bucket must reject the exhausted client"
    );
    let rendered = metrics.render(&DbMetrics::default());
    assert!(
        rendered.contains("cloudfile_rate_limit_fallback_total 1"),
        "request after recovery must use Redis, not fallback: {rendered}"
    );
}

#[tokio::test]
async fn disabled_rate_limit_does_not_call_redis_or_fallback() {
    let metrics = Metrics::new();
    let limiter = RateLimiter::with_redis_url(
        settings(false, 1),
        metrics.clone(),
        Some("redis://127.0.0.1:1/0"),
        &format!("test-disabled-{}", Uuid::now_v7()),
        false,
    );

    assert!(limiter.check_async("client", "api").await.is_ok());
    let rendered = metrics.render(&DbMetrics::default());
    assert!(rendered.contains("cloudfile_rate_limit_fallback_total 0"));
    assert!(rendered.contains("cloudfile_redis_errors_total 0"));
}
