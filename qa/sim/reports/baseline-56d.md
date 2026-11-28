# Simulation report: long

Settings: seed 42, 200 learners, 56 days, 10 min/day (30 s per attempt), L1 mix hi:1 ja:1 ko:1 vi:1 yue:1 zh:1, skip-day chance 0.1, review budget 10/day, target success band 0.7-0.85.

| Arm | True gain (95% CI) | Est. mastery gain | Success | In band | Reviews/day | Max/day | Days over budget | Overdue skills | Decay loss | Placement items |
|---|---|---|---|---|---|---|---|---|---|---|
| random | +0.351 (+0.338, +0.365) | +0.000 | 72.2% | 28.5% | 14.89 | 20 | 9440 | 24.21 | 0.013 | n/a |
| fixed_curriculum | +0.270 (+0.258, +0.282) | +0.000 | 72.6% | 32.6% | 4.15 | 8 | 0 | 49.39 | 0.029 | n/a |
| engine | +0.030 (+0.024, +0.037) | +0.000 | 97.1% | 2.5% | 3.92 | 4 | 0 | 0.20 | 0.002 | 20.0 |

True gain is the change in true ability over each learner's weakest skills, measured after forgetting at the end. Estimated mastery gain is the engine's own `p_mastery` change (zero while the engine learner model is a stub). Reviews are attempts on skills last practised on an earlier day. Overdue skills are practised skills whose true retention fell below 0.85. See `qa/sim/README.md` for the model.
