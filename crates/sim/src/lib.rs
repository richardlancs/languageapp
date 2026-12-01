//! Engine simulation harness (P2-QA-1): synthetic learners with per-skill true
//! ability and learning/forgetting curves, driven by L1 profiles; runs engine
//! variants ([`Policy`]) side by side and reports gain, review load, success
//! rate and placement convergence; [`ab`] compares two arms with bootstrap
//! confidence intervals.
//!
//! Everything is seeded and deterministic: the same config and policies give a
//! byte-identical report. The simulator uses only the frozen engine API
//! (`plan_session`, `next_item`, `extract_evidence`, `apply_evidence`,
//! `observe`, placement), so it works against stubs (baselines show real
//! numbers, the engine arm shows what a no-op engine does) and against the real
//! engine after merge.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use clearspeak_domain::{ItemChoice, LearnerState, SessionPlan, SkillId};
use clearspeak_engine::EngineConfig;
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod ab;
pub mod content;
pub mod model;
pub mod policies;
pub mod report;
pub mod rng;
mod sim;
pub mod stats;

pub use policies::default_curriculum;
pub use sim::{generate_learners, run};

/// Simulation settings (loaded from `qa/sim/configs/*.yaml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SimConfig {
    /// RNG seed (runs are reproducible).
    pub seed: u64,
    /// Synthetic learners per arm.
    pub learners: u32,
    /// Simulated days.
    pub days: u32,
    /// Practice minutes per learner per day.
    pub minutes_per_day: u32,
    /// L1 mix (relative weights).
    pub l1_mix: BTreeMap<String, f32>,
    /// Seconds one attempt takes (items per day = minutes * 60 / this).
    pub seconds_per_attempt: u32,
    /// Chance a learner skips a day (same days for every arm).
    pub skip_day_prob: f32,
    /// Reviews per day above which a learner-day counts as over budget.
    pub review_budget: u32,
    /// Lower edge of the target true success-rate band.
    pub success_low: f32,
    /// Upper edge of the target true success-rate band.
    pub success_high: f32,
    /// Probability the synthetic scorer flips a phone verdict.
    pub scorer_flip: f32,
    /// Probability a scorer verdict has low confidence.
    pub scorer_low_confidence: f32,
    /// Skills per learner that count as "focus" skills for gain metrics (weakest first).
    pub focus_skills: u32,
    /// Run the placement diagnostic first for policies that support it.
    pub placement: bool,
    /// Bootstrap resamples for confidence intervals.
    pub bootstrap_resamples: u32,
    /// Phase 5A: chance a correctly produced phone is accented, not native-like
    /// (0 = none; a strong-accent learner is about 0.7).
    pub accent_share: f32,
    /// Phase 5A: the synthetic scorer reports phone levels (the strict scorer).
    /// False is the pre-5A scorer, which calls an accented phone correct.
    pub phone_levels: bool,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            seed: 42,
            learners: 200,
            days: 14,
            minutes_per_day: 10,
            l1_mix: ["zh", "yue", "ja", "ko", "vi", "hi"]
                .into_iter()
                .map(|l| (l.to_owned(), 1.0))
                .collect(),
            seconds_per_attempt: 30,
            skip_day_prob: 0.1,
            review_budget: 10,
            success_low: 0.70,
            success_high: 0.85,
            scorer_flip: 0.08,
            scorer_low_confidence: 0.10,
            focus_skills: 8,
            placement: true,
            bootstrap_resamples: 2000,
            accent_share: 0.0,
            phone_levels: false,
        }
    }
}

/// A synthetic learner (ground truth the engine never sees).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyntheticLearner {
    /// ID (deterministic from the seed).
    pub id: Uuid,
    /// L1.
    pub l1: String,
    /// True probability of a correct production per skill.
    pub true_ability: BTreeMap<SkillId, f32>,
    /// Ability gained per practice, relative.
    pub learning_rate: f32,
    /// Ability lost per idle day, relative.
    pub forgetting_rate: f32,
}

/// One arm of a comparison: something that picks items.
pub trait Policy {
    /// Arm name in reports.
    fn name(&self) -> &str;
    /// Next item for a learner in a session.
    fn next_item(
        &self,
        state: &LearnerState,
        session: &SessionPlan,
        bank: &ItemBank,
        skills: &SkillTable,
    ) -> Option<ItemChoice>;
    /// Engine configuration the harness uses to maintain this arm's learner
    /// state (evidence, scheduling). Baselines use the production default.
    fn engine_config(&self) -> EngineConfig {
        EngineConfig::default()
    }
    /// True if the arm starts with the placement diagnostic.
    fn runs_placement(&self) -> bool {
        false
    }
}

/// The engine selector with a given configuration.
#[derive(Debug, Clone)]
pub struct EnginePolicy {
    /// Arm name.
    pub label: String,
    /// Engine variant.
    pub config: EngineConfig,
}

