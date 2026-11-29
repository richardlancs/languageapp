//! Attempts: one recording of a learner saying one item.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// Attempt lifecycle: `created -> uploaded -> scoring -> scored | failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptStatus {
    /// Row exists, audio not yet received.
    Created,
    /// Audio stored and validated.
    Uploaded,
    /// Sent to the scoring service.
    Scoring,
    /// A `ScoringResult` was persisted. Terminal.
    Scored,
    /// Validation or scoring failed (see `failure_code`). Terminal.
    Failed,
}

impl AttemptStatus {
    /// True for `scored` and `failed`.
    pub const fn is_terminal(self) -> bool {
        matches!(self, AttemptStatus::Scored | AttemptStatus::Failed)
    }

    /// Whether the state machine allows moving from `self` to `next`.
    /// Re-entering the same state is not a transition (callers treat it as an
    /// idempotent retry).
    pub const fn can_transition_to(self, next: AttemptStatus) -> bool {
        use AttemptStatus::*;
        matches!(
            (self, next),
            (Created, Uploaded)
                | (Created, Failed)
                | (Uploaded, Scoring)
                | (Uploaded, Failed)
                | (Scoring, Scored)
                | (Scoring, Failed)
        )
    }
}

/// An attempt record (mirrors the `attempts` table).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    /// Attempt ID, also the idempotency key for scoring.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Item practiced.
    pub item_id: Uuid,
    /// Learning session, if the attempt was part of one.
    pub session_id: Option<Uuid>,
    /// Lifecycle state.
    pub status: AttemptStatus,
    /// Object-storage key prefix (`audio/{user_id}/{attempt_id}/`), once uploaded.
    pub audio_key: Option<String>,
    /// Scoring model version, once scored.
    pub model_version: Option<String>,
    /// Machine-readable failure code when `status == failed`
    /// (for example `audio_too_short`, `scoring_timeout`).
    pub failure_code: Option<String>,
    /// Creation time.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Last change.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// When the audio objects were deleted by retention or by the user.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub audio_deleted_at: Option<OffsetDateTime>,
}
