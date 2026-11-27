//! Learning engine for Clearspeak.
//!
//! Owns: the learner model (per-skill mastery with uncertainty), the FSRS-style
//! scheduler over skills, the exercise selector, and the feedback composer
//! (`compose_feedback`, `next_item`, `update_mastery` are the public entry points).
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