impl Policy for EnginePolicy {
    fn name(&self) -> &str {
        &self.label
    }
    fn next_item(
        &self,
        state: &LearnerState,
        session: &SessionPlan,
        bank: &ItemBank,
        skills: &SkillTable,
    ) -> Option<ItemChoice> {
        clearspeak_engine::selector::next_item(state, session, bank, skills, &self.config, "en")
    }
    fn engine_config(&self) -> EngineConfig {
        self.config.clone()
    }
    fn runs_placement(&self) -> bool {
        true
    }
}

/// Baseline: uniformly random unserved items.
#[derive(Debug, Clone)]
pub struct RandomPolicy {
    /// RNG seed.
    pub seed: u64,
}

/// Baseline: a fixed curriculum order of skills (no reviews, no adaptation).
#[derive(Debug, Clone)]
pub struct FixedCurriculumPolicy {
    /// Skill order.
    pub order: Vec<SkillId>,
}

/// Per-learner results of one arm (paired across arms by `learner`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LearnerOutcome {
    /// Learner index (same learner in every arm).
    pub learner: u32,
    /// L1.
    pub l1: String,
    /// Mean true-ability gain over focus skills, measured at the end (after forgetting).
    pub true_gain: f32,
    /// Mean gain of the engine's estimated mastery over focus skills, versus its prior.
    pub est_gain: f32,
    /// Attempts made.
    pub attempts: u32,
    /// Share of attempts that succeeded.
    pub success_rate: f32,
    /// Share of attempts whose true success probability was inside the target band.
    pub band_adherence: f32,
    /// Reviews (primary skill practiced on an earlier day) per practiced day.
    pub reviews_per_day: f32,
    /// Most reviews in one day.
    pub max_daily_reviews: u32,
    /// Days over the review budget.
    pub over_budget_days: u32,
    /// Mean practiced skills that were overdue at day end.
    pub overdue_skills: f32,
    /// Mean true ability lost since last practice, over practiced skills, at the end.
    pub decay_loss: f32,
    /// Placement items answered (if placement ran).
    pub placement_items: Option<u32>,
    /// Placement converged before its cap (if it ran).
    pub placement_converged: Option<bool>,
    /// Share of the placement's focus skills among the learner's truly weakest skills.
    pub placement_focus_hit: Option<f32>,
    /// Phase 5A: share of focus skills at `p_mastery >= 0.7` (the old rule).
    #[serde(default)]
    pub focus_graduated_old_rule: f32,
    /// Phase 5A: share of focus skills graduated under the new rule (`p_mastery >= 0.7`
    /// and native evidence on two different items).
    #[serde(default)]
    pub focus_graduated_native_rule: f32,
    /// Phase 5A: mean `p_mastery` of the focus skills at the end.
    #[serde(default)]
    pub focus_mean_p: f32,
}

/// Results for one arm.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArmReport {
    /// Policy name.
    pub policy: String,
    /// Learners simulated.
    pub learners: u32,
    /// Mean gain in estimated mastery over focus skills.
    pub mean_mastery_gain: f32,
    /// Mean gain in true ability over focus skills.
    pub mean_true_ability_gain: f32,
    /// Share of attempts that succeeded.
    pub success_rate: f32,
    /// Mean reviews per learner-day.
    pub mean_daily_reviews: f32,
    /// Highest reviews in any learner-day.
    pub max_daily_reviews: u32,
    /// Learner-days over the review budget.
    pub reviews_over_budget_days: u32,
    /// Mean placement items until estimates converged, if placement ran.
    pub placement_items_to_converge: Option<f32>,
    /// 95% bootstrap interval of `mean_true_ability_gain`.
    #[serde(default)]
    pub true_gain_ci95: [f32; 2],
    /// Share of attempts inside the target success band.
    #[serde(default)]
    pub success_band_adherence: f32,
    /// Mean overdue practiced skills at day end.
    #[serde(default)]
    pub mean_overdue_skills: f32,
    /// Mean true ability lost to forgetting since last practice.
    #[serde(default)]
    pub mean_decay_loss: f32,
    /// Share of placements that converged early, if placement ran.
    #[serde(default)]
    pub placement_converged_share: Option<f32>,
    /// Mean share of placement focus skills that are truly weak, if placement ran.
    #[serde(default)]
    pub placement_focus_hit_rate: Option<f32>,
    /// Phase 5A: mean share of focus (weak) skills graduated under the old rule.
    #[serde(default)]
    pub mean_focus_graduated_old_rule: f32,
    /// Phase 5A: mean share graduated under the native-evidence rule.
    #[serde(default)]
    pub mean_focus_graduated_native_rule: f32,
    /// Phase 5A: mean `p_mastery` of the focus skills at the end.
    #[serde(default)]
    pub mean_focus_p: f32,
    /// Per-learner outcomes (for paired comparison).
    #[serde(default)]
    pub per_learner: Vec<LearnerOutcome>,
}

/// A whole run (written to `qa/sim/reports/*.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimReport {
    /// Settings used.
    pub config: SimConfig,
    /// One entry per arm, in input order.
    pub arms: Vec<ArmReport>,
}
