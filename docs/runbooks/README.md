# Runbooks

Operational procedures for the local production-like stack (`infra/docker-compose.prod.yml`,
`scripts/prod.sh`). Real cloud production, pagers and on-call rotations are decisions for a person; the
steps here translate directly (replace `docker compose` with the platform's equivalent).

| Runbook | Use when |
|---|---|
| [incident-response.md](incident-response.md) | Any page: triage, severity, communication, first 15 minutes |
| [scoring-down.md](scoring-down.md) | `ScoringDown`, `ScoringLatencyHigh`, attempts failing with `scoring_unavailable` |
| [db-full.md](db-full.md) | `PostgresDatabaseLarge`, `PostgresConnectionsHigh`, disk or volume exhausted |
| [rollback.md](rollback.md) | A deploy made things worse |
| [backup-restore.md](backup-restore.md) | Taking backups, the restore drill, a real restore |
| [observability.md](observability.md) | Where to look (Grafana, Prometheus, Loki, Tempo); wiring telemetry into a binary; scaling |

Every alert in `infra/observability/rules/clearspeak.rules.yml` names its runbook in the `runbook`
annotation. Status of this set: written by the ops branch, exercised locally only (the restore drill and
the load test were run; the incident steps were not rehearsed by a person). Review before launch.
