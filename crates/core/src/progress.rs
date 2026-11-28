//! Progress stubs (`x-stub: true` until Phase 2). Only attempt counts are real.

use clearspeak_store::repo;
use serde::Serialize;
use uuid::Uuid;

use crate::Core;
use crate::error::CoreResult;

/// `ProgressSummary`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgressSummary {
    /// All attempts.
    pub attempts_total: i64,
    /// Attempts in the last 7 days.
    pub attempts_last_7_days: i64,
    /// Placeholder.
    pub average_overall_0_100: Option<u8>,
    /// Placeholder.
    pub streak_days: u32,
    /// Placeholder.
    pub focus_skills: Vec<String>,
    /// Always true for now.
    pub is_stub: bool,
    /// Streak details (placeholder until the Phase 2 backend lands).
    pub streak: Streak,
    /// Practice minutes in the last 7 days (placeholder).
    pub minutes_last_7_days: u32,
    /// Skills due for review (placeholder).
    pub due_reviews: u32,
    /// Whether the placement diagnostic is done (placeholder).
    pub placement_done: bool,
    /// The learner's unfinished session, if any (placeholder).
    pub active_session_id: Option<Uuid>,
}

/// `Streak`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Streak {
    /// Consecutive practice days.
    pub current_days: u32,
    /// Longest streak.
    pub best_days: u32,
    /// Practised today.
    pub practised_today: bool,
    /// Time zone used to cut days.
    pub timezone: String,
}

/// `SkillProgressList`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillProgressList {
    /// Empty until Phase 2.
    pub skills: Vec<serde_json::Value>,
    /// Always true for now.
    pub is_stub: bool,
}

impl Core {
    /// Headline numbers.
    pub async fn progress_summary(&self, user_id: Uuid) -> CoreResult<ProgressSummary> {
        let (total, week) = repo::attempts::counts_for_user(&self.pool, user_id).await?;
        Ok(ProgressSummary {
            attempts_total: total,
            attempts_last_7_days: week,
            average_overall_0_100: None,
            streak_days: 0,
            focus_skills: Vec::new(),
            is_stub: true,
            streak: Streak {
                current_days: 0,
                best_days: 0,
                practised_today: false,
                timezone: "UTC".into(),
            },
            minutes_last_7_days: 0,
            due_reviews: 0,
            placement_done: false,
            active_session_id: None,
        })
    }

    /// Per-skill mastery.
    pub async fn progress_skills(&self, _user_id: Uuid) -> CoreResult<SkillProgressList> {
        Ok(SkillProgressList {
            skills: Vec::new(),
            is_stub: true,
        })
    }
}
