//! P2-ENG-2 spaced repetition over skills (FSRS-6).
//!
//! The FSRS-6 formulas are implemented directly (docs/phase2-plan.md, item 3,
//! fallback): the `fsrs` 7.0 crate pulls in `ndarray`, `rayon`, `wide` and
//! `rand 0.10` for its optimiser, none of which a pure per-review update needs.
//! One review = one scored attempt that touched the skill; the rating comes
//! from the skill's observed success ([`rating_from_success`]). Reviews can
//! be fractional days apart. A skill is due when its retrievability falls
//! below `desired_retention`; [`due_skills`] caps the list at the daily budget.

use clearspeak_domain::{LearnerState, MasteryState, SkillId};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// FSRS-6 default parameters (21 weights). Verify against fsrs-rs `DEFAULT_PARAMETERS`.
pub const FSRS6_DEFAULT_PARAMS: [f32; 21] = [
    0.212, 1.2931, 2.3065, 8.2956, 6.4133, 0.8334, 3.0194, 0.001, 1.8722, 0.1666, 0.796, 1.4835,
    0.0614, 0.2629, 1.6483, 0.6014, 1.8729, 0.5425, 0.0912, 0.0658, 0.1542,
];

/// FSRS rating of one review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    /// Failed.
    Again,
    /// Passed with difficulty.
    Hard,
    /// Passed.
    Good,
    /// Passed easily.
    Easy,
}

impl Rating {
    /// FSRS numeric grade (1 to 4).
    pub const fn grade(self) -> u8 {
        match self {
            Rating::Again => 1,
            Rating::Hard => 2,
            Rating::Good => 3,
            Rating::Easy => 4,
        }
    }
}

/// Scheduler tunables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SchedulerConfig {
    /// A skill is due when predicted retrievability drops below this.
    pub desired_retention: f32,
    /// Most reviews scheduled per learner per day.
    pub daily_review_budget: u32,
    /// Longest interval, in days.
    pub max_interval_days: f32,
    /// FSRS-6 weights.
    pub params: [f32; 21],
    /// Success below this rates Again.
    pub again_below: f32,
    /// Success below this rates Hard.
    pub hard_below: f32,
    /// Success at or above this rates Easy.
    pub easy_from: f32,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            desired_retention: 0.85,
            daily_review_budget: 20,
            max_interval_days: 180.0,
            params: FSRS6_DEFAULT_PARAMS,
            again_below: 0.4,
            hard_below: 0.7,
            easy_from: 0.9,
        }
    }
}

/// Map an observed skill success (0.0 to 1.0) to a rating.
pub fn rating_from_success(success: f32, config: &SchedulerConfig) -> Rating {
    if success < config.again_below {
        Rating::Again
    } else if success < config.hard_below {
        Rating::Hard
    } else if success < config.easy_from {
        Rating::Good
    } else {
        Rating::Easy
    }
}

/// Shortest stability, in days.
pub const S_MIN: f32 = 0.001;
/// Longest stability, in days.
pub const S_MAX: f32 = 36_500.0;
/// Shortest interval to the next review, in days (one hour).
pub const MIN_INTERVAL_DAYS: f32 = 1.0 / 24.0;

fn decay(w: &[f32; 21]) -> f32 {
    -w[20].max(0.01)
}

fn factor(w: &[f32; 21]) -> f32 {
    0.9f32.powf(1.0 / decay(w)) - 1.0
}

/// FSRS-6 forgetting curve: `R(t, S) = (1 + f·t/S)^(-w20)`.
pub fn forgetting_curve(elapsed_days: f32, stability: f32, params: &[f32; 21]) -> f32 {
    if stability <= 0.0 {
        return 1.0;
    }
    let t = elapsed_days.max(0.0);
    (1.0 + factor(params) * t / stability).powf(decay(params))
}

/// Days until retrievability falls to `r`, for stability `s`.
pub fn interval_days(stability: f32, r: f32, params: &[f32; 21]) -> f32 {
    let r = r.clamp(0.01, 0.99);
    stability / factor(params) * (r.powf(1.0 / decay(params)) - 1.0)
}

fn init_difficulty(g: f32, w: &[f32; 21]) -> f32 {
    w[4] - (w[5] * (g - 1.0)).exp() + 1.0
}

fn next_difficulty(d: f32, g: f32, w: &[f32; 21]) -> f32 {
    let delta = -w[6] * (g - 3.0);
    let damped = d + delta * (10.0 - d) / 9.0;
    // Mean reversion towards D0(Easy).
    (w[7] * init_difficulty(4.0, w) + (1.0 - w[7]) * damped).clamp(1.0, 10.0)
}

fn recall_stability(d: f32, s: f32, r: f32, rating: Rating, w: &[f32; 21]) -> f32 {
    let hard = if rating == Rating::Hard { w[15] } else { 1.0 };
    let easy = if rating == Rating::Easy { w[16] } else { 1.0 };
    s * (1.0
        + w[8].exp() * (11.0 - d) * s.powf(-w[9]) * ((w[10] * (1.0 - r)).exp() - 1.0) * hard * easy)
}

