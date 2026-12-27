//! Lightweight in-process Prometheus counters plus scrape-time database gauges.
//!
//! The API exposes `/metrics` in Prometheus text exposition format. In-memory
//! counters cover HTTP traffic and rate-limit rejections; durable gauges are
//! queried from PostgreSQL at scrape time so worker and preview-worker state
//! (task queue, uploads, preview assets, packs, quota) is observable without
//! extra push infrastructure.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct HttpKey {
    method: String,
    route: String,
    status: u16,
}

#[derive(Debug, Default, Clone)]
struct MetricsState {
    http_requests: BTreeMap<HttpKey, u64>,
    http_duration_count: u64,
    http_duration_sum_seconds: f64,
    rate_limited: u64,
    quota_updates: u64,
    rate_limit_fallbacks: u64,
    redis_errors: u64,
    sse_pubsub_published: u64,
    sse_pubsub_received: u64,
    sse_pubsub_errors: u64,
    totp_verify_failures: u64,
    totp_recovery_codes_used: u64,
    oidc_role_sync_success: u64,
    oidc_role_sync_failure: u64,
}

#[derive(Debug, Clone, Default)]
pub struct DbMetrics {
    pub db_available: bool,
    pub tasks: Vec<(String, String, i64)>,
    pub upload_sessions: Vec<(String, i64)>,
    pub preview_assets: Vec<(String, i64)>,
    pub preview_packs: Vec<(String, i64)>,
    pub sync_changes: i64,
    pub quota_bytes: i64,
    pub quota_used_bytes: i64,
    pub quota_reserved_bytes: i64,
    pub copy_jobs: Vec<(String, i64)>,
    pub trash_batches: Vec<(String, i64)>,
    pub trash_entries: i64,
    pub trash_purged_bytes: i64,
}

