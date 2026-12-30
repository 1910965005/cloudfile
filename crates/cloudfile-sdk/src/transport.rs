//! HTTP transport, retry/cancellation and TLS root-provider boundary.
//!
//! K2a implements the hyper HTTP/1 + rustls native-roots transport with a
//! `TlsRootsProvider` injection point for future platforms.
