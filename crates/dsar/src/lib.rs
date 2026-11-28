//! Data-subject requests (P3-SEC-1).
//!
//! Export: a worker collects every row about the learner from
//! [`EXPORT_TABLES`] plus their audio objects into a zip
//! (`dsar/<user_id>/<job_id>.zip` in the audio bucket), described by an
//! [`ExportManifest`], and serves it by a presigned link for
//! `EXPORT_LINK_TTL_HOURS`. Delete: after `DELETE_GRACE_DAYS` (cancellable) the
//! worker deletes audio objects, then rows in [`DELETE_ORDER`], keeps only the
//! legally required minimum (consent evidence pseudonymised, billing records
//! the provider must keep), and publishes `dsar.completed` so every consumer
//! purges derived data. Implemented by `phase3/security`.

#![forbid(unsafe_code)]

pub use clearspeak_domain::{
    DELETE_GRACE_DAYS, DsarJob, DsarKind, DsarStatus, EXPORT_LINK_TTL_HOURS,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// Tables with learner data, exported in this order. Must cover every table
/// with a `user_id` (a test in `phase3/security` checks the live schema).
pub const EXPORT_TABLES: &[&str] = &[
    "users",
    "user_profiles",
    "consents",
    "sessions",
    "attempts",
    "attempt_results",
    "phone_results",
    "attempt_prosody",
    "coach_messages",
    "mastery_states",
    "skill_evidence",
    "mastery_daily",
    "attempt_free_speech",
    "conversations",
    "conversation_turns",
    "weekly_reports",
    "goals",
    "subscriptions",
    "usage_daily",
    "dsar_jobs",
];

/// Deletion order (children first). `users` is soft-deleted then purged.
pub const DELETE_ORDER: &[&str] = &[
    "conversation_turns",
    "conversations",
    "attempt_free_speech",
    "coach_messages",
    "attempt_prosody",
    "phone_results",
    "attempt_results",
    "skill_evidence",
    "mastery_daily",
    "mastery_states",
    "attempts",
    "sessions",
    "weekly_reports",
    "goals",
    "usage_daily",
    "auth_sessions",
    "oauth_identities",
    "idempotency_keys",
    "analytics_events",
    "user_profiles",
    "users",
];

/// One table's part of an export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableExport {
    /// Table.
    pub table: String,
    /// Rows as JSON objects (secrets such as password hashes removed).
    pub rows: Vec<serde_json::Value>,
}

/// `manifest.json` at the root of an export archive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportManifest {
    /// Job.
    pub job_id: Uuid,
    /// Learner.
    pub user_id: Uuid,
    /// Generated at.
    #[serde(with = "time::serde::rfc3339")]
    pub generated_at: OffsetDateTime,
    /// Export format version.
    pub format_version: u32,
    /// Row counts per table.
    pub tables: Vec<(String, u64)>,
    /// Audio files in the archive (`audio/<attempt_id>.wav`).
    pub audio_files: Vec<String>,
}

/// DSAR failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DsarError {
    /// The job is not in a state that allows this.
    #[error("invalid job state: {0}")]
    InvalidState(String),
    /// Storage or database failure.
    #[error("dsar storage error: {0}")]
    Storage(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn users_is_deleted_last_and_every_deleted_table_with_data_is_exported() {
        assert_eq!(DELETE_ORDER.last(), Some(&"users"));
        for t in DELETE_ORDER {
            let infra = matches!(
                *t,
                "auth_sessions" | "oauth_identities" | "idempotency_keys" | "analytics_events"
            );
            assert!(infra || EXPORT_TABLES.contains(t), "{t} not exported");
        }
    }
}
