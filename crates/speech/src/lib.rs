//! Speech processing library used by the scoring service.
//!
//! Owns: audio decode/resample helpers, G2P, forced alignment and
//! goodness-of-pronunciation (GOP) math. Emits only phonemes from the canonical
//! inventory (`clearspeak_domain::Phoneme`).
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
