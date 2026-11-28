//! Progress queries used by the dashboard. Placeholder bodies on `phase2/foundation`.

use clearspeak_domain::{LearnerState, SkillId, Trend};
use time::OffsetDateTime;

use crate::skills::SkillTable;

/// The `n` skills the learner should focus on, highest priority first. Placeholder: none.
pub fn focus_skills(_state: &LearnerState, _skills: &SkillTable, _n: usize) -> Vec<SkillId> {
    Vec::new()
}

/// Seven-day trend from daily `(time, p_mastery)` points. Placeholder: unknown.
pub fn trend(_history: &[(OffsetDateTime, f32)], _now: OffsetDateTime) -> Option<Trend> {
    None
}
