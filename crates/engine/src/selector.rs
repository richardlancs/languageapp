//! P2-ENG-3 exercise selector and session planning. Placeholder bodies on
//! `phase2/foundation` (serve unserved items in bank order).

use clearspeak_domain::{
    ChoiceReason, Item, ItemChoice, LearnerState, SessionKind, SessionPlan, SessionStatus,
    SessionStep, SessionSummary,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::EngineConfig;
use crate::bank::ItemBank;
use crate::skills::SkillTable;

/// Selector tunables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectorConfig {
    /// Lower bound of the target success rate.
    pub success_low: f32,
    /// Upper bound of the target success rate.
    pub success_high: f32,
    /// Most items in a row on the same skill.
    pub max_same_skill_run: u8,
    /// New items per review item (interleaving).
    pub new_per_review: u8,
    /// Default session time budget, seconds.
    pub time_budget_s: u32,
    /// Default number of items per session.
    pub target_items: u16,
    /// Most focus skills per session.
    pub max_focus_skills: u8,
}

impl Default for SelectorConfig {
    fn default() -> Self {
        Self {
            success_low: 0.70,
            success_high: 0.85,
            max_same_skill_run: 3,
            new_per_review: 3,
            time_budget_s: 600,
            target_items: 20,
            max_focus_skills: 3,
        }
    }
}

/// Plan a new session. Placeholder: default budget, no focus or review skills.
pub fn plan_session(
    state: &LearnerState,
    kind: SessionKind,
    session_id: Uuid,
    now: OffsetDateTime,
    _skills: &SkillTable,
    config: &EngineConfig,
) -> SessionPlan {
    SessionPlan {
        session_id,
        user_id: state.user_id,
        kind,
        status: SessionStatus::Active,
        time_budget_s: config.selector.time_budget_s,
        target_items: config.selector.target_items,
        focus_skills: Vec::new(),
        review_skills: Vec::new(),
        steps: Vec::new(),
        started_at: now,
        ended_at: None,
    }
}

/// Pick the next item, or `None` when the session should end. Does not record
/// the pick (call [`record_served`]). Never returns an item already served in
/// this session unless the reason is `Retry`.
pub fn next_item(
    _state: &LearnerState,
    session: &SessionPlan,
    bank: &ItemBank,
    _skills: &SkillTable,
    _config: &EngineConfig,
    _ui_lang: &str,
) -> Option<ItemChoice> {
    if session.status != SessionStatus::Active
        || session.steps.len() >= usize::from(session.target_items)
    {
        return None;
    }
    bank.items()
        .iter()
        .filter(|item| session.steps.iter().all(|s| s.item_id != item.id))
        .find_map(|item| choice_for(item, ChoiceReason::Explore, "Practice this item."))
}

/// Record that a choice was served.
pub fn record_served(session: &mut SessionPlan, choice: &ItemChoice, now: OffsetDateTime) {
    session.steps.push(SessionStep {
        item_id: choice.item_id,
        skill_id: choice.skill_id.clone(),
        reason: choice.reason,
        served_at: now,
        attempt_id: None,
        overall_0_100: None,
        skipped: false,
    });
}

/// Attach a scored attempt to the latest pending step for `item_id`.
/// Returns false if there is none (for example already recorded).
pub fn record_result(
    session: &mut SessionPlan,
    item_id: Uuid,
    attempt_id: Uuid,
    overall_0_100: u8,
) -> bool {
    match session
        .steps
        .iter_mut()
        .rev()
        .find(|s| s.item_id == item_id && s.attempt_id.is_none() && !s.skipped)
    {
        Some(step) => {
            step.attempt_id = Some(attempt_id);
            step.overall_0_100 = Some(overall_0_100);
            true
        }
        None => false,
    }
}

/// Mark the latest pending step skipped. Returns false if there is none.
pub fn record_skip(session: &mut SessionPlan) -> bool {
    match session.steps.last_mut() {
        Some(step) if step.attempt_id.is_none() && !step.skipped => {
            step.skipped = true;
            true
        }
        _ => false,
    }
}

/// True when the session is over (ended, item target reached, or time budget used).
pub fn is_finished(session: &SessionPlan, now: OffsetDateTime) -> bool {
    let answered = session
        .steps
        .iter()
        .filter(|s| s.attempt_id.is_some() || s.skipped)
        .count();
    session.status != SessionStatus::Active
        || answered >= usize::from(session.target_items)
        || (now - session.started_at).whole_seconds() >= i64::from(session.time_budget_s)
}

/// End-of-session summary. Placeholder: counts and duration only.
pub fn summarize(
    session: &SessionPlan,
    _before: &LearnerState,
    _after: &LearnerState,
    now: OffsetDateTime,
) -> SessionSummary {
    let end = session.ended_at.unwrap_or(now);
    let completed = session
        .steps
        .iter()
        .filter(|s| s.attempt_id.is_some())
        .count();
    SessionSummary {
        session_id: session.session_id,
        kind: session.kind,
        items_completed: u32::try_from(completed).unwrap_or(u32::MAX),
        duration_s: u32::try_from((end - session.started_at).whole_seconds().max(0))
            .unwrap_or(u32::MAX),
        average_overall_0_100: None,
        skills_practised: Vec::new(),
        mastery_changes: Vec::new(),
    }
}

/// An `ItemChoice` for an item, targeting its primary (else first) skill.
pub(crate) fn choice_for(item: &Item, reason: ChoiceReason, why: &str) -> Option<ItemChoice> {
    let skill_id = item
        .primary_skill
        .clone()
        .or_else(|| item.skills.first().cloned())?;
    Some(ItemChoice {
        item_id: item.id,
        content_id: item.content_id.clone(),
        skill_id,
        reason,
        why: why.to_owned(),
        expected_success: 0.5,
        gain: 0.0,
    })
}
