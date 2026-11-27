//! Scoring service for Clearspeak (gRPC server, `proto/scoring.proto`).
//!
//! Owns: the service that takes normalised 16 kHz mono audio plus target text and
//! returns a `clearspeak_domain::ScoringResult`. Built on `clearspeak-speech` and
//! `clearspeak-inference`.
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
