//! P2-ENG-4 placement diagnostic: an adaptive 12 to 20 item test over the
//! highest-priority skills for the learner's L1.
//!
//! * [`placement_start`] picks `probe_skills` skills by
//!   [`SkillTable::priority`] (ties: functional load, then skill ID) and seeds
//!   them with the L1 prior.
//! * [`placement_next`] serves the unserved item with the largest expected
//!   information: for each skill it exercises, `priority × (Var now − E[Var
//!   after one observation])` of the Beta posterior; probe skills already done
//!   weigh [`DONE_PROBE_WEIGHT`], non-probe skills [`NON_PROBE_WEIGHT`]. At most [`MAX_SAME_TARGET`] probes in a row share
//!   a target skill.
//! * It stops at `max_items` answers, or from `min_items` on once it has
//!   converged: every probe skill that the bank can test has posterior SD below
//!   `target_uncertainty` or at least [`MIN_PROBE_OBS`] answers. (With one
//!   evidence per skill per attempt, an SD of 0.16 needs about five answers per
//!   skill, more than a 3-minute test can give six skills; the simulation in
//!   `tests/simulation.rs` shows that estimates after three move little.)

use std::collections::BTreeSet;

use clearspeak_domain::{
    CefrLevel, ChoiceReason, EvidenceSource, Item, ItemKind, LearnerState, PlacementAnswer,
    PlacementNext, PlacementResult, PlacementState, ScoringResult, SkillId,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::EngineConfig;
use crate::bank::ItemBank;
use crate::learner;
use crate::progress;
use crate::selector::{choice_for, why_text};
use crate::skills::SkillTable;

/// Information weight of skills outside the probe set.
pub const NON_PROBE_WEIGHT: f32 = 0.1;
/// Information weight of probe skills that are already done.
pub const DONE_PROBE_WEIGHT: f32 = 0.3;
/// Most probes in a row with the same target skill.
pub const MAX_SAME_TARGET: usize = 2;
/// Answers per probe skill after which it counts as converged.
pub const MIN_PROBE_OBS: usize = 3;
/// Noun/verb stress pairs ("compound (noun) / compound (verb)") are the hardest items for an
/// intermediate learner; their information is scaled by this until [`STRESS_PAIR_AFTER`] answers.
pub const STRESS_PAIR_EARLY_WEIGHT: f32 = 0.02;
/// Answers after which noun/verb stress pairs compete at full weight.
pub const STRESS_PAIR_AFTER: usize = 8;
/// Expected evidence weight of one placement observation (typical confidence).
const EXPECTED_WEIGHT: f32 = 0.9;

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
            target_uncertainty: 0.16,
            probe_skills: 5,
            focus_count: 3,
        }
    }
}

/// The probe skills for an L1: highest priority first.
pub fn probe_skills_for(l1: Option<&str>, skills: &SkillTable, n: usize) -> Vec<SkillId> {
    let mut all: Vec<(f32, u8, &SkillId)> = skills
        .iter()
        .map(|s| (skills.priority(&s.id, l1), s.functional_load, &s.id))
        .filter(|(p, _, _)| *p > 0.0)
        .collect();
    all.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(b.2))
    });
    all.into_iter()
        .take(n)
        .map(|(_, _, id)| id.clone())
        .collect()
}

/// Start a placement for a fresh learner.
pub fn placement_start(
    mut learner: LearnerState,
    placement_id: Uuid,
    now: OffsetDateTime,
    skills: &SkillTable,
    config: &EngineConfig,
) -> PlacementState {
    let probe_skills = probe_skills_for(
        learner.l1.as_deref(),
        skills,
        usize::from(config.placement.probe_skills),
    );
    for s in &probe_skills {
        if !learner.skills.contains_key(s) {
            let m = learner::initial_mastery(
                learner.user_id,
                s,
                learner.l1.as_deref(),
                skills,
                &config.learner,
            );
            learner.skills.insert(s.clone(), m);
        }
    }
    PlacementState {
        placement_id,
        learner,
        probe_skills,
        served: Vec::new(),
        answers: Vec::new(),
        min_items: config.placement.min_items,
        max_items: config.placement.max_items.max(config.placement.min_items),
        started_at: now,
    }
}

