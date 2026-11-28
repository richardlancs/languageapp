//! P2-ENG-1 learner model: per (user, skill) Beta-Bernoulli estimate with
//! L1 priors and recency decay. Placeholder bodies on `phase2/foundation`.

use clearspeak_domain::{
    EvidenceSource, Item, LearnerState, MasteryState, ScoringResult, SkillEvidence, SkillId,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::skills::SkillTable;

/// Learner-model tunables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LearnerModelConfig {
    /// Pseudo-observations in the prior (alpha + beta at start).
    pub prior_strength: f32,
    /// Evidence half-life in days (recency decay).
    pub half_life_days: f32,
    /// Phone verdicts below this confidence give no evidence.
    pub min_confidence: f32,
    /// Weight of practice evidence.
    pub practice_weight: f32,
    /// Weight of placement evidence.
    pub placement_weight: f32,
    /// Weight of perception evidence.
    pub perception_weight: f32,
}

impl Default for LearnerModelConfig {
    fn default() -> Self {
        Self {
            prior_strength: 4.0,
            half_life_days: 30.0,
            min_confidence: crate::MIN_CONFIDENCE,
            practice_weight: 1.0,
            placement_weight: 1.0,
            perception_weight: 0.5,
        }
    }
}

/// Evidence per skill from one scored attempt. Placeholder: none.
pub fn extract_evidence(
    _item: &Item,
    _result: &ScoringResult,
    _source: EvidenceSource,
    _observed_at: OffsetDateTime,
    _config: &LearnerModelConfig,
) -> Vec<SkillEvidence> {
    Vec::new()
}

/// State of a skill with no evidence yet, from the L1 prior.
pub fn initial_mastery(
    user_id: Uuid,
    skill_id: &SkillId,
    l1: Option<&str>,
    skills: &SkillTable,
    config: &LearnerModelConfig,
) -> MasteryState {
    let p = skills.prior(skill_id, l1);
    MasteryState {
        user_id,
        skill_id: skill_id.clone(),
        p_mastery: p,
        uncertainty: 0.5,
        stability: 0.0,
        difficulty: 0.0,
        attempts: 0,
        last_practiced_at: None,
        due_at: None,
        alpha: p * config.prior_strength,
        beta: (1.0 - p) * config.prior_strength,
        reps: 0,
        lapses: 0,
        trend: None,
    }
}

/// Fold one piece of evidence into a skill's state. Deterministic.
/// Placeholder: counts the attempt only.
pub fn update_mastery(
    prev: &MasteryState,
    evidence: &SkillEvidence,
    _config: &LearnerModelConfig,
) -> MasteryState {
    let mut next = prev.clone();
    next.attempts = next.attempts.saturating_add(1);
    next.last_practiced_at = Some(evidence.observed_at);
    next
}

/// Fold evidence into the learner. Returns the new state of every skill
/// touched (one entry per evidence, in order). The caller dedupes on attempt ID.
pub fn apply_evidence(
    state: &mut LearnerState,
    evidence: &[SkillEvidence],
    skills: &SkillTable,
    config: &LearnerModelConfig,
) -> Vec<MasteryState> {
    let mut changed = Vec::with_capacity(evidence.len());
    for ev in evidence {
        let prev = match state.skills.get(&ev.skill_id) {
            Some(m) => m.clone(),
            None => initial_mastery(
                state.user_id,
                &ev.skill_id,
                state.l1.as_deref(),
                skills,
                config,
            ),
        };
        let next = update_mastery(&prev, ev, config);
        state.skills.insert(ev.skill_id.clone(), next.clone());
        changed.push(next);
    }
    changed
}

/// Predicted probability of success on an item. Placeholder: `p_mastery`.
pub fn predict_success(state: &MasteryState, _item: &Item) -> f32 {
    state.p_mastery
}
