//! Postgres persistence for Clearspeak.
//!
//! Owns: sqlx repositories and the schema migrations in `crates/store/migrations`
//! (applied with `sqlx migrate run --source crates/store/migrations`).
//! The ER diagram lives in `docs/03-database-schema.md`.
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
