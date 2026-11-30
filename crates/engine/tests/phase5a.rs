//! Phase 5A: the engine follows the three-level phone verdict.

mod support;

use std::collections::BTreeMap;

use clearspeak_domain::{LearnerState, SkillId};
use clearspeak_engine::learner::{self, LearnerModelConfig};
use clearspeak_engine::progress;
use support::{day, skills};
use uuid::Uuid;

#[test]
fn gate_keeps_a_high_p_skill_in_focus_until_two_native_items() {
    let skills = skills();
    let id = progress::focus_skills(
        &LearnerState::new(Uuid::nil(), Some("zh".into()), None, day(0)),
        &skills,
        1,
    )
    .pop()
    .expect("some focus skill");
    let mut st = LearnerState::new(Uuid::nil(), Some("zh".into()), None, day(0));
    let mut m = learner::initial_mastery(
        Uuid::nil(),
        &id,
        Some("zh"),
        &skills,
        &LearnerModelConfig::default(),
    );
    m.p_mastery = 0.95;
    st.skills.insert(id.clone(), m);
    let counts = |n: usize| BTreeMap::<SkillId, usize>::from([(id.clone(), n)]);

    // Old rule: a high p_mastery alone takes it out of focus.
    assert!(!progress::focus_skills(&st, &skills, 500).contains(&id));
    // New rule: one native item is not enough; two are.
    assert!(progress::focus_skills_gated(&st, &skills, 500, Some(&counts(0))).contains(&id));
    assert!(progress::focus_skills_gated(&st, &skills, 500, Some(&counts(1))).contains(&id));
    assert!(!progress::focus_skills_gated(&st, &skills, 500, Some(&counts(2))).contains(&id));
}
