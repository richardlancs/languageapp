//! Core business logic for Clearspeak.
//!
//! Owns: users, profiles, consents, the item catalogue, the attempt lifecycle
//! (`created -> uploaded -> scoring -> scored | failed`), and billing (Phase 3).
//! Persists through `clearspeak-store` and publishes through `clearspeak-events`.
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
