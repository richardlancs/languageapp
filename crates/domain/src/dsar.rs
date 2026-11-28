//! Data-subject requests (P3-SEC-1): export my data, delete my account.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// Days between a deletion request and the hard delete (cancellable meanwhile).
pub const DELETE_GRACE_DAYS: u32 = 7;
/// Lifetime of an export download link, hours.
pub const EXPORT_LINK_TTL_HOURS: u32 = 24;

/// Request kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DsarKind {
    /// Export everything we hold about the learner (JSON + audio, zipped).
    Export,
    /// Erase the account and its data.
    Delete,
}

/// Job lifecycle: `queued -> running -> ready (export) | completed (delete)`;
/// a delete waits in `scheduled` for the grace period first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DsarStatus {
    /// Delete requested, waiting for the grace period to pass.
    Scheduled,
    /// Waiting for a worker.
    Queued,
    /// Being processed.
    Running,
    /// Export archive ready to download.
    Ready,
    /// Done (delete), or the export link expired.
    Completed,
    /// Cancelled by the learner during the grace period.
    Cancelled,
    /// Failed; retried by the worker, then raised to on-call.
    Failed,
}

/// One data-subject request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsarJob {
    /// ID.
    pub id: Uuid,
    /// Learner.
    pub user_id: Uuid,
    /// Kind.
    pub kind: DsarKind,
    /// Status.
    pub status: DsarStatus,
    /// Requested at.
    #[serde(with = "time::serde::rfc3339")]
    pub requested_at: OffsetDateTime,
    /// Delete: when the hard delete runs.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub scheduled_for: Option<OffsetDateTime>,
    /// Finished at.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub completed_at: Option<OffsetDateTime>,
    /// Export: when the download link stops working.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    /// Export: archive size, bytes.
    pub size_bytes: Option<u64>,
}
