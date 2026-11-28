# A/B report: baseline-fixed-vs-random

A = `fixed_curriculum`, B = `random`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 42, 200 learners, 14 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.0678 | 0.1149 | +0.0471 | [+0.0415, +0.0529] | B better |
| estimated_mastery_gain (higher is better) | 0.0000 | 0.0000 | +0.0000 | [+0.0000, +0.0000] | no clear difference |
| success_rate (higher is better) | 0.7302 | 0.6412 | -0.0890 | [-0.0938, -0.0843] | A better |
| success_band_adherence (higher is better) | 0.3185 | 0.2612 | -0.0572 | [-0.0647, -0.0495] | A better |
| reviews_per_day (lower is better) | 1.0408 | 11.9583 | +10.9175 | [+10.8413, +10.9932] | A better |
| days_over_review_budget (lower is better) | 0.0000 | 9.2250 | +9.2250 | [+9.0300, +9.4300] | A better |
| overdue_skills (lower is better) | 34.1196 | 31.2889 | -2.8307 | [-3.6632, -2.0117] | B better |
| decay_loss (lower is better) | 0.0603 | 0.0187 | -0.0416 | [-0.0442, -0.0396] | B better |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
