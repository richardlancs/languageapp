//! Baseline policies: random and fixed curriculum.

use clearspeak_domain::{ChoiceReason, Item, ItemChoice, LearnerState, SessionPlan, SkillId};
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;

use crate::rng::Rng;
use crate::{FixedCurriculumPolicy, Policy, RandomPolicy};

/// Items a fixed curriculum spends on a skill before moving on.
pub const CURRICULUM_DWELL: u32 = 4;

fn choice(item: &Item, reason: ChoiceReason, why: &str) -> Option<ItemChoice> {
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

fn served(session: &SessionPlan, item: &Item) -> bool {
    session.steps.iter().any(|s| s.item_id == item.id)
}

impl Policy for RandomPolicy {
    fn name(&self) -> &str {
        "random"
    }

    fn next_item(
        &self,
        state: &LearnerState,
        session: &SessionPlan,
        bank: &ItemBank,
        _skills: &SkillTable,
    ) -> Option<ItemChoice> {
        let items = bank.items();
        if items.is_empty() {
            return None;
        }
        let (hi, lo) = state.user_id.as_u64_pair();
        let when = session.started_at.unix_timestamp() as u64;
        let mut rng = Rng::keyed(self.seed, &[hi ^ lo, when, session.steps.len() as u64]);
        let start = rng.below(items.len());
        (0..items.len())
            .map(|k| &items[(start + k) % items.len()])
            .find(|i| !served(session, i))
            .and_then(|i| choice(i, ChoiceReason::Explore, "Random practice item."))
    }
}

impl Policy for FixedCurriculumPolicy {
    fn name(&self) -> &str {
        "fixed_curriculum"
    }

    fn next_item(
        &self,
        state: &LearnerState,
        session: &SessionPlan,
        bank: &ItemBank,
        _skills: &SkillTable,
    ) -> Option<ItemChoice> {
        let done_of = |skill: &SkillId| state.skills.get(skill).map_or(0, |m| m.attempts);
        // The curriculum repeats once every skill has had its dwell (pass 1, 2, ...).
        let pass = self
            .order
            .iter()
            .filter(|s| {
                bank.for_skill(s)
                    .iter()
                    .any(|i| i.primary_skill.as_ref() == Some(*s))
            })
            .map(|s| done_of(s) / CURRICULUM_DWELL)
            .min()
            .unwrap_or(0)
            + 1;
        // First pass: skills still under their dwell for this pass; second: any skill with an unserved item.
        for strict in [true, false] {
            for skill in &self.order {
                if strict && done_of(skill) >= CURRICULUM_DWELL * pass {
                    continue;
                }
                // Easiest unserved item whose primary skill is this one.
                let pick = bank
                    .for_skill(skill)
                    .into_iter()
                    .filter(|i| i.primary_skill.as_ref() == Some(skill) && !served(session, i))
                    .min_by_key(|i| (i.level, i.content_id.clone()));
                if let Some(item) = pick {
                    return choice(
                        item,
                        ChoiceReason::Progression,
                        "Next step in the curriculum.",
                    );
                }
            }
        }
        None
    }
}

/// The fixed curriculum order: skills with the highest functional load first,
/// prerequisites before the skills that need them, ties by ID.
pub fn default_curriculum(skills: &SkillTable) -> Vec<SkillId> {
    let mut all: Vec<_> = skills.iter().collect();
    all.sort_by(|a, b| {
        b.functional_load
            .cmp(&a.functional_load)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut order: Vec<SkillId> = Vec::new();
    fn push(id: &SkillId, skills: &SkillTable, order: &mut Vec<SkillId>, depth: usize) {
        if order.contains(id) || depth > 8 {
            return;
        }
        if let Some(info) = skills.get(id) {
            for p in &info.prerequisites {
                push(p, skills, order, depth + 1);
            }
        }
        order.push(id.clone());
    }
    for s in all {
        push(&s.id, skills, &mut order, 0);
    }
    order
}
