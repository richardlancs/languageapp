//! Seed loader (P1-CON-1, P1-CON-2): reads `content/bank/*.jsonl` and the reference-audio manifest from
//! `ml/tts/out/manifest.json`, upserts them into Postgres (`items`, `item_audio`) and optionally uploads the
//! audio to S3.
//!
//! The loader is idempotent: rows that already match are left untouched (no `updated_at` bump).

#![forbid(unsafe_code)]

pub mod bank;
pub mod db;
pub mod s3;
