//! Markdown reports for runs and A/B comparisons.

use std::fmt::Write;

use crate::SimReport;
use crate::ab::AbReport;

fn pct(x: f32) -> String {
    format!("{:.1}%", x * 100.0)
}

fn opt(x: Option<f32>, f: impl Fn(f32) -> String) -> String {
    x.map_or_else(|| "n/a".to_owned(), f)
}

fn settings(out: &mut String, r: &SimReport) {
    let c = &r.config;
    let mix: Vec<String> = c.l1_mix.iter().map(|(k, w)| format!("{k}:{w}")).collect();
    let _ = writeln!(
        out,
        "Settings: seed {}, {} learners, {} days, {} min/day ({} s per attempt), L1 mix {}, skip-day chance {}, review budget {}/day, target success band {}-{}.\n",
        c.seed,
        c.learners,
        c.days,
        c.minutes_per_day,
        c.seconds_per_attempt,
        mix.join(" "),
        c.skip_day_prob,
        c.review_budget,
        c.success_low,
        c.success_high
    );
}

/// Markdown summary of a run (one row per arm).
pub fn run_markdown(title: &str, r: &SimReport) -> String {
    let mut s = format!("# Simulation report: {title}\n\n");
    settings(&mut s, r);
    s.push_str("| Arm | True gain (95% CI) | Est. mastery gain | Success | In band | Reviews/day | Max/day | Days over budget | Overdue skills | Decay loss | Placement items |\n");
    s.push_str("|---|---|---|---|---|---|---|---|---|---|---|\n");
    for a in &r.arms {
        let _ = writeln!(
            s,
            "| {} | {:+.3} ({:+.3}, {:+.3}) | {:+.3} | {} | {} | {:.2} | {} | {} | {:.2} | {:.3} | {} |",
            a.policy,
            a.mean_true_ability_gain,
            a.true_gain_ci95[0],
            a.true_gain_ci95[1],
            a.mean_mastery_gain,
            pct(a.success_rate),
            pct(a.success_band_adherence),
            a.mean_daily_reviews,
            a.max_daily_reviews,
            a.reviews_over_budget_days,
            a.mean_overdue_skills,
            a.mean_decay_loss,
            opt(a.placement_items_to_converge, |x| format!("{x:.1}")),
        );
    }
    s.push_str(
        "\nTrue gain is the change in true ability over each learner's weakest skills, measured after forgetting at the end. \
         Estimated mastery gain is the engine's own `p_mastery` change (zero while the engine learner model is a stub). \
         Reviews are attempts on skills last practised on an earlier day. Overdue skills are practised skills whose \
         true retention fell below 0.85. See `qa/sim/README.md` for the model.\n",
    );
    s
}

/// Markdown for an A/B comparison.
pub fn ab_markdown(r: &AbReport, run: &SimReport) -> String {
    let mut s = format!("# A/B report: {}\n\n", r.name);
    let _ = writeln!(
        s,
        "A = `{}`, B = `{}`; {} paired learners. Differences are B minus A with a 95% paired bootstrap interval ({} resamples).\n",
        r.arm_a, r.arm_b, r.learners, run.config.bootstrap_resamples
    );
    settings(&mut s, run);
    s.push_str("| Metric | A | B | B - A | 95% CI | Verdict |\n|---|---|---|---|---|---|\n");
    for m in &r.metrics {
        let better = if m.higher_is_better {
            "higher is better"
        } else {
            "lower is better"
        };
        let _ = writeln!(
            s,
            "| {} ({}) | {:.4} | {:.4} | {:+.4} | [{:+.4}, {:+.4}] | {} |",
            m.metric, better, m.mean_a, m.mean_b, m.diff, m.ci_lo, m.ci_hi, m.verdict
        );
    }
    if let Some(p) = r.metrics.first() {
        let _ = writeln!(s, "\n**Primary metric ({}):** {}.\n", p.metric, p.verdict);
    }
    s.push_str(
        "Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that \
         model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).\n",
    );
    s
}
