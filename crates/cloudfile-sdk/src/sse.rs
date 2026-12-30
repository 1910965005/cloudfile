//! Server-sent events client for `/api/v1/sync/events`.
//!
//! K2b implements event parsing, heartbeat handling, exponential reconnect
//! backoff with jitter, error classification and cancellation.
