//! Progress queries used by the dashboard.

use std::collections::BTreeMap;

use clearspeak_domain::{LearnerState, SkillId, Trend};
use time::OffsetDateTime;

use crate::skills::SkillTable;

/// A skill at or above this `p_mastery` is not offered as a focus skill.
pub const MASTERED: f32 = 0.85;
/// Change in `p_mastery` over seven days that counts as a trend.
pub const TREND_BAND: f32 = 0.05;

/// `p_mastery` of a skill: the learner's estimate, else the L1 prior.
pub(crate) fn p_of(state: &LearnerState, skills: &SkillTable, id: &SkillId) -> f32 {
    state
        .skills
        .get(id)
        .map_or_else(|| skills.prior(id, state.l1.as_deref()), |m| m.p_mastery)
}

/// The `n` skills the learner should focus on, highest first, ranked by
/// `priority(skill, l1) × (1 − p_mastery)` (prior when the skill has no
/// evidence); skills at or above [`MASTERED`] are left out; ties by skill ID.
pub fn focus_skills(state: &LearnerState, skills: &SkillTable, n: usize) -> Vec<SkillId> {
    focus_skills_gated(state, skills, n, None)
}

/// [`focus_skills`] with the Phase 5A mastery rule: given `native_items` (skill
/// to the number of different items with native-level evidence, see
/// [`crate::learner::native_items`]), a skill leaves the focus list only when it
/// is at or above [`MASTERED`] **and** has native evidence on at least
/// [`crate::learner::MIN_NATIVE_ITEMS`] items. `None` keeps the old rule.
pub fn focus_skills_gated(
    state: &LearnerState,
    skills: &SkillTable,
    n: usize,
    native_items: Option<&BTreeMap<SkillId, usize>>,
) -> Vec<SkillId> {
    let l1 = state.l1.as_deref();
    let mut ranked: Vec<(f32, SkillId)> = skills
        .iter()
        .filter_map(|s| {
            let p = p_of(state, skills, &s.id);
            let score = skills.priority(&s.id, l1) * (1.0 - p);
            let mastered = match native_items {
                None => p >= MASTERED,
                Some(m) => {
                    crate::learner::is_mastered(p, m.get(&s.id).copied().unwrap_or(0), MASTERED)
                }
            };
            (!mastered && score > 0.0).then(|| (score, s.id.clone()))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    ranked.into_iter().take(n).map(|(_, id)| id).collect()
}

/// Seven-day trend from daily `(time, p_mastery)` points: the latest point at
/// or before `now` against the latest point at or before `now − 7 days` (or
/// the earliest point in the window when there is none older). `None` with
/// fewer than two usable points. A change beyond ±[`TREND_BAND`] is a trend.
pub fn trend(history: &[(OffsetDateTime, f32)], now: OffsetDateTime) -> Option<Trend> {
    let mut pts: Vec<(OffsetDateTime, f32)> = history
        .iter()
        .copied()
        .filter(|(t, p)| *t <= now && p.is_finite())
        .collect();
    pts.sort_by_key(|(t, _)| *t);
    let (t_last, last) = *pts.last()?;
    let start = now - time::Duration::days(7);
    let base = pts
        .iter()
        .rev()
        .find(|(t, _)| *t <= start)
        .or_else(|| pts.iter().find(|(t, _)| *t >= start))
        .copied()?;
    if base.0 == t_last {
        return None;
    }
    let delta = last - base.1;
    Some(if delta > TREND_BAND {
        Trend::Improving
    } else if delta < -TREND_BAND {
        Trend::Declining
    } else {
        Trend::Stable
    })
}