fn forget_stability(d: f32, s: f32, r: f32, w: &[f32; 21]) -> f32 {
    let sf = w[11] * d.powf(-w[12]) * ((s + 1.0).powf(w[13]) - 1.0) * (w[14] * (1.0 - r)).exp();
    sf.min(s / (w[17] * w[18]).exp())
}

fn short_term_stability(s: f32, g: f32, w: &[f32; 21]) -> f32 {
    let inc = (w[17] * (g - 3.0 + w[18])).exp() * s.powf(-w[19]);
    let next = s * inc;
    if g >= 3.0 { next.max(s) } else { next }
}

/// Apply one review: new stability, difficulty, reps/lapses and `due_at`
/// (`now` + the interval at which retrievability reaches `desired_retention`,
/// capped at `max_interval_days`). The elapsed time is measured from
/// `prev.last_practiced_at`; reviews less than a day apart use the FSRS-6
/// short-term stability formula. Leaves the Beta fields and
/// `last_practiced_at` alone, so call it **before** the Beta update (as
/// [`crate::learner::observe`] does).
pub fn schedule(
    prev: &MasteryState,
    rating: Rating,
    now: OffsetDateTime,
    config: &SchedulerConfig,
) -> MasteryState {
    let w = &config.params;
    let g = f32::from(rating.grade());
    let mut next = prev.clone();
    let first = prev.reps == 0 || prev.stability <= 0.0 || prev.difficulty <= 0.0;
    let (s, d) = if first {
        (
            w[usize::from(rating.grade() - 1)],
            init_difficulty(g, w).clamp(1.0, 10.0),
        )
    } else {
        let t = prev
            .last_practiced_at
            .map_or(0.0, |last| crate::learner::days_between(last, now));
        let d = next_difficulty(prev.difficulty, g, w);
        let s = if t < 1.0 {
            short_term_stability(prev.stability, g, w)
        } else {
            let r = forgetting_curve(t, prev.stability, w);
            if rating == Rating::Again {
                forget_stability(prev.difficulty, prev.stability, r, w)
            } else {
                recall_stability(prev.difficulty, prev.stability, r, rating, w)
            }
        };
        (s, d)
    };
    let s = if s.is_finite() {
        s.clamp(S_MIN, S_MAX)
    } else {
        S_MIN
    };
    next.stability = s;
    next.difficulty = d;
    next.reps = prev.reps.saturating_add(1);
    if rating == Rating::Again && !first {
        next.lapses = prev.lapses.saturating_add(1);
    }
    let days = interval_days(s, config.desired_retention, w).clamp(
        MIN_INTERVAL_DAYS,
        config.max_interval_days.max(MIN_INTERVAL_DAYS),
    );
    next.due_at = Some(now + time::Duration::seconds_f64(f64::from(days) * 86_400.0));
    next
}

/// Predicted retrievability at `now`, 0.0 to 1.0. A skill never scheduled
/// (stability 0) reports 1.0: it is new, not forgotten.
pub fn retrievability(state: &MasteryState, now: OffsetDateTime, config: &SchedulerConfig) -> f32 {
    if state.stability <= 0.0 {
        return 1.0;
    }
    let t = state
        .last_practiced_at
        .map_or(0.0, |last| crate::learner::days_between(last, now));
    forgetting_curve(t, state.stability, &config.params)
}

/// Skills due at `now` (scheduled, and retrievability below
/// `desired_retention`), lowest retrievability first (ties by skill ID),
/// capped by `daily_review_budget`.
pub fn due_skills(
    state: &LearnerState,
    now: OffsetDateTime,
    config: &SchedulerConfig,
) -> Vec<SkillId> {
    let mut due: Vec<(f32, &SkillId)> = state
        .skills
        .iter()
        .filter(|(_, m)| m.stability > 0.0)
        .map(|(id, m)| (retrievability(m, now, config), id))
        .filter(|(r, _)| *r < config.desired_retention)
        .collect();
    due.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    due.into_iter()
        .take(config.daily_review_budget as usize)
        .map(|(_, id)| id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrievability_is_090_at_one_stability() {
        // By construction of the FSRS-6 factor, R(S, S) = 0.9.
        let w = &FSRS6_DEFAULT_PARAMS;
        for s in [0.5f32, 3.0, 40.0] {
            assert!((forgetting_curve(s, s, w) - 0.9).abs() < 1e-5);
            assert!((interval_days(s, 0.9, w) - s).abs() < 1e-3 * s.max(1.0));
        }
    }

    #[test]
    fn difficulty_matches_reference_values() {
        // Reference values computed from the FSRS-6 formulas with the default weights.
        let w = &FSRS6_DEFAULT_PARAMS;
        assert!((init_difficulty(1.0, w) - 6.4133).abs() < 1e-4);
        assert!((init_difficulty(3.0, w) - (6.4133 - (2.0f32 * 0.8334).exp() + 1.0)).abs() < 1e-4);
    }
}
