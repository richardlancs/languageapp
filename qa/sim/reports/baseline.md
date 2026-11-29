# Simulation report: baseline

Settings: seed 42, 200 learners, 14 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Arm | True gain (95% CI) | Est. mastery gain | Success | In band | Reviews/day | Max/day | Days over budget | Overdue skills | Decay loss | Placement items |
|---|---|---|---|---|---|---|---|---|---|---|
| random | +0.109 (+0.102, +0.116) | +0.035 | 61.9% | 23.4% | 11.96 | 20 | 1845 | 30.36 | 0.018 | n/a |
| fixed_curriculum | +0.061 (+0.056, +0.066) | +0.043 | 71.7% | 28.6% | 1.04 | 3 | 0 | 32.96 | 0.061 | n/a |
| engine | +0.183 (+0.169, +0.197) | +0.084 | 83.6% | 17.8% | 3.96 | 8 | 0 | 4.74 | 0.021 | 13.3 |

True gain is the change in true ability over each learner's weakest skills, measured after forgetting at the end. Estimated mastery gain is the engine's own `p_mastery` change (zero while the engine learner model is a stub). Reviews are attempts on skills last practiced on an earlier day. Overdue skills are practiced skills whose true retention fell below 0.85. See `qa/sim/README.md` for the model.
