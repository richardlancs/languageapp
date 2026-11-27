//! Event schemas and NATS JetStream plumbing.
//!
//! Owns: `attempt.scored`, `mastery.updated` and `session.completed` payloads,
//! publishers and consumers. Consumers must be idempotent (dedupe on ids).
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
