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
