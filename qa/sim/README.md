# Engine simulation and offline A/B (P2-QA-1)

`clearspeak-sim` (`crates/sim`) runs an item-selection policy against synthetic learners so an engine change
can be compared with the current engine before it ships. Everything is seeded and deterministic.

```sh
export PATH=$HOME/.cargo/bin:$PATH
# Baselines + default engine, all arms on the same learners
cargo run --release -p clearspeak-sim -- run --config qa/sim/configs/baseline.yaml \
  --policies random,fixed,engine --out qa/sim/reports/baseline.json --md qa/sim/reports/baseline.md
# Two arms, paired bootstrap CIs, report written to qa/sim/reports/<name>.{md,json}
cargo run --release -p clearspeak-sim -- ab --config qa/sim/configs/baseline.yaml \
  --a engine:qa/sim/engine/control.yaml --b engine:qa/sim/engine/candidate.yaml --name selector-band
```

Policies: `random`, `fixed` (fixed curriculum, 4 items per skill, repeats), `engine` (default `EngineConfig`),
`engine:<file.yaml>` (a partial `EngineConfig`; missing fields keep the production default). Overrides:
`--seed --learners --days --minutes --content`. The frozen form `--config X --out Y` also works (same as `run`).
Engine PRs: run `ab` with the base branch's config as A and the PR's as B, attach `qa/sim/reports/<name>.md`.

## Model (ground truth the policy never sees)

- Learner: a true ability per skill (probability of a correct production of a typical item). Start =
  `sigmoid(logit(L1 prior) + learner offset + noise)`, so skills the L1 profile marks as high-likelihood
  errors start low. Per-learner learning rate (lognormal around 0.10) and forgetting rate (around 0.30).
- Item: success probability = `sigmoid(logit(ability) - difficulty)`, difficulty from CEFR level and item kind.
  Every skill of the item is produced (or not) independently; the attempt succeeds if its primary skill does.
- Learning: after an attempt each skill gains `rate * weight * zone * (1 - ability)`, where `zone` peaks at a
  true success chance of about 0.7 (challenging but doable) and `weight` is 1 for the primary skill, 0.5 otherwise.
- Forgetting: gains decay toward the starting ability by `exp(-forgetting_rate * days / stability)`. Stability grows
  with practice, more when the skill was practised after some forgetting (spaced practice), little for massed practice.
- Scorer: a `ScoringResult` per attempt (phone scores, optional prosody) with verdicts flipped with probability
  `scorer_flip` and low-confidence verdicts with probability `scorer_low_confidence`. It goes through the engine's
  `extract_evidence` -> `apply_evidence` -> `schedule`, exactly like the backend would.
- Day: `minutes_per_day * 60 / seconds_per_attempt` attempts; a learner skips a day with chance `skip_day_prob`
  (same days in every arm). Random numbers are keyed by (seed, learner, day, attempt), so arms are paired.
- Placement: policies with `runs_placement` (the engine) start with the placement diagnostic; no learning happens in it.

## Metrics

| Metric | Meaning |
|---|---|
| true gain | change in true ability over the learner's weakest `focus_skills` (8) skills, measured at the end after forgetting (primary) |
| est. mastery gain | the engine's own `p_mastery` change over the same skills versus its prior (needs the real learner model) |
| success / in band | share of attempts that succeeded; share whose true success chance was inside `success_low..success_high` |
| reviews/day | attempts whose primary skill was last practised on an earlier day; days above `review_budget` count as over budget |
| overdue skills | practised skills whose true retention is below 0.85 at day end |
| decay loss | true ability lost since last practice, averaged over practised skills, at the end |
| placement | items answered, share that converged early, share of its focus skills that are among the learner's truly weakest |

A/B: per-learner paired differences (B minus A), percentile bootstrap 95% CI, "significant" if it excludes zero.
Primary metric: `true_ability_gain`. Do not read secondary metrics as wins when the primary is flat.

## Known limits

- Synthetic learners are a model, not users; use the report to reject bad changes and size effects, then confirm live.
- `est. mastery gain` and the engine arm are only meaningful with the real engine (on a stub branch they show a no-op engine).
- Skills are independent (no transfer between related skills), ability is a single number per skill (no per-item effects).
- The simulator loads skills, bank and L1 profiles itself (`content::World`); it does not call `SkillTable::load`.

Live A/B (`qa/sim/experiments/`): arm = hash(user_id, experiment) mod arms; pre-register hypothesis, metrics and
stopping rule before the first user is assigned.
