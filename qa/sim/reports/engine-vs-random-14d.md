# A/B report: engine-vs-random-14d

A = `random`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 42, 200 learners, 14 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.1092 | 0.1831 | +0.0739 | [+0.0618, +0.0860] | B better |
| estimated_mastery_gain (higher is better) | 0.0350 | 0.0837 | +0.0487 | [+0.0416, +0.0558] | B better |
| success_rate (higher is better) | 0.6176 | 0.8356 | +0.2180 | [+0.2085, +0.2277] | B better |
| success_band_adherence (higher is better) | 0.2328 | 0.1800 | -0.0529 | [-0.0655, -0.0401] | A better |
| reviews_per_day (lower is better) | 11.9583 | 3.9642 | -7.9941 | [-8.0904, -7.9071] | B better |
| days_over_review_budget (lower is better) | 9.2250 | 0.0000 | -9.2250 | [-9.4300, -9.0300] | B better |
| overdue_skills (lower is better) | 30.3600 | 4.7407 | -25.6193 | [-26.7887, -24.3763] | B better |
| decay_loss (lower is better) | 0.0184 | 0.0209 | +0.0024 | [+0.0014, +0.0035] | A better |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
