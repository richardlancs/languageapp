//! HTTP and WebSocket edge of Clearspeak (axum on tokio).
//!
//! Owns: route wiring for `openapi/openapi.yaml` (the source of truth), auth
//! middleware, request validation, rate limits, the RFC 9457 `ApiError` mapping,
//! and the `/v1/ws` hub (messages in `openapi/ws-messages.schema.json`).
//! Handlers hold no business logic: they call `clearspeak-core` and `clearspeak-engine`.
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
