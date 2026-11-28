# A/B report: engine-tuned-vs-fixed-14d-seed7

A = `fixed_curriculum`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 7, 200 learners, 14 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.0602 | 0.2430 | +0.1828 | [+0.1678, +0.1975] | B better |
| estimated_mastery_gain (higher is better) | 0.0423 | 0.0959 | +0.0536 | [+0.0473, +0.0601] | B better |
| success_rate (higher is better) | 0.7061 | 0.7365 | +0.0304 | [+0.0191, +0.0411] | B better |
| success_band_adherence (higher is better) | 0.2723 | 0.2600 | -0.0122 | [-0.0263, +0.0025] | no clear difference |
| reviews_per_day (lower is better) | 1.0465 | 4.4992 | +3.4528 | [+3.3685, +3.5320] | A better |
| days_over_review_budget (lower is better) | 0.0000 | 0.0000 | +0.0000 | [+0.0000, +0.0000] | no clear difference |
| overdue_skills (lower is better) | 32.9600 | 5.9411 | -27.0189 | [-27.7819, -26.2346] | B better |
| decay_loss (lower is better) | 0.0618 | 0.0192 | -0.0427 | [-0.0452, -0.0402] | B better |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
