//! Learning sessions (P2-ENG-3, P2-BE-1): the engine's plan and the selector's picks.
//!
//! A [`SessionPlan`] is stored in `sessions.plan` (jsonb) and passed back to
//! the engine on every `next_item` call. It is the only session state the
//! engine sees.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{LessonOutcome, LessonPlan, SkillId, StreakChange};

/// Kind of learning session. Matches `sessions.kind` and `SessionKind` in OpenAPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// Guided practice chosen by the engine (new skills and reviews mixed).
    Practice,
    /// Reviews only (skills due by the scheduler).
    Review,
    /// The placement diagnostic (P2-ENG-4). Its session ID is the placement ID.
    Placement,
}

impl SessionKind {
    /// Value stored in `sessions.kind`.
    pub const fn as_str(self) -> &'static str {
        match self {
            SessionKind::Practice => "practice",
            SessionKind::Review => "review",
            SessionKind::Placement => "placement",
        }
    }
}

/// Lifecycle of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// Items are still being served.
    Active,
    /// Ended normally (`POST .../end` or budget reached).
    Completed,
    /// Replaced by a newer session before it ended.
    Abandoned,
}

/// Why the selector picked an item (for an icon or label; the sentence is [`ItemChoice::why`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChoiceReason {
    /// A focus skill of this session (low mastery, high priority).
    Focus,
    /// The scheduler says the skill is due for review.
    Review,
    /// Next step in the skill's progression (perception, word, minimal pair, phrase, sentence).
    Progression,
    /// Retry of the previous item after a poor attempt.
    Retry,
    /// Placement diagnostic probe.
    Placement,
    /// Exploring a skill with little evidence.
    Explore,
}

/// The selector's pick for the next exercise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemChoice {
    /// Item to practice.
    pub item_id: Uuid,
    /// Its content-bank ID.
    pub content_id: String,
    /// The skill this pick targets.
    pub skill_id: SkillId,
    /// Machine-readable reason.
    pub reason: ChoiceReason,
    /// One short learner-facing sentence in the UI language, for example
    /// "Review: your TH sound is due today."
    pub why: String,
    /// Predicted probability the learner succeeds, 0.0 to 1.0.
    pub expected_success: f32,
    /// Expected learning gain used for ranking (unitless, at least 0).
    pub gain: f32,
}

/// One served item in a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStep {
    /// Item served.
    pub item_id: Uuid,
    /// Skill targeted.
    pub skill_id: SkillId,
    /// Why it was served.
    pub reason: ChoiceReason,
    /// When it was served.
    #[serde(with = "time::serde::rfc3339")]
    pub served_at: OffsetDateTime,
    /// The scored attempt for it, once there is one.
    pub attempt_id: Option<Uuid>,
    /// That attempt's overall score.
    pub overall_0_100: Option<u8>,
    /// True if the learner skipped it.
    #[serde(default)]
    pub skipped: bool,
}

/// The engine's plan for a session, plus the steps served so far.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionPlan {
    /// Session ID (`sessions.id`).
    pub session_id: Uuid,
    /// Learner.
    pub user_id: Uuid,
    /// Kind.
    pub kind: SessionKind,
    /// Lifecycle.
    pub status: SessionStatus,
    /// Time budget in seconds (default 600).
    pub time_budget_s: u32,
    /// Soft target for the number of answered items.
    pub target_items: u16,
    /// Skills this session concentrates on (at most 3).
    pub focus_skills: Vec<SkillId>,
    /// Skills due for review when the plan was made.
    pub review_skills: Vec<SkillId>,
    /// Items served so far, in order.
    pub steps: Vec<SessionStep>,
    /// Start time.
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    /// End time, once ended.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    /// Set when the session plays a course lesson (API 1.4): `next` serves its queue in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson: Option<LessonPlan>,
}

/// Change in one skill's mastery over a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasteryChange {
    /// Skill.
    pub skill_id: SkillId,
    /// `p_mastery` at session start.
    pub p_before: f32,
    /// `p_mastery` at session end.
    pub p_after: f32,
}

/// End-of-session summary (API `SessionSummary`, event `session.completed`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    /// Session.
    pub session_id: Uuid,
    /// Kind.
    pub kind: SessionKind,
    /// Items with a scored attempt.
    pub items_completed: u32,
    /// Wall time from start to end, in seconds.
    pub duration_s: u32,
    /// Mean overall score of the scored attempts.
    pub average_overall_0_100: Option<u8>,
    /// Distinct skills practiced.
    #[serde(alias = "skills_practised")]
    pub skills_practiced: Vec<SkillId>,
    /// Mastery changes, largest first.
    pub mastery_changes: Vec<MasteryChange>,
    /// How the lesson ended, for lesson sessions (API 1.4).
    #[serde(default)]
    pub lesson: Option<LessonOutcome>,
    /// Streak before and after the session's attempts (API 1.4; `None` in older summaries).
    #[serde(default)]
    pub streak: Option<StreakChange>,
}
