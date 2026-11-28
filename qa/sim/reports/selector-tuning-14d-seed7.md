# A/B report: selector-tuning-14d-seed7

A = `engine:old-defaults`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 7, 200 learners, 14 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.1854 | 0.2430 | +0.0576 | [+0.0475, +0.0679] | B better |
| estimated_mastery_gain (higher is better) | 0.0838 | 0.0959 | +0.0121 | [+0.0077, +0.0164] | B better |
| success_rate (higher is better) | 0.8300 | 0.7365 | -0.0935 | [-0.0992, -0.0879] | A better |
| success_band_adherence (higher is better) | 0.1770 | 0.2600 | +0.0830 | [+0.0727, +0.0934] | B better |
| reviews_per_day (lower is better) | 4.0025 | 4.4992 | +0.4967 | [+0.3940, +0.5968] | A better |
| days_over_review_budget (lower is better) | 0.0000 | 0.0000 | +0.0000 | [+0.0000, +0.0000] | no clear difference |
| overdue_skills (lower is better) | 4.7725 | 5.9411 | +1.1686 | [+0.9450, +1.4118] | A better |
| decay_loss (lower is better) | 0.0206 | 0.0192 | -0.0014 | [-0.0025, -0.0004] | B better |
| placement_items (lower is better) | 13.5750 | 13.5750 | +0.0000 | [+0.0000, +0.0000] | no clear difference |
| placement_focus_hit (higher is better) | 0.4350 | 0.4350 | +0.0000 | [+0.0000, +0.0000] | no clear difference |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
