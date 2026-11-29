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

mod delete;
mod export;
mod repo;
mod schema;
mod worker;
pub mod zipw;

pub use clearspeak_domain::{
    DELETE_GRACE_DAYS, DsarJob, DsarKind, DsarStatus, EXPORT_LINK_TTL_HOURS,
};
pub use delete::ErasureReport;
pub use repo::{DsarConfig, DsarService};
pub use schema::Scope;
pub use worker::{
    CompletionSink, CorpusPurger, NoopCorpusPurger, NoopProviderEraser, NoopSink, ProviderEraser,
    RunReport,
};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// Archive format version written to `manifest.json`.
pub const EXPORT_FORMAT_VERSION: u32 = 1;
/// Lifetime of the presigned URL a download redirect hands out, seconds.
pub const DOWNLOAD_URL_TTL_SECS: u64 = 300;
/// A job that failed this many times is left `failed` for a person (and logged at error level).
pub const MAX_JOB_ATTEMPTS: i32 = 5;

/// Tables with learner data, exported in this order. Must cover every table with a
/// `user_id` column (`tests/live_schema.rs` checks the live schema after all
/// migrations), except those in [`EXPORT_EXEMPT`]. Tables that do not exist yet
/// (a branch not merged) are skipped and listed in the manifest as absent.
pub const EXPORT_TABLES: &[&str] = &[
    "users",
    "user_profiles",
    "consents",
    "oauth_identities",
    "sessions",
    "attempts",
    "attempt_results",
    "phone_results",
    "attempt_prosody",
    "coach_messages",
    "mastery_states",
    "skill_evidence",
    "mastery_daily",
    "lesson_progress",
    "attempt_free_speech",
    "conversations",
    "conversation_turns",
    "weekly_reports",
    "goals",
    "billing_customers",
    "subscriptions",
    "usage_daily",
    "billing_events",
    "analytics_events",
    "drill_packs",
    "offline_attempts",
    "devices",
    "reminder_prefs",
    "reminder_log",
    "dsar_jobs",
];

/// Learner tables deliberately not exported, with the reason (checked by the live-schema test).
pub const EXPORT_EXEMPT: &[(&str, &str)] = &[
    (
        "auth_sessions",
        "only SHA-256 hashes of session and CSRF tokens plus timestamps; credentials, not learner data",
    ),
    (
        "idempotency_keys",
        "24 h replay cache of responses that the attempts export already contains",
    ),
];

/// Deletion order (children first). `users` is last. `dsar_jobs` is not here: the
/// job rows are the erasure record and are scrubbed (user id removed) instead.
pub const DELETE_ORDER: &[&str] = &[
    "offline_attempts",
    "drill_packs",
    "reminder_log",
    "reminder_prefs",
    "devices",
    "conversation_turns",
    "conversations",
    "attempt_free_speech",
    "coach_messages",
    "attempt_prosody",
    "phone_results",
    "attempt_results",
    "skill_evidence",
    "lesson_progress",
    "mastery_daily",
    "mastery_states",
    "attempts",
    "sessions",
    "weekly_reports",
    "goals",
    "usage_daily",
    "subscriptions",
    "billing_customers",
    "auth_sessions",
    "oauth_identities",
    "idempotency_keys",
    "analytics_events",
    "consents",
    "user_profiles",
    "users",
];

/// Tables whose rows are kept but unlinked (`user_id` set to NULL) on erasure. `billing_events`
/// is the webhook replay-protection ledger (`provider_event_id` is its primary key); deleting
/// the rows would let a replayed provider event be applied again, and its `user_id` is an audit
/// pointer only. After anonymisation it holds an event id, a type and a timestamp: no personal data.
pub const ANONYMISE_TABLES: &[&str] = &["billing_events"];

/// Tables that hold a user's id only inside a JSON `payload` column (`payload->>'user_id'`).
pub const PAYLOAD_TABLES: &[&str] = &["event_outbox"];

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
    /// Tables of [`EXPORT_TABLES`] that do not exist in this deployment.
    #[serde(default)]
    pub absent_tables: Vec<String>,
    /// Column names left out of the archive because they are credentials.
    #[serde(default)]
    pub redacted_columns: Vec<String>,
}

/// DSAR failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DsarError {
    /// The job is not in a state that allows this.
    #[error("invalid job state: {0}")]
    InvalidState(String),
    /// The job or user does not exist (or is not the caller's).
    #[error("not found")]
    NotFound,
    /// Storage or database failure.
    #[error("dsar storage error: {0}")]
    Storage(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn users_is_deleted_last_and_every_deleted_table_is_exported_or_exempt() {
        assert_eq!(DELETE_ORDER.last(), Some(&"users"));
        for t in DELETE_ORDER {
            let exempt = EXPORT_EXEMPT.iter().any(|(e, _)| e == t);
            assert!(exempt || EXPORT_TABLES.contains(t), "{t} not exported");
        }
        for t in EXPORT_TABLES {
            assert!(
                *t == "dsar_jobs" || DELETE_ORDER.contains(t) || ANONYMISE_TABLES.contains(t),
                "{t} exported but never deleted"
            );
        }
    }

    #[test]
    fn no_duplicates() {
        for list in [EXPORT_TABLES, DELETE_ORDER] {
            let mut v = list.to_vec();
            v.sort_unstable();
            v.dedup();
            assert_eq!(v.len(), list.len());
        }
    }
}
