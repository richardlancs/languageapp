# Selector tuning sweep (train seed 42, 60 learners)

Exploration runs for the selector-tuning change. Arms are partial `EngineConfig` YAML (shown below); `control` = the old defaults (band 0.70-0.85, new_per_review 3). The chosen arm is **c1** (band 0.35-0.55 on the predicted-success scale, new_per_review 4), now the engine default. Confirmation on seed 7 with 200 learners: `../selector-tuning-*-seed7.md`, `../engine-tuned-vs-*-seed7.md`.

Reproduce: `cargo run --release -p clearspeak-sim -- run --config qa/sim/configs/<long|baseline>.yaml --learners 60 --policies random,fixed,engine:<arm.yaml>,...`

## Arms

- `control`: the defaults at the time (band 0.70-0.85, new_per_review 3); file `old-defaults.yaml`
- `b1`: success_low: 0.55 success_high: 0.70  (selector)
- `b2`: success_low: 0.45 success_high: 0.60  (selector)
- `b3`: success_low: 0.30 success_high: 0.50  (selector)
- `b35`: success_low: 0.35 success_high: 0.55  (selector)
- `b3n`: success_low: 0.30 success_high: 0.45  (selector)
- `b25`: success_low: 0.25 success_high: 0.45  (selector)
- `b4`: success_low: 0.20 success_high: 0.40  (selector)
- `r1`: new_per_review: 1  (selector)
- `r2`: new_per_review: 2  (selector)
- `f6`: max_focus_skills: 6  (selector)
- `run2`: max_same_skill_run: 2  (selector)
- `ret90`: desired_retention: 0.9  (scheduler)
- `k2`: prior_strength: 2.0  (learner)
- `b3r4`: success_low: 0.30 success_high: 0.50 new_per_review: 4  (selector)
- `b3f6`: success_low: 0.30 success_high: 0.50 max_focus_skills: 6  (selector)
- `c1`: success_low: 0.35 success_high: 0.55 new_per_review: 4  (selector)
- `c2`: success_low: 0.35 success_high: 0.55 max_focus_skills: 6  (selector)
- `c3`: success_low: 0.35 success_high: 0.55 new_per_review: 4 max_focus_skills: 6  (selector)
- `c4`: success_low: 0.40 success_high: 0.55  (selector)

## 56 days (qa/sim/configs/long.yaml)

| Arm | True gain (95% CI) | Est. mastery gain | Success | In band | Reviews/day | Max/day | Days over budget |
|---|---|---|---|---|---|---|---|
| random | +0.353 (+0.328, +0.376) | +0.122 | 70.9% | 26.5% | 14.91 | 20 | 2853 |
| engine:control | +0.336 (+0.302, +0.368) | +0.186 | 89.6% | 11.9% | 4.20 | 8 | 0 |
| engine:b1 | +0.353 (+0.321, +0.381) | +0.187 | 88.9% | 12.7% | 4.50 | 10 | 0 |
| engine:b2 | +0.445 (+0.414, +0.476) | +0.219 | 85.5% | 17.5% | 5.33 | 10 | 0 |
| engine:b3 | +0.496 (+0.464, +0.526) | +0.209 | 78.3% | 24.4% | 6.56 | 13 | 20 |
| engine:r1 | +0.328 (+0.295, +0.359) | +0.184 | 89.3% | 12.6% | 4.50 | 10 | 0 |
| engine:r2 | +0.348 (+0.315, +0.377) | +0.187 | 89.5% | 12.0% | 4.32 | 9 | 0 |
| engine:f6 | +0.355 (+0.322, +0.385) | +0.194 | 88.6% | 13.2% | 4.19 | 8 | 0 |
| engine:run2 | +0.341 (+0.311, +0.370) | +0.189 | 89.4% | 12.1% | 4.33 | 8 | 0 |
| engine:ret90 | +0.335 (+0.304, +0.364) | +0.184 | 89.8% | 11.5% | 4.50 | 9 | 0 |
| engine:k2 | +0.339 (+0.306, +0.371) | +0.191 | 89.1% | 12.6% | 4.34 | 8 | 0 |
| random | +0.353 (+0.328, +0.376) | +0.122 | 70.9% | 26.5% | 14.91 | 20 | 2853 |
| fixed_curriculum | +0.255 (+0.232, +0.278) | +0.115 | 74.5% | 26.3% | 4.61 | 8 | 0 |
| engine:control | +0.336 (+0.302, +0.368) | +0.186 | 89.6% | 11.9% | 4.20 | 8 | 0 |
| engine:b35 | +0.488 (+0.452, +0.522) | +0.219 | 81.0% | 21.9% | 6.02 | 13 | 9 |
| engine:b3 | +0.496 (+0.464, +0.526) | +0.209 | 78.3% | 24.4% | 6.56 | 13 | 20 |
| engine:b3n | +0.491 (+0.460, +0.522) | +0.200 | 76.9% | 24.4% | 6.73 | 12 | 18 |
| engine:b25 | +0.488 (+0.459, +0.515) | +0.191 | 75.6% | 22.1% | 6.61 | 11 | 9 |
| engine:b4 | +0.492 (+0.464, +0.519) | +0.186 | 72.4% | 20.7% | 6.70 | 12 | 10 |
| engine:b3r4 | +0.483 (+0.449, +0.517) | +0.206 | 78.7% | 23.1% | 6.30 | 12 | 11 |
| engine:b3f6 | +0.502 (+0.470, +0.532) | +0.212 | 77.8% | 24.7% | 6.60 | 12 | 21 |
| engine:b35 | +0.488 (+0.452, +0.522) | +0.219 | 81.0% | 21.9% | 6.02 | 13 | 9 |
| engine:c1 | +0.494 (+0.459, +0.527) | +0.224 | 81.5% | 21.7% | 5.75 | 10 | 0 |
| engine:c2 | +0.501 (+0.464, +0.535) | +0.226 | 80.6% | 23.4% | 6.01 | 12 | 3 |
| engine:c3 | +0.496 (+0.458, +0.531) | +0.225 | 81.0% | 22.3% | 5.74 | 12 | 6 |
| engine:c4 | +0.488 (+0.454, +0.519) | +0.226 | 82.7% | 20.8% | 5.71 | 11 | 1 |

