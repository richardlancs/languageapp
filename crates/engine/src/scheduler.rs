//! P2-ENG-2 spaced repetition over skills (FSRS-6). Placeholder bodies on
//! `phase2/foundation`. `phase2/engine` either wraps the `fsrs` crate or
//! implements the FSRS-6 formulas directly (see docs/phase2-plan.md, item 3);
//! this API is the same either way.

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

/// Apply one review: new stability, difficulty, reps/lapses and `due_at`.
/// Placeholder: due immediately.
pub fn schedule(
    prev: &MasteryState,
    _rating: Rating,
    now: OffsetDateTime,
    _config: &SchedulerConfig,
) -> MasteryState {
    let mut next = prev.clone();
    next.due_at = Some(now);
    next
}

/// Predicted retrievability at `now`, 0.0 to 1.0. Placeholder: 1.0.
pub fn retrievability(
    _state: &MasteryState,
    _now: OffsetDateTime,
    _config: &SchedulerConfig,
) -> f32 {
    1.0
}

/// Skills due at `now`, most overdue first, capped by the daily budget. Placeholder: none.
pub fn due_skills(
    _state: &LearnerState,
    _now: OffsetDateTime,
    _config: &SchedulerConfig,
) -> Vec<SkillId> {
    Vec::new()
}
