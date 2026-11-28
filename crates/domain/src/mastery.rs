//! Learner model state per skill (filled in by the engine from Phase 2).

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{SkillId, Trend};

/// The engine's current belief about one learner's mastery of one skill.
/// `p_mastery` and `stability` are the fields carried by the
/// `mastery.updated` event. Fields added in Phase 2 default when absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasteryState {
    /// Learner.
    pub user_id: Uuid,
    /// Skill.
    pub skill_id: SkillId,
    /// Probability the learner has mastered the skill, 0.0 to 1.0.
    pub p_mastery: f32,
    /// Uncertainty of `p_mastery` (standard deviation of the Beta posterior), 0.0 to 1.0.
    pub uncertainty: f32,
    /// FSRS memory stability, in days. `0.0` means never scheduled.
    pub stability: f32,
    /// FSRS difficulty (1 to 10). `0.0` means never scheduled.
    pub difficulty: f32,
    /// Number of scored attempts that touched this skill.
    pub attempts: u32,
    /// Time of the most recent such attempt.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_practiced_at: Option<OffsetDateTime>,
    /// When the scheduler next wants this skill reviewed.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
    /// Beta posterior pseudo-count of successes (P2-ENG-1). `0.0` in rows written before Phase 2.
    #[serde(default)]
    pub alpha: f32,
    /// Beta posterior pseudo-count of failures (P2-ENG-1). `0.0` in rows written before Phase 2.
    #[serde(default)]
    pub beta: f32,
    /// FSRS review count.
    #[serde(default)]
    pub reps: u32,
    /// FSRS lapses (reviews rated Again).
    #[serde(default)]
    pub lapses: u32,
    /// Seven-day trend, when there is enough evidence.
    #[serde(default)]
    pub trend: Option<Trend>,
}
