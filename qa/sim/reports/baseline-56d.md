# Simulation report: long

Settings: seed 42, 200 learners, 56 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Arm | True gain (95% CI) | Est. mastery gain | Success | In band | Reviews/day | Max/day | Days over budget | Overdue skills | Decay loss | Placement items |
|---|---|---|---|---|---|---|---|---|---|---|
| random | +0.362 (+0.348, +0.377) | +0.118 | 70.3% | 26.6% | 14.89 | 20 | 9440 | 23.56 | 0.013 | n/a |
| fixed_curriculum | +0.273 (+0.260, +0.286) | +0.113 | 73.7% | 26.5% | 4.61 | 8 | 0 | 47.49 | 0.030 | n/a |
| engine | +0.344 (+0.326, +0.363) | +0.177 | 89.4% | 12.1% | 4.27 | 9 | 0 | 4.13 | 0.021 | 13.3 |

True gain is the change in true ability over each learner's weakest skills, measured after forgetting at the end. Estimated mastery gain is the engine's own `p_mastery` change (zero while the engine learner model is a stub). Reviews are attempts on skills last practiced on an earlier day. Overdue skills are practiced skills whose true retention fell below 0.85. See `qa/sim/README.md` for the model.
