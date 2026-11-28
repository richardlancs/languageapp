# Pre-registered live experiments

One file per experiment, `<yyyy-mm>-<name>.yaml`, merged before the experiment starts. Fields:

```yaml
name: selector-band-70-85
hypothesis: A wider success band raises mean mastery gain without lowering session completion.
arms:                       # arm = hash(user_id, name) mod len(arms); named EngineConfig YAML files
  - {name: control,   config: qa/sim/engine/control.yaml}
  - {name: candidate, config: qa/sim/engine/candidate.yaml}
primary_metric: mean_mastery_gain_14d
secondary_metrics: [session_completion_rate, reviews_per_day, success_rate]
guardrails: [session_completion_rate not lower by more than 2 points]
min_users_per_arm: 400
analysis: paired bootstrap, 95% interval, decided at the pre-set end date; no peeking
simulation_report: qa/sim/reports/<name>.md   # offline A/B run that motivated it
```
