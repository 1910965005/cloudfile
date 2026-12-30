//! Server-sent events client for `/api/v1/sync/events`.
//!
//! Provides a chunk-safe SSE decoder, typed sync notifications (`change`,
//! `access_changed`, `resync`), heartbeat/retry handling, reconnection delay
//! policy and a cancellable streaming client built on the shared transport.

use std::{
    collections::VecDeque,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use http::{Method, header};
use http_body_util::BodyExt;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{
    error::KernelError,
    transport::{ApiClient, StreamResponse},
};

pub const SYNC_EVENTS_PATH: &str = "/api/v1/sync/events";
pub const DEFAULT_SSE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseMessage {
    Event { event: String, data: String },
    Heartbeat,
    Retry { milliseconds: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncNotification {
    Change {
        space_id: String,
        seq: i64,
        reset_required: bool,
    },
    AccessChanged {
        reason: Option<String>,
    },
    Resync {
        reason: Option<String>,
    },
}

/// Incremental SSE decoder that handles chunk boundaries, CRLF/LF line
/// endings, multi-line data, comments/heartbeats and `retry:` directives.
#[derive(Debug, Default)]
pub struct SseDecoder {
    buffer: String,
    event_name: Option<String>,
    data_lines: Vec<String>,
    comment_only: bool,
    retry_pending: Option<u64>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, chunk: &str) -> Vec<SseMessage> {
        self.buffer.push_str(chunk);
        let mut messages = Vec::new();
        while let Some(index) = self.buffer.find('\n') {
            let mut line = self.buffer[..index].to_owned();
            self.buffer.drain(..=index);
            if line.ends_with('\r') {
                line.pop();
            }
            self.process_line(&line, &mut messages);
        }
        messages
    }

    fn process_line(&mut self, line: &str, messages: &mut Vec<SseMessage>) {
        if line.is_empty() {
            self.dispatch(messages);
            return;
        }
        if line.starts_with(':') {
            self.comment_only = true;
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "event" => self.event_name = Some(value.to_owned()),
            "data" => self.data_lines.push(value.to_owned()),
            "retry" => {
                if let Ok(milliseconds) = value.trim().parse::<u64>() {
                    self.retry_pending = Some(milliseconds);
                }
            }
            _ => {}
        }
    }

    fn dispatch(&mut self, messages: &mut Vec<SseMessage>) {
        if !self.data_lines.is_empty() {
            let event = self
                .event_name
                .take()
                .unwrap_or_else(|| "message".to_owned());
            let data = std::mem::take(&mut self.data_lines).join("\n");
            messages.push(SseMessage::Event { event, data });
        } else if self.comment_only {
            messages.push(SseMessage::Heartbeat);
        }
        if let Some(milliseconds) = self.retry_pending.take() {
            messages.push(SseMessage::Retry { milliseconds });
        }
        self.event_name = None;
        self.comment_only = false;
        self.data_lines.clear();
    }
}

pub fn parse_sync_notification(event: &str, data: &str) -> Option<SyncNotification> {
    match event {
        "change" => {
            let value: Value = serde_json::from_str(data).ok()?;
            Some(SyncNotification::Change {
                space_id: value.get("spaceId")?.as_str()?.to_owned(),
                seq: value.get("seq")?.as_i64()?,
                reset_required: value
                    .get("resetRequired")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        }
        "access_changed" => Some(SyncNotification::AccessChanged {
            reason: reason_from_data(data),
        }),
        "resync" => Some(SyncNotification::Resync {
            reason: reason_from_data(data),
        }),
        _ => None,
    }
}

fn reason_from_data(data: &str) -> Option<String> {
    serde_json::from_str::<Value>(data).ok().and_then(|value| {
        value
            .get("reason")
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

#[derive(Debug, Clone, Copy)]
pub struct SseReconnectPolicy {
    pub initial_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl Default for SseReconnectPolicy {
    fn default() -> Self {
        Self {
            initial_delay_ms: 1_000,
            max_delay_ms: 30_000,
        }
    }
}

impl SseReconnectPolicy {
    /// Exponential backoff from 1s to 30s with +/-25% jitter.
    pub fn delay(&self, attempt: u32) -> Duration {
        self.delay_with_jitter(attempt, time_jitter_fraction())
    }

    pub fn delay_with_jitter(&self, attempt: u32, jitter_fraction: f64) -> Duration {
        let shift = attempt.min(10);
        let exponential = self
            .initial_delay_ms
            .saturating_mul(1_u64 << shift)
            .min(self.max_delay_ms);
        let factor = 0.75 + 0.5 * jitter_fraction.clamp(0.0, 1.0);
        let jittered = (exponential as f64 * factor).min(self.max_delay_ms as f64);
        Duration::from_millis(jittered.round() as u64)
    }
}

fn time_jitter_fraction() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| f64::from(duration.subsec_nanos()) / 1_000_000_000.0)
        .unwrap_or(0.5)
}

pub struct SyncEventStream {
    body: StreamResponseBody,
    decoder: SseDecoder,
    pending: VecDeque<SseMessage>,
    retry_ms: Option<u64>,
    idle_timeout: Duration,
}

type StreamResponseBody = hyper::body::Incoming;

impl SyncEventStream {
    pub fn from_stream_response(response: StreamResponse) -> Result<Self, KernelError> {
        let content_type = response
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if !content_type
            .to_ascii_lowercase()
            .starts_with("text/event-stream")
        {
            return Err(KernelError::general(
                "sync events response is not text/event-stream",
            ));
        }
        Ok(Self {
            body: response.body,
            decoder: SseDecoder::new(),
            pending: VecDeque::new(),
            retry_ms: None,
            idle_timeout: DEFAULT_SSE_IDLE_TIMEOUT,
        })
    }

    pub fn with_idle_timeout(mut self, idle_timeout: Duration) -> Self {
        self.idle_timeout = idle_timeout;
        self
    }

    pub fn retry_ms(&self) -> Option<u64> {
        self.retry_ms
    }

    pub async fn next_event(
        &mut self,
        cancel: Option<&CancellationToken>,
    ) -> Result<Option<SyncNotification>, KernelError> {
        loop {
            while let Some(message) = self.pending.pop_front() {
                match message {
                    SseMessage::Retry { milliseconds } => self.retry_ms = Some(milliseconds),
                    SseMessage::Heartbeat => {}
                    SseMessage::Event { event, data } => {
                        if let Some(notification) = parse_sync_notification(&event, &data) {
                            return Ok(Some(notification));
                        }
                    }
                }
            }
            let frame = {
                let next = tokio::time::timeout(self.idle_timeout, self.body.frame());
                match cancel {
                    Some(token) => tokio::select! {
                        _ = token.cancelled() => {
                            return Err(KernelError::general("SSE stream cancelled"));
                        }
                        result = next => result,
                    },
                    None => next.await,
                }
            };
            let frame = frame.map_err(|_| KernelError::network("SSE stream timed out"))?;
            match frame {
                None => return Ok(None),
                Some(Err(error)) => {
                    return Err(KernelError::network(format!("SSE stream failed: {error}")));
                }
                Some(Ok(frame)) => {
                    if let Some(data) = frame.data_ref() {
                        let text = String::from_utf8_lossy(data);
                        let messages = self.decoder.feed(&text);
                        self.pending.extend(messages);
                    }
                }
            }
        }
    }
}

pub async fn connect_sync_events(
    client: &ApiClient,
    cancel: Option<&CancellationToken>,
) -> Result<SyncEventStream, KernelError> {
    let headers = vec![("Accept".to_owned(), "text/event-stream".to_owned())];
    let response = client
        .open_stream(Method::GET, SYNC_EVENTS_PATH, &headers, None, true, cancel)
        .await?;
    if !response.status.is_success() {
        let status = response.status;
        let headers = response.headers;
        let body = tokio::time::timeout(client.timeout(), response.body.collect())
            .await
            .map_err(|_| KernelError::network("error response timed out"))?
            .map_err(|error| {
                KernelError::network(format!("failed to read error response: {error}"))
            })?
            .to_bytes();
        return Err(KernelError::from_http_with_headers(status, &body, &headers));
    }
    SyncEventStream::from_stream_response(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_change_access_heartbeat_retry_and_chunk_boundaries() {
        let mut decoder = SseDecoder::new();
        assert!(decoder.feed("retry: 3000\n").is_empty());
        assert_eq!(
            decoder.feed("\n"),
            vec![SseMessage::Retry { milliseconds: 3000 }]
        );

        assert!(decoder.feed(": ping\n").is_empty());
        assert_eq!(decoder.feed("\n"), vec![SseMessage::Heartbeat]);

        let mut first = decoder.feed("event: change\ndata: {\"spaceId\":\"s1\",");
        assert!(first.is_empty());
        first.extend(decoder.feed("\"seq\":7,\"resetRequired\":true}\n\n"));
        assert_eq!(first.len(), 1);
        let SseMessage::Event { event, data } = &first[0] else {
            panic!("expected event");
        };
        assert_eq!(event, "change");
        assert_eq!(
            parse_sync_notification(event, data),
            Some(SyncNotification::Change {
                space_id: "s1".to_owned(),
                seq: 7,
                reset_required: true,
            })
        );
    }

    #[test]
    fn parses_access_changed_resync_and_ignores_unknown_or_malformed_events() {
        let mut decoder = SseDecoder::new();
        let messages = decoder.feed(
            "event: access_changed\ndata: {\"reason\":\"spaces_changed\"}\n\n\
             event: resync\ndata: {\"reason\":\"lagged\"}\n\n\
             event: change\ndata: not-json\n\n\
             event: other\ndata: {}\n\n",
        );
        let mut notifications = Vec::new();
        for message in messages {
            if let SseMessage::Event { event, data } = message
                && let Some(notification) = parse_sync_notification(&event, &data)
            {
                notifications.push(notification);
            }
        }
        assert_eq!(
            notifications,
            vec![
                SyncNotification::AccessChanged {
                    reason: Some("spaces_changed".to_owned())
                },
                SyncNotification::Resync {
                    reason: Some("lagged".to_owned())
                },
            ]
        );
    }

    #[test]
    fn handles_multiline_data_and_crlf() {
        let mut decoder = SseDecoder::new();
        let messages =
            decoder.feed("event: change\r\ndata: {\r\ndata: \"spaceId\":\"s\",\"seq\":1}\r\n\r\n");
        let SseMessage::Event { event, data } = &messages[0] else {
            panic!("expected event");
        };
        assert_eq!(event, "change");
        assert_eq!(data, "{\n\"spaceId\":\"s\",\"seq\":1}");
        assert_eq!(
            parse_sync_notification(event, data),
            Some(SyncNotification::Change {
                space_id: "s".to_owned(),
                seq: 1,
                reset_required: false,
            })
        );
    }

    #[test]
    fn reconnect_policy_backs_off_from_one_to_thirty_seconds_with_jitter() {
        let policy = SseReconnectPolicy::default();
        assert_eq!(policy.delay_with_jitter(0, 0.0), Duration::from_millis(750));
        assert_eq!(
            policy.delay_with_jitter(0, 1.0),
            Duration::from_millis(1_250)
        );
        assert_eq!(
            policy.delay_with_jitter(1, 0.5),
            Duration::from_millis(2_000)
        );
        assert_eq!(
            policy.delay_with_jitter(10, 1.0),
            Duration::from_millis(30_000)
        );
    }
}
