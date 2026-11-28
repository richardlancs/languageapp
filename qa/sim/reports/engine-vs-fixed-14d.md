# A/B report: engine-vs-fixed-14d

A = `fixed_curriculum`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 42, 200 learners, 14 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.0607 | 0.1831 | +0.1223 | [+0.1094, +0.1347] | B better |
| estimated_mastery_gain (higher is better) | 0.0430 | 0.0837 | +0.0407 | [+0.0339, +0.0478] | B better |
| success_rate (higher is better) | 0.7164 | 0.8356 | +0.1192 | [+0.1105, +0.1282] | B better |
| success_band_adherence (higher is better) | 0.2857 | 0.1800 | -0.1057 | [-0.1189, -0.0927] | A better |
| reviews_per_day (lower is better) | 1.0408 | 3.9642 | +2.9234 | [+2.8555, +2.9894] | A better |
| days_over_review_budget (lower is better) | 0.0000 | 0.0000 | +0.0000 | [+0.0000, +0.0000] | no clear difference |
| overdue_skills (lower is better) | 32.9554 | 4.7407 | -28.2146 | [-28.9853, -27.3867] | B better |
| decay_loss (lower is better) | 0.0605 | 0.0209 | -0.0396 | [-0.0428, -0.0369] | B better |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
