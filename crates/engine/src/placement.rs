//! P2-ENG-4 placement diagnostic. Placeholder bodies on `phase2/foundation`
//! (probe items in bank order until `max_items`).

use clearspeak_domain::{
    ChoiceReason, EvidenceSource, Item, LearnerState, PlacementAnswer, PlacementNext,
    PlacementResult, PlacementState, ScoringResult,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::EngineConfig;
use crate::bank::ItemBank;
use crate::learner;
use crate::progress;
use crate::selector::choice_for;
use crate::skills::SkillTable;

/// Placement tunables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlacementConfig {
    /// Never stop before this many answers.
    pub min_items: u8,
    /// Always stop at this many answers.
    pub max_items: u8,
    /// Target duration, seconds.
    pub max_duration_s: u32,
    /// Stop early when every probed skill's uncertainty is below this.
    pub target_uncertainty: f32,
    /// Number of skills probed.
    pub probe_skills: u8,
    /// Focus skills reported at the end.
    pub focus_count: u8,
}

impl Default for PlacementConfig {
    fn default() -> Self {
        Self {
            min_items: 12,
            max_items: 20,
            max_duration_s: 180,
            target_uncertainty: 0.15,
            probe_skills: 8,
            focus_count: 3,
        }
    }
}

/// Start a placement for a fresh learner.
pub fn placement_start(
    learner: LearnerState,
    placement_id: Uuid,
    now: OffsetDateTime,
    _skills: &SkillTable,
    config: &EngineConfig,
) -> PlacementState {
    PlacementState {
        placement_id,
        learner,
        probe_skills: Vec::new(),
        served: Vec::new(),
        answers: Vec::new(),
        min_items: config.placement.min_items,
        max_items: config.placement.max_items,
        started_at: now,
    }
}

/// Next probe, or the result. Re-serves a served but unanswered item, so it is
/// safe to call repeatedly. Records newly served items in `state.served`.
pub fn placement_next(
    state: &mut PlacementState,
    bank: &ItemBank,
    skills: &SkillTable,
    config: &EngineConfig,
    _ui_lang: &str,
) -> PlacementNext {
    if state.answers.len() >= usize::from(state.max_items) {
        return PlacementNext::Done {
            result: placement_finish(state, skills, config),
        };
    }
    let pending = state
        .served
        .iter()
        .copied()
        .find(|id| state.answers.iter().all(|a| a.item_id != *id));
    let item = match pending {
        Some(id) => bank.get(id),
        None => bank.items().iter().find(|i| !state.served.contains(&i.id)),
    };
    match item.and_then(|i| {
        choice_for(
            i,
            ChoiceReason::Placement,
            "This helps us find your focus sounds.",
        )
    }) {
        Some(choice) => {
            if !state.served.contains(&choice.item_id) {
                state.served.push(choice.item_id);
            }
            PlacementNext::Item { choice }
        }
        None => PlacementNext::Done {
            result: placement_finish(state, skills, config),
        },
    }
}

/// Fold a scored placement attempt in. Idempotent on `result.attempt_id`
/// (returns false for a repeat).
pub fn placement_answer(
    state: &mut PlacementState,
    item: &Item,
    result: &ScoringResult,
    now: OffsetDateTime,
    skills: &SkillTable,
    config: &EngineConfig,
) -> bool {
    if state
        .answers
        .iter()
        .any(|a| a.attempt_id == result.attempt_id)
    {
        return false;
    }
    state.answers.push(PlacementAnswer {
        item_id: item.id,
        attempt_id: result.attempt_id,
        skills: item.skills.clone(),
        overall_0_100: result.overall_0_100,
        answered_at: now,
    });
    let evidence = learner::extract_evidence(
        item,
        result,
        EvidenceSource::Placement,
        now,
        &config.learner,
    );
    learner::apply_evidence(&mut state.learner, &evidence, skills, &config.learner);
    true
}

/// The result of the placement so far.
pub fn placement_finish(
    state: &PlacementState,
    skills: &SkillTable,
    config: &EngineConfig,
) -> PlacementResult {
    PlacementResult {
        focus_skills: progress::focus_skills(
            &state.learner,
            skills,
            usize::from(config.placement.focus_count),
        ),
        level_estimate: state.learner.level,
        items_answered: u8::try_from(state.answers.len()).unwrap_or(u8::MAX),
        converged: false,
    }
}
