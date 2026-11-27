//! LLM client for the coach and conversation partner (Phase 2+).
//!
//! Owns: the hosted-LLM client, prompt templates and output guardrails. Only
//! scores, words, L1 and level are ever sent: no raw audio, names or email.
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
