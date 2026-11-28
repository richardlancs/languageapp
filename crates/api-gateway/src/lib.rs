//! HTTP and WebSocket edge of Clearspeak (axum on tokio).
//!
//! Owns: route wiring for `openapi/openapi.yaml` (the source of truth), the
//! session/CSRF extractor ([`auth`]), the RFC 9457 problem+json mapping
//! ([`problem`]), request IDs and tracing, the `/v1/ws` hub ([`ws`]), and thin
//! adapters from other teams' crates to the `clearspeak-core` ports
//! ([`adapters`]). Handlers hold no business logic: they parse, call
//! `clearspeak_core::Core`, and render.

#![forbid(unsafe_code)]

pub mod adapters;
pub mod app;
pub mod auth;
pub mod config;
pub mod problem;
pub mod routes;
pub mod ws;

pub use app::{AppState, build_router};
pub use config::GatewayConfig;
