//! Offline A/B comparison of two arms with paired bootstrap confidence intervals.

use serde::{Deserialize, Serialize};

use crate::stats::{bootstrap_ci, mean};
use crate::{ArmReport, LearnerOutcome, SimReport};

/// One metric compared between arm A and arm B.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricComparison {
    /// Metric name.
    pub metric: String,
    /// True if a larger value is better.
    pub higher_is_better: bool,
    /// Mean in arm A.
    pub mean_a: f64,
    /// Mean in arm B.
    pub mean_b: f64,
    /// Mean paired difference (B minus A).
    pub diff: f64,
    /// Lower end of the 95% bootstrap interval of the difference.
    pub ci_lo: f64,
    /// Upper end of the 95% bootstrap interval of the difference.
    pub ci_hi: f64,
    /// True if the interval excludes zero.
    pub significant: bool,
    /// `"B better"`, `"A better"` or `"no clear difference"`.
    pub verdict: String,
}

/// A vs B on the same learners.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbReport {
    /// Experiment name.
    pub name: String,
    /// Arm A name.
    pub arm_a: String,
    /// Arm B name.
    pub arm_b: String,
    /// Learners per arm.
    pub learners: u32,
    /// Comparisons, primary metric first.
    pub metrics: Vec<MetricComparison>,
}

type Getter = fn(&LearnerOutcome) -> Option<f64>;

/// (name, higher_is_better, getter). The first is the primary metric.
const METRICS: &[(&str, bool, Getter)] = &[
    ("true_ability_gain", true, |o| Some(f64::from(o.true_gain))),
    ("estimated_mastery_gain", true, |o| {
        Some(f64::from(o.est_gain))
    }),
    ("success_rate", true, |o| Some(f64::from(o.success_rate))),
    ("success_band_adherence", true, |o| {
        Some(f64::from(o.band_adherence))
    }),
    ("reviews_per_day", false, |o| {
        Some(f64::from(o.reviews_per_day))
    }),
    ("days_over_review_budget", false, |o| {
        Some(f64::from(o.over_budget_days))
    }),
    ("overdue_skills", false, |o| {
        Some(f64::from(o.overdue_skills))
    }),
    ("decay_loss", false, |o| Some(f64::from(o.decay_loss))),
    ("placement_items", false, |o| {
        o.placement_items.map(f64::from)
    }),
    ("placement_focus_hit", true, |o| {
        o.placement_focus_hit.map(f64::from)
    }),
];

/// Compare two arms learner by learner. Learners are matched by `learner` index.
pub fn compare(name: &str, a: &ArmReport, b: &ArmReport, resamples: usize, seed: u64) -> AbReport {
    let mut metrics = Vec::new();
    for (i, (metric, higher, get)) in METRICS.iter().enumerate() {
        let mut va = Vec::new();
        let mut vb = Vec::new();
        let mut diffs = Vec::new();
        for oa in &a.per_learner {
            let Some(ob) = b.per_learner.iter().find(|o| o.learner == oa.learner) else {
                continue;
            };
            if let (Some(x), Some(y)) = (get(oa), get(ob)) {
                va.push(x);
                vb.push(y);
                diffs.push(y - x);
            }
        }
        if diffs.is_empty() {
            continue;
        }
        let (lo, hi) = bootstrap_ci(&diffs, resamples, seed.wrapping_add(i as u64));
        let significant = lo > 0.0 || hi < 0.0;
        let diff = mean(&diffs);
        let verdict = if !significant {
            "no clear difference"
        } else if (diff > 0.0) == *higher {
            "B better"
        } else {
            "A better"
        };
        metrics.push(MetricComparison {
            metric: (*metric).to_owned(),
            higher_is_better: *higher,
            mean_a: mean(&va),
            mean_b: mean(&vb),
            diff,
            ci_lo: lo,
            ci_hi: hi,
            significant,
            verdict: verdict.to_owned(),
        });
    }
    AbReport {
        name: name.to_owned(),
        arm_a: a.policy.clone(),
        arm_b: b.policy.clone(),
        learners: u32::try_from(a.per_learner.len().min(b.per_learner.len())).unwrap_or(u32::MAX),
        metrics,
    }
}

/// Compare the first two arms of a run.
pub fn compare_run(name: &str, run: &SimReport) -> Option<AbReport> {
    let [a, b, ..] = run.arms.as_slice() else {
        return None;
    };
    Some(compare(
        name,
        a,
        b,
        run.config.bootstrap_resamples as usize,
        run.config.seed ^ 0xAB,
    ))
}
