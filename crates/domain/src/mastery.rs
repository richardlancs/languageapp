//! Learner model state per skill (filled in by the engine from Phase 2).

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::SkillId;

/// The engine's current belief about one learner's mastery of one skill.
/// `p_mastery` and `stability` are the fields carried by the
/// `mastery.updated` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasteryState {
    /// Learner.
    pub user_id: Uuid,
    /// Skill.
    pub skill_id: SkillId,
    /// Probability the learner has mastered the skill, 0.0 to 1.0.
    pub p_mastery: f32,
    /// Uncertainty of `p_mastery` (for example a standard deviation), 0.0 to 1.0.
    pub uncertainty: f32,
    /// FSRS-style memory stability, in days.
    pub stability: f32,
    /// FSRS-style difficulty.
    pub difficulty: f32,
    /// Number of scored attempts that touched this skill.
    pub attempts: u32,
    /// Time of the most recent such attempt.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_practiced_at: Option<OffsetDateTime>,
    /// When the scheduler next wants this skill reviewed.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
}