#[derive(Debug, Clone)]
pub struct Metrics {
    inner: Arc<Mutex<MetricsState>>,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(MetricsState::default())),
        }
    }

    pub fn record_http(&self, method: &str, route: &str, status: u16, duration: Duration) {
        if let Ok(mut state) = self.inner.lock() {
            let key = HttpKey {
                method: method.to_owned(),
                route: route.to_owned(),
                status,
            };
            *state.http_requests.entry(key).or_insert(0) += 1;
            state.http_duration_count = state.http_duration_count.saturating_add(1);
            state.http_duration_sum_seconds += duration.as_secs_f64();
        }
    }

    pub fn record_rate_limited(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.rate_limited = state.rate_limited.saturating_add(1);
        }
    }

    pub fn record_quota_update(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.quota_updates = state.quota_updates.saturating_add(1);
        }
    }

    pub fn record_rate_limit_fallback(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.rate_limit_fallbacks = state.rate_limit_fallbacks.saturating_add(1);
        }
    }

    pub fn record_redis_error(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.redis_errors = state.redis_errors.saturating_add(1);
        }
    }

    pub fn record_sse_pubsub_published(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.sse_pubsub_published = state.sse_pubsub_published.saturating_add(1);
        }
    }

    pub fn record_sse_pubsub_received(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.sse_pubsub_received = state.sse_pubsub_received.saturating_add(1);
        }
    }

    pub fn record_sse_pubsub_error(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.sse_pubsub_errors = state.sse_pubsub_errors.saturating_add(1);
        }
    }

    pub fn record_totp_verify_failure(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.totp_verify_failures = state.totp_verify_failures.saturating_add(1);
        }
    }

    pub fn record_totp_recovery_used(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.totp_recovery_codes_used = state.totp_recovery_codes_used.saturating_add(1);
        }
    }

    pub fn record_oidc_role_sync(&self, success: bool) {
        if let Ok(mut state) = self.inner.lock() {
            if success {
                state.oidc_role_sync_success = state.oidc_role_sync_success.saturating_add(1);
            } else {
                state.oidc_role_sync_failure = state.oidc_role_sync_failure.saturating_add(1);
            }
        }
    }

    pub fn render(&self, db: &DbMetrics) -> String {
        let mut output = String::new();
        let snapshot = self
            .inner
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default();

        line(
            &mut output,
            "# HELP cloudfile_http_requests_total Total HTTP requests handled by this API process.",
            "# TYPE cloudfile_http_requests_total counter",
        );
        for (key, count) in &snapshot.http_requests {
            output.push_str(&format!(
                "cloudfile_http_requests_total{{method=\"{}\",route=\"{}\",status=\"{}\"}} {}\n",
                escape_label(&key.method),
                escape_label(&key.route),
                key.status,
                count
            ));
        }
        line(
            &mut output,
            "# HELP cloudfile_http_request_duration_seconds HTTP request duration summary.",
            "# TYPE cloudfile_http_request_duration_seconds summary",
        );
        output.push_str(&format!(
            "cloudfile_http_request_duration_seconds_sum {:.6}\n",
            snapshot.http_duration_sum_seconds
        ));
        output.push_str(&format!(
            "cloudfile_http_request_duration_seconds_count {}\n",
            snapshot.http_duration_count
        ));
        line(
            &mut output,
            "# HELP cloudfile_rate_limit_rejected_total Requests rejected by rate limiting or concurrency protection.",
            "# TYPE cloudfile_rate_limit_rejected_total counter",
        );
        output.push_str(&format!(
            "cloudfile_rate_limit_rejected_total {}\n",
            snapshot.rate_limited
        ));
        line(
            &mut output,
            "# HELP cloudfile_quota_updates_total Administrative quota updates applied.",
            "# TYPE cloudfile_quota_updates_total counter",
        );
        output.push_str(&format!(
            "cloudfile_quota_updates_total {}\n",
            snapshot.quota_updates
        ));
        line(
            &mut output,
            "# HELP cloudfile_rate_limit_fallback_total Shared limiter checks that fell back to in-process buckets.",
            "# TYPE cloudfile_rate_limit_fallback_total counter",
        );
        output.push_str(&format!(
            "cloudfile_rate_limit_fallback_total {}\n",
            snapshot.rate_limit_fallbacks
        ));
        line(
            &mut output,
            "# HELP cloudfile_redis_errors_total Redis operation errors observed by this process.",
            "# TYPE cloudfile_redis_errors_total counter",
        );
        output.push_str(&format!(
            "cloudfile_redis_errors_total {}\n",
            snapshot.redis_errors
        ));
        line(
            &mut output,
            "# HELP cloudfile_sse_pubsub_published_total SSE notices published to Redis.",
            "# TYPE cloudfile_sse_pubsub_published_total counter",
        );
        output.push_str(&format!(
            "cloudfile_sse_pubsub_published_total {}\n",
            snapshot.sse_pubsub_published
        ));
        line(
            &mut output,
            "# HELP cloudfile_sse_pubsub_received_total SSE notices received from Redis.",
            "# TYPE cloudfile_sse_pubsub_received_total counter",
        );
        output.push_str(&format!(
            "cloudfile_sse_pubsub_received_total {}\n",
            snapshot.sse_pubsub_received
        ));
        line(
            &mut output,
            "# HELP cloudfile_sse_pubsub_errors_total SSE Redis Pub/Sub errors.",
            "# TYPE cloudfile_sse_pubsub_errors_total counter",
        );
        output.push_str(&format!(
            "cloudfile_sse_pubsub_errors_total {}\n",
            snapshot.sse_pubsub_errors
        ));
        line(
            &mut output,
            "# HELP cloudfile_totp_verify_failures_total TOTP verification failures.",
            "# TYPE cloudfile_totp_verify_failures_total counter",
        );
        output.push_str(&format!(
            "cloudfile_totp_verify_failures_total {}\n",
            snapshot.totp_verify_failures
        ));
        line(
            &mut output,
            "# HELP cloudfile_totp_recovery_codes_used_total One-time TOTP recovery codes consumed.",
            "# TYPE cloudfile_totp_recovery_codes_used_total counter",
        );
        output.push_str(&format!(
            "cloudfile_totp_recovery_codes_used_total {}\n",
            snapshot.totp_recovery_codes_used
        ));
        line(
            &mut output,
            "# HELP cloudfile_oidc_role_sync_total OIDC role sync outcomes.",
            "# TYPE cloudfile_oidc_role_sync_total counter",
        );
        output.push_str(&format!(
            "cloudfile_oidc_role_sync_total{{result=\"success\"}} {}\n",
            snapshot.oidc_role_sync_success
        ));
        output.push_str(&format!(
            "cloudfile_oidc_role_sync_total{{result=\"failure\"}} {}\n",
            snapshot.oidc_role_sync_failure
        ));
        line(
            &mut output,
            "# HELP cloudfile_build_info Build information for the running API process.",
            "# TYPE cloudfile_build_info gauge",
        );
        output.push_str(&format!(
            "cloudfile_build_info{{version=\"{}\"}} 1\n",
            escape_label(env!("CARGO_PKG_VERSION"))
        ));

        line(
            &mut output,
            "# HELP cloudfile_db_available Whether the PostgreSQL scrape snapshot succeeded.",
            "# TYPE cloudfile_db_available gauge",
        );
        output.push_str(&format!(
            "cloudfile_db_available {}\n",
            if db.db_available { 1 } else { 0 }
        ));

        line(
            &mut output,
            "# HELP cloudfile_tasks Durable task queue rows by queue and status.",
            "# TYPE cloudfile_tasks gauge",
        );
        for (queue, status, count) in &db.tasks {
            output.push_str(&format!(
                "cloudfile_tasks{{queue=\"{}\",status=\"{}\"}} {}\n",
                escape_label(queue),
                escape_label(status),
                count
            ));
        }
        line(
            &mut output,
            "# HELP cloudfile_upload_sessions Upload sessions by status.",
            "# TYPE cloudfile_upload_sessions gauge",
        );
        for (status, count) in &db.upload_sessions {
            output.push_str(&format!(
                "cloudfile_upload_sessions{{status=\"{}\"}} {}\n",
                escape_label(status),
                count
            ));
        }
        line(
            &mut output,
            "# HELP cloudfile_preview_assets Derived preview assets by status.",
            "# TYPE cloudfile_preview_assets gauge",
        );
        for (status, count) in &db.preview_assets {
            output.push_str(&format!(
                "cloudfile_preview_assets{{status=\"{}\"}} {}\n",
                escape_label(status),
                count
            ));
        }
        line(
            &mut output,
            "# HELP cloudfile_preview_packs Preview pack objects by status.",
            "# TYPE cloudfile_preview_packs gauge",
        );
        for (status, count) in &db.preview_packs {
            output.push_str(&format!(
                "cloudfile_preview_packs{{status=\"{}\"}} {}\n",
                escape_label(status),
                count
            ));
        }
        line(
            &mut output,
            "# HELP cloudfile_sync_changes Current retained sync change log rows.",
            "# TYPE cloudfile_sync_changes gauge",
        );
        output.push_str(&format!("cloudfile_sync_changes {}\n", db.sync_changes));
        line(
            &mut output,
            "# HELP cloudfile_quota_bytes_total Total configured space quota bytes.",
            "# TYPE cloudfile_quota_bytes_total gauge",
        );
        output.push_str(&format!("cloudfile_quota_bytes_total {}\n", db.quota_bytes));
        line(
            &mut output,
            "# HELP cloudfile_quota_used_bytes_total Total used space quota bytes.",
            "# TYPE cloudfile_quota_used_bytes_total gauge",
        );
        output.push_str(&format!(
            "cloudfile_quota_used_bytes_total {}\n",
            db.quota_used_bytes
        ));
        line(
            &mut output,
            "# HELP cloudfile_quota_reserved_bytes_total Total reserved upload/copy quota bytes.",
            "# TYPE cloudfile_quota_reserved_bytes_total gauge",
        );
        output.push_str(&format!(
            "cloudfile_quota_reserved_bytes_total {}\n",
            db.quota_reserved_bytes
        ));
        line(
            &mut output,
            "# HELP cloudfile_copy_jobs Folder copy jobs by status.",
            "# TYPE cloudfile_copy_jobs gauge",
        );
        for (status, count) in &db.copy_jobs {
            output.push_str(&format!(
                "cloudfile_copy_jobs{{status=\"{}\"}} {}\n",
                escape_label(status),
                count
            ));
        }
        line(
            &mut output,
            "# HELP cloudfile_trash_batches Recycle-bin batches by status.",
            "# TYPE cloudfile_trash_batches gauge",
        );
        for (status, count) in &db.trash_batches {
            output.push_str(&format!(
                "cloudfile_trash_batches{{status=\"{}\"}} {}\n",
                escape_label(status),
                count
            ));
        }
        line(
            &mut output,
            "# HELP cloudfile_trash_entries Deleted file/folder rows in recycle bins.",
            "# TYPE cloudfile_trash_entries gauge",
        );
        output.push_str(&format!("cloudfile_trash_entries {}\n", db.trash_entries));
        line(
            &mut output,
            "# HELP cloudfile_trash_purged_bytes_total Bytes released by completed purge/clear batches.",
            "# TYPE cloudfile_trash_purged_bytes_total counter",
        );
        output.push_str(&format!(
            "cloudfile_trash_purged_bytes_total {}\n",
            db.trash_purged_bytes
        ));
        output
    }
}

