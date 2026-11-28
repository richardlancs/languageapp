//! Engine simulation harness (P2-QA-1): synthetic learners with per-skill true
//! ability and learning/forgetting curves, driven by L1 profiles; runs engine
//! variants ([`Policy`]) side by side and reports predicted gain, review load
//! and success rate. Placeholder bodies on `phase2/foundation`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use clearspeak_domain::{ItemChoice, LearnerState, SessionPlan, SkillId};
use clearspeak_engine::EngineConfig;
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
}

/// Baseline: uniformly random items. Placeholder: picks nothing.
#[derive(Debug, Clone)]
pub struct RandomPolicy {
    /// RNG seed.
    pub seed: u64,
}

impl Policy for RandomPolicy {
    fn name(&self) -> &str {
        "random"
    }
    fn next_item(
        &self,
        _state: &LearnerState,
        _session: &SessionPlan,
        _bank: &ItemBank,
        _skills: &SkillTable,
    ) -> Option<ItemChoice> {
        None
    }
}

/// Baseline: a fixed curriculum order of skills. Placeholder: picks nothing.
#[derive(Debug, Clone)]
pub struct FixedCurriculumPolicy {
    /// Skill order.
    pub order: Vec<SkillId>,
}

impl Policy for FixedCurriculumPolicy {
    fn name(&self) -> &str {
        "fixed_curriculum"
    }
    fn next_item(
        &self,
        _state: &LearnerState,
        _session: &SessionPlan,
        _bank: &ItemBank,
        _skills: &SkillTable,
    ) -> Option<ItemChoice> {
        None
    }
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
}

/// A whole run (written to `qa/sim/reports/*.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimReport {
    /// Settings used.
    pub config: SimConfig,
    /// One entry per arm, in input order.
    pub arms: Vec<ArmReport>,
}

/// Draw synthetic learners from the L1 mix. Placeholder: none.
pub fn generate_learners(_config: &SimConfig, _skills: &SkillTable) -> Vec<SyntheticLearner> {
    Vec::new()
}

/// Run every policy on the same synthetic learners. Placeholder: empty metrics.
pub fn run(
    config: &SimConfig,
    policies: &[&dyn Policy],
    _bank: &ItemBank,
    _skills: &SkillTable,
) -> SimReport {
    SimReport {
        config: config.clone(),
        arms: policies
            .iter()
            .map(|p| ArmReport {
                policy: p.name().to_owned(),
                ..ArmReport::default()
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_report_per_arm() {
        let engine = EnginePolicy {
            label: "engine".into(),
            config: EngineConfig::default(),
        };
        let random = RandomPolicy { seed: 1 };
        let report = run(
            &SimConfig::default(),
            &[&engine, &random],
            &ItemBank::default(),
            &SkillTable::default(),
        );
        let names: Vec<&str> = report.arms.iter().map(|a| a.policy.as_str()).collect();
        assert_eq!(names, ["engine", "random"]);
        assert!(serde_json::to_string(&report).is_ok());
    }
}
