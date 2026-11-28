//! Weekly report and goals (P3-ENG-2). Every number is computed from stored
//! data; the LLM only writes `narrative`, and every number it mentions must
//! equal one in the report (grounding check in `clearspeak-reports`).

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{CoachSource, IntelligibilityPoint, SkillId};

/// Change of one skill over the week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillDelta {
    /// Skill.
    pub skill_id: SkillId,
    /// `p_mastery` at the start of the week (`None` = no evidence yet).
    pub p_start: Option<f32>,
    /// `p_mastery` at the end of the week.
    pub p_end: f32,
    /// Attempts with evidence on the skill this week.
    pub attempts: u32,
}

/// What a goal measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalKind {
    /// Practice minutes per week.
    PracticeMinutes,
    /// Active days per week.
    ActiveDays,
    /// Reach a mastery level on one skill.
    SkillMastery,
    /// Reach a weekly mean intelligibility.
    Intelligibility,
}

/// A weekly goal and its progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyGoal {
    /// Kind.
    pub kind: GoalKind,
    /// Skill, for `skill_mastery`.
    pub skill_id: Option<SkillId>,
    /// Target (minutes, days, `p_mastery` 0..1, or score 0..100).
    pub target: f32,
    /// Progress in the same unit.
    pub progress: f32,
    /// True once `progress >= target`.
    pub met: bool,
}

/// One learner's report for one ISO week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyReport {
    /// Learner.
    pub user_id: Uuid,
    /// ISO week, for example `2026-W48`.
    pub week: String,
    /// Monday 00:00 in the learner's time zone.
    #[serde(with = "time::serde::rfc3339")]
    pub week_start: OffsetDateTime,
    /// Practice time, minutes (rounded down).
    pub practice_minutes: u32,
    /// Scored attempts (read and free speech).
    pub attempts: u32,
    /// Completed sessions.
    pub sessions: u32,
    /// Ended conversations.
    pub conversations: u32,
    /// Days with at least one scored attempt.
    pub active_days: u8,
    /// Streak at the end of the week.
    pub streak_days: u32,
    /// Skills that improved most, largest gain first (at most 3).
    pub improved: Vec<SkillDelta>,
    /// Skills to focus on next week, highest priority first (at most 3).
    pub focus_next: Vec<SkillId>,
    /// Daily intelligibility points this week.
    pub intelligibility: Vec<IntelligibilityPoint>,
    /// Change of the weekly mean intelligibility versus last week, points.
    pub intelligibility_change: Option<i16>,
    /// This week's goal and how it went.
    pub goal: Option<WeeklyGoal>,
    /// Suggested goal for next week (progress 0).
    pub next_goal: Option<WeeklyGoal>,
    /// LLM or template write-up in the UI language.
    pub narrative: String,
    /// Where `narrative` came from.
    pub narrative_source: CoachSource,
    /// When it was generated.
    #[serde(with = "time::serde::rfc3339")]
    pub generated_at: OffsetDateTime,
}