fn line(output: &mut String, help: &str, kind: &str) {
    output.push_str(help);
    output.push('\n');
    output.push_str(kind);
    output.push('\n');
}

fn escape_label(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_counters_and_database_gauges_in_prometheus_format() {
        let metrics = Metrics::new();
        metrics.record_http("GET", "/healthz", 200, Duration::from_millis(12));
        metrics.record_http("GET", "/healthz", 200, Duration::from_millis(8));
        metrics.record_rate_limited();
        metrics.record_quota_update();
        let db = DbMetrics {
            db_available: true,
            tasks: vec![("preview".to_owned(), "available".to_owned(), 3)],
            upload_sessions: vec![("created".to_owned(), 1)],
            preview_assets: vec![("ready".to_owned(), 2)],
            preview_packs: vec![("sealed".to_owned(), 1)],
            sync_changes: 7,
            quota_bytes: 1000,
            quota_used_bytes: 400,
            quota_reserved_bytes: 50,
            copy_jobs: vec![("succeeded".to_owned(), 2)],
            trash_batches: vec![("succeeded".to_owned(), 1)],
            trash_entries: 4,
            trash_purged_bytes: 120,
        };
        let rendered = metrics.render(&db);
        assert!(rendered.contains(
            "cloudfile_http_requests_total{method=\"GET\",route=\"/healthz\",status=\"200\"} 2"
        ));
        assert!(rendered.contains("cloudfile_http_request_duration_seconds_count 2"));
        assert!(rendered.contains("cloudfile_rate_limit_rejected_total 1"));
        assert!(rendered.contains("cloudfile_quota_updates_total 1"));
        assert!(rendered.contains("cloudfile_db_available 1"));
        assert!(rendered.contains("cloudfile_tasks{queue=\"preview\",status=\"available\"} 3"));
        assert!(rendered.contains("cloudfile_preview_packs{status=\"sealed\"} 1"));
        assert!(rendered.contains("cloudfile_sync_changes 7"));
        assert!(rendered.contains("cloudfile_quota_used_bytes_total 400"));
        assert!(rendered.contains("cloudfile_copy_jobs{status=\"succeeded\"} 2"));
        assert!(rendered.contains("cloudfile_trash_batches{status=\"succeeded\"} 1"));
        assert!(rendered.contains("cloudfile_trash_entries 4"));
        assert!(rendered.contains("cloudfile_trash_purged_bytes_total 120"));
    }
}
