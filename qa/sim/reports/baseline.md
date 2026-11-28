# Simulation report: baseline

Settings: seed 42, 200 learners, 14 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Arm | True gain (95% CI) | Est. mastery gain | Success | In band | Reviews/day | Max/day | Days over budget | Overdue skills | Decay loss | Placement items |
|---|---|---|---|---|---|---|---|---|---|---|
| random | +0.115 (+0.108, +0.123) | +0.000 | 64.2% | 26.2% | 11.96 | 20 | 1845 | 31.29 | 0.019 | n/a |
| fixed_curriculum | +0.068 (+0.063, +0.073) | +0.000 | 73.0% | 31.8% | 1.04 | 3 | 0 | 34.12 | 0.060 | n/a |
| engine | +0.019 (+0.015, +0.024) | +0.000 | 93.6% | 7.1% | 3.68 | 4 | 0 | 0.81 | 0.011 | 20.0 |

True gain is the change in true ability over each learner's weakest skills, measured after forgetting at the end. Estimated mastery gain is the engine's own `p_mastery` change (zero while the engine learner model is a stub). Reviews are attempts on skills last practised on an earlier day. Overdue skills are practised skills whose true retention fell below 0.85. See `qa/sim/README.md` for the model.