fn variance(a: f32, b: f32) -> f32 {
    let n = a + b;
    if n <= 0.0 {
        return 0.25;
    }
    a * b / (n * n * (n + 1.0))
}

/// Expected reduction of the posterior variance from one observation of weight `w`.
fn info_gain(m: &clearspeak_domain::MasteryState, w: f32) -> f32 {
    let (a, b) = (m.alpha.max(0.01), m.beta.max(0.01));
    let p = a / (a + b);
    // Expected posterior variance over a success (prob p) or a failure.
    let after = p * variance(a + w, b) + (1.0 - p) * variance(a, b + w);
    (variance(a, b) - after).max(0.0)
}

fn skill_done(state: &PlacementState, s: &SkillId, config: &EngineConfig) -> bool {
    let low_sd = state
        .learner
        .skills
        .get(s)
        .is_some_and(|m| m.uncertainty < config.placement.target_uncertainty);
    low_sd
        || state
            .answers
            .iter()
            .filter(|a| a.skills.contains(s))
            .count()
            >= MIN_PROBE_OBS
}

/// True once every probe skill that the bank can test is done ([`MIN_PROBE_OBS`]).
fn converged(state: &PlacementState, bank: &ItemBank, config: &EngineConfig) -> bool {
    let testable: Vec<&SkillId> = state
        .probe_skills
        .iter()
        .filter(|s| !bank.for_skill(s).is_empty())
        .collect();
    !testable.is_empty() && testable.iter().all(|s| skill_done(state, s, config))
}

/// Next probe, or the result. Re-serves a served but unanswered item, so it is
/// safe to call repeatedly. Records newly served items in `state.served`.
pub fn placement_next(
    state: &mut PlacementState,
    bank: &ItemBank,
    skills: &SkillTable,
    config: &EngineConfig,
    ui_lang: &str,
) -> PlacementNext {
    let answered = state.answers.len();
    let done = answered >= usize::from(state.max_items)
        || (answered >= usize::from(state.min_items) && converged(state, bank, config));
    if done {
        return PlacementNext::Done {
            result: finish(state, bank, skills, config),
        };
    }
    let pending = state
        .served
        .iter()
        .copied()
        .find(|id| state.answers.iter().all(|a| a.item_id != *id));
    let item = match pending.and_then(|id| bank.get(id)) {
        Some(i) => Some(i),
        None => best_probe(state, bank, skills, config),
    };
    let choice = item.and_then(|i| {
        let mut c = choice_for(i, ChoiceReason::Placement, "")?;
        c.why = why_text(
            ChoiceReason::Placement,
            &c.skill_id,
            i.kind,
            skills,
            ui_lang,
        );
        let m = learner::mastery_or_prior(&state.learner, &c.skill_id, skills, &config.learner);
        c.expected_success = learner::predict_success(&m, i);
        Some(c)
    });
    match choice {
        Some(choice) => {
            if !state.served.contains(&choice.item_id) {
                state.served.push(choice.item_id);
            }
            PlacementNext::Item { choice }
        }
        None => PlacementNext::Done {
            result: finish(state, bank, skills, config),
        },
    }
}

/// A noun/verb word-stress pair ("address (noun) / address (verb)").
fn is_stress_pair(item: &Item) -> bool {
    item.kind == ItemKind::MinimalPair
        && (item.content_id.starts_with("mp-stress-") || item.text.contains("(noun)"))
}

