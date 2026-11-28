# A/B report: selector-tuning-56d-seed7

A = `engine:old-defaults`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 7, 200 learners, 56 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.3461 | 0.4816 | +0.1356 | [+0.1225, +0.1497] | B better |
| estimated_mastery_gain (higher is better) | 0.1776 | 0.2119 | +0.0343 | [+0.0277, +0.0405] | B better |
| success_rate (higher is better) | 0.8882 | 0.8143 | -0.0739 | [-0.0785, -0.0697] | A better |
| success_band_adherence (higher is better) | 0.1254 | 0.2152 | +0.0898 | [+0.0830, +0.0972] | B better |
| reviews_per_day (lower is better) | 4.3428 | 5.8402 | +1.4974 | [+1.4184, +1.5788] | A better |
| days_over_review_budget (lower is better) | 0.0000 | 0.0550 | +0.0550 | [+0.0250, +0.0950] | A better |
| overdue_skills (lower is better) | 4.3368 | 5.0971 | +0.7604 | [+0.5565, +0.9840] | A better |
| decay_loss (lower is better) | 0.0213 | 0.0155 | -0.0058 | [-0.0071, -0.0046] | B better |
| placement_items (lower is better) | 13.5750 | 13.5750 | +0.0000 | [+0.0000, +0.0000] | no clear difference |
| placement_focus_hit (higher is better) | 0.4350 | 0.4350 | +0.0000 | [+0.0000, +0.0000] | no clear difference |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
