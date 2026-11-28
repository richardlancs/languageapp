# A/B report: engine-tuned-vs-random-56d-seed7

A = `random`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 7, 200 learners, 56 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.3711 | 0.4816 | +0.1105 | [+0.0951, +0.1252] | B better |
| estimated_mastery_gain (higher is better) | 0.1235 | 0.2119 | +0.0884 | [+0.0813, +0.0955] | B better |
| success_rate (higher is better) | 0.6923 | 0.8143 | +0.1220 | [+0.1136, +0.1297] | B better |
| success_band_adherence (higher is better) | 0.2603 | 0.2152 | -0.0451 | [-0.0546, -0.0352] | A better |
| reviews_per_day (lower is better) | 14.8693 | 5.8402 | -9.0291 | [-9.0976, -8.9622] | B better |
| days_over_review_budget (lower is better) | 46.9450 | 0.0550 | -46.8900 | [-47.2350, -46.5350] | B better |
| overdue_skills (lower is better) | 23.9394 | 5.0971 | -18.8422 | [-19.4948, -18.2270] | B better |
| decay_loss (lower is better) | 0.0129 | 0.0155 | +0.0026 | [+0.0020, +0.0032] | A better |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