## 14 days (qa/sim/configs/baseline.yaml)

| Arm | True gain (95% CI) | Est. mastery gain | Success | In band | Reviews/day | Max/day | Days over budget |
|---|---|---|---|---|---|---|---|
| random | +0.103 (+0.091, +0.115) | +0.034 | 63.0% | 24.3% | 12.02 | 20 | 558 |
| fixed_curriculum | +0.059 (+0.051, +0.068) | +0.044 | 72.8% | 28.5% | 1.05 | 3 | 0 |
| engine:control | +0.187 (+0.162, +0.211) | +0.090 | 83.8% | 17.9% | 3.94 | 8 | 0 |
| engine:b35 | +0.251 (+0.223, +0.277) | +0.105 | 73.5% | 25.4% | 4.57 | 9 | 0 |
| engine:b3 | +0.279 (+0.248, +0.308) | +0.110 | 68.2% | 29.9% | 4.98 | 10 | 0 |
| engine:b3n | +0.287 (+0.257, +0.317) | +0.108 | 64.9% | 30.2% | 5.19 | 11 | 1 |
| engine:b25 | +0.289 (+0.259, +0.317) | +0.103 | 62.4% | 29.8% | 5.26 | 10 | 0 |
| engine:b4 | +0.295 (+0.267, +0.323) | +0.101 | 56.4% | 21.9% | 5.48 | 11 | 1 |
| engine:b3r4 | +0.272 (+0.242, +0.300) | +0.110 | 68.7% | 29.1% | 4.79 | 9 | 0 |
| engine:b3f6 | +0.288 (+0.258, +0.319) | +0.116 | 67.9% | 29.8% | 4.92 | 10 | 0 |
| engine:b35 | +0.251 (+0.223, +0.277) | +0.105 | 73.5% | 25.4% | 4.57 | 9 | 0 |
| engine:c1 | +0.252 (+0.223, +0.280) | +0.104 | 74.4% | 25.8% | 4.46 | 9 | 0 |
| engine:c2 | +0.268 (+0.240, +0.296) | +0.113 | 73.7% | 25.0% | 4.43 | 8 | 0 |
| engine:c3 | +0.267 (+0.238, +0.294) | +0.112 | 74.1% | 25.1% | 4.22 | 9 | 0 |
| engine:c4 | +0.233 (+0.206, +0.258) | +0.103 | 76.9% | 25.2% | 4.43 | 10 | 0 |
