# A/B report: engine-vs-fixed-56d

A = `fixed_curriculum`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 42, 200 learners, 56 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.2728 | 0.3444 | +0.0715 | [+0.0520, +0.0905] | B better |
| estimated_mastery_gain (higher is better) | 0.1131 | 0.1770 | +0.0639 | [+0.0553, +0.0729] | B better |
| success_rate (higher is better) | 0.7367 | 0.8935 | +0.1568 | [+0.1501, +0.1639] | B better |
| success_band_adherence (higher is better) | 0.2649 | 0.1209 | -0.1440 | [-0.1534, -0.1346] | A better |
| reviews_per_day (lower is better) | 4.6059 | 4.2665 | -0.3394 | [-0.4093, -0.2740] | B better |
| days_over_review_budget (lower is better) | 0.0000 | 0.0000 | +0.0000 | [+0.0000, +0.0000] | no clear difference |
| overdue_skills (lower is better) | 47.4920 | 4.1342 | -43.3578 | [-44.1950, -42.4770] | B better |
| decay_loss (lower is better) | 0.0296 | 0.0208 | -0.0087 | [-0.0103, -0.0073] | B better |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
