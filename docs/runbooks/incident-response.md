# Incident response

## Severity
| Level | Meaning | Response |
|---|---|---|
| SEV1 | Learners cannot sign in or submit attempts, data loss or exposure | Page now; stop other work |
| SEV2 | Degraded: p95 over budget, one feature (conversation, reports) down, elevated errors | Respond within 30 min |
| SEV3 | Cosmetic or single-user | Ticket |

Suspected data exposure is always SEV1: follow `docs/security/` (DSAR runbook and threat model) and tell the data owner.

## First 15 minutes
1. **Confirm.** `scripts/prod.sh status`: any container not `healthy` or restarting? `curl --cacert <ca> https://localhost:8443/healthz`.
2. **Look.** Grafana (`http://127.0.0.1:3300`, folder Clearspeak): *request latency* for p95 and status mix, *errors, queues, resources* for 5xx ratio, container CPU/memory, Postgres connections. Prometheus alerts: `http://127.0.0.1:9091/alerts`.
3. **Find the cause class.**
   - 502/503 at the edge, gateway container restarting: `scripts/prod.sh logs api-gateway`; usually config, Postgres or a bad deploy -> [rollback.md](rollback.md).
   - Attempts failing or slow, scoring 5xx: [scoring-down.md](scoring-down.md).
   - Slow everything, many connections: [db-full.md](db-full.md).
   - Started right after a deploy: [rollback.md](rollback.md) first, investigate afterwards.
4. **Logs.** Grafana Explore, Loki: `{service="api-gateway"} |= "ERROR"`; filter by `request_id` (every problem response carries one). Traces: Explore, Tempo, search by `service.name`.
5. **Mitigate before fixing.** Roll back, restart a single service (`docker compose -f infra/docker-compose.prod.yml --profile prod restart <svc>`), scale scoring (`scripts/prod.sh scale scoring N`).
6. **Communicate.** Post the severity, impact, what you are doing and the next update time; update at least every 30 minutes for SEV1.

## After
Write a short blameless review within 2 working days: timeline, impact, cause, what detected it, what would have detected it sooner, follow-ups. Add or tune an alert if detection was late.

## Facts worth knowing
- The gateway applies migrations at start; a failing migration keeps it unhealthy. Migrations are forward-only: roll back the image, not the schema (see rollback).
- Scoring has a 1.5 s hard timeout; the learner then sees `scoring_unavailable` and retries.
- Rate limits are in the gateway process (login, register, attempts per user). A burst of `429` is usually one client, not an outage.
- Secrets are in `infra/prod/secrets/*.env`; never paste them into tickets or chat.
