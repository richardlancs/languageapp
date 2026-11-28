# A/B report: engine-tuned-vs-fixed-56d-seed7

A = `fixed_curriculum`, B = `engine`; 200 paired learners. Differences are B minus A with a 95% paired bootstrap interval (2000 resamples).

Settings: seed 7, 200 learners, 56 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Metric | A | B | B - A | 95% CI | Verdict |
|---|---|---|---|---|---|
| true_ability_gain (higher is better) | 0.2742 | 0.4816 | +0.2074 | [+0.1920, +0.2225] | B better |
| estimated_mastery_gain (higher is better) | 0.1128 | 0.2119 | +0.0991 | [+0.0920, +0.1063] | B better |
| success_rate (higher is better) | 0.7281 | 0.8143 | +0.0863 | [+0.0784, +0.0939] | B better |
| success_band_adherence (higher is better) | 0.2551 | 0.2152 | -0.0399 | [-0.0506, -0.0290] | A better |
| reviews_per_day (lower is better) | 4.5953 | 5.8402 | +1.2450 | [+1.1762, +1.3088] | A better |
| days_over_review_budget (lower is better) | 0.0000 | 0.0550 | +0.0550 | [+0.0250, +0.0950] | A better |
| overdue_skills (lower is better) | 48.0513 | 5.0971 | -42.9541 | [-43.7401, -42.1609] | B better |
| decay_loss (lower is better) | 0.0297 | 0.0155 | -0.0143 | [-0.0153, -0.0133] | B better |

**Primary metric (true_ability_gain):** B better.

Caveats: synthetic learners follow the model in `qa/sim/README.md`; results show how a change behaves under that model, not on real users. Confirm with a pre-registered live experiment (`qa/sim/experiments/`).