fn best_probe<'b>(
    state: &PlacementState,
    bank: &'b ItemBank,
    skills: &SkillTable,
    config: &EngineConfig,
) -> Option<&'b Item> {
    let served: BTreeSet<Uuid> = state.served.iter().copied().collect();
    let l1 = state.learner.l1.as_deref();
    let w = EXPECTED_WEIGHT * learner::finite01(config.learner.placement_weight);
    // Target skills of the last MAX_SAME_TARGET probes, if all equal.
    let recent: Vec<Option<SkillId>> = state
        .served
        .iter()
        .rev()
        .take(MAX_SAME_TARGET)
        .map(|id| {
            bank.get(*id).and_then(|i| {
                i.primary_skill
                    .clone()
                    .or_else(|| i.skills.first().cloned())
            })
        })
        .collect();
    let blocked = (recent.len() == MAX_SAME_TARGET && recent.windows(2).all(|p| p[0] == p[1]))
        .then(|| recent[0].clone())
        .flatten();
    let mut best: Option<(f32, &Item)> = None;
    for item in bank.items().iter().filter(|i| !served.contains(&i.id)) {
        let target = item.primary_skill.as_ref().or_else(|| item.skills.first());
        if target.is_none() || target == blocked.as_ref() {
            continue;
        }
        let mut seen = BTreeSet::new();
        let info: f32 = item
            .skills
            .iter()
            .filter(|s| seen.insert(*s))
            .map(|s| {
                let m = learner::mastery_or_prior(&state.learner, s, skills, &config.learner);
                let weight = match (state.probe_skills.contains(s), skill_done(state, s, config)) {
                    (true, false) => 1.0,
                    (true, true) => DONE_PROBE_WEIGHT,
                    _ => NON_PROBE_WEIGHT,
                };
                weight * skills.priority(s, l1).max(0.05) * info_gain(&m, w)
            })
            .sum();
        let info = if is_stress_pair(item) && state.answers.len() < STRESS_PAIR_AFTER {
            info * STRESS_PAIR_EARLY_WEIGHT
        } else {
            info
        };
        let better = match best {
            None => true,
            Some((b, bi)) => {
                info > b
                    || (info == b
                        && (item.content_id.as_str(), item.id) < (bi.content_id.as_str(), bi.id))
            }
        };
        if better {
            best = Some((info, item));
        }
    }
    best.map(|(_, i)| i)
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
    learner::observe(&mut state.learner, &evidence, skills, config);
    true
}

/// CEFR estimate from the mean overall placement score.
pub fn level_from_score(mean_overall: f32) -> CefrLevel {
    match mean_overall {
        s if s < 45.0 => CefrLevel::A1,
        s if s < 58.0 => CefrLevel::A2,
        s if s < 70.0 => CefrLevel::B1,
        s if s < 80.0 => CefrLevel::B2,
        s if s < 90.0 => CefrLevel::C1,
        _ => CefrLevel::C2,
    }
}

fn finish(
    state: &PlacementState,
    bank: &ItemBank,
    skills: &SkillTable,
    config: &EngineConfig,
) -> PlacementResult {
    let mut r = placement_finish(state, skills, config);
    r.converged =
        state.answers.len() < usize::from(state.max_items) && converged(state, bank, config);
    r
}

/// The result of the placement so far. [`placement_next`] reports
/// `converged` against the bank (probe skills with no items are ignored);
/// here every probe skill must be done.
pub fn placement_finish(
    state: &PlacementState,
    skills: &SkillTable,
    config: &EngineConfig,
) -> PlacementResult {
    let level_estimate = if state.answers.is_empty() {
        state.learner.level
    } else {
        let mean = state
            .answers
            .iter()
            .map(|a| f32::from(a.overall_0_100))
            .sum::<f32>()
            / state.answers.len() as f32;
        Some(level_from_score(mean))
    };
    PlacementResult {
        focus_skills: progress::focus_skills(
            &state.learner,
            skills,
            usize::from(config.placement.focus_count),
        ),
        level_estimate,
        items_answered: u8::try_from(state.answers.len()).unwrap_or(u8::MAX),
        converged: !state.probe_skills.is_empty()
            && state
                .probe_skills
                .iter()
                .all(|s| skill_done(state, s, config)),
    }
}
