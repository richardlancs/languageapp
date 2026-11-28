# Infrastructure

Nothing here is deployed. No cloud accounts or resources exist yet. This folder holds the local dev stack and the plan.

## Local development

Use the scripts; see `docs/runbook-local.md`.

```sh
scripts/dev.sh up        # deps in Docker, scoring + api-gateway + web natively
scripts/staging.sh up    # everything as release containers (local staging stand-in)
```

Compose profiles in `infra/docker-compose.yml`: `deps` (Postgres 16, SeaweedFS S3 plus bucket creation, Redis, NATS), `app` and `staging` (adds scoring, api-gateway, web). Host ports are offset (Postgres 55432, S3 18333) so they never clash with a local Postgres on 5432 or a dev SeaweedFS on 8333. Images are built from `infra/docker/`; models are mounted, never baked in.

## Local production-like stack (P3-OPS-1)

`infra/docker-compose.prod.yml` is a standalone compose file (do not combine it with `docker-compose.yml`), driven by `scripts/prod.sh`:

```sh
scripts/prod.sh up                # secrets, release images, TLS edge, observability; waits for healthy
scripts/prod.sh scale scoring 3   # manual "autoscaling": replicas behind the edge's gRPC balancer
scripts/backup.sh && scripts/restore-drill.sh
qa/load/run.sh fake               # 250-learner load test (see qa/load/README.md)
```

Edge: Caddy with its own local CA (`https://localhost:8443`), security headers, client IP headers, a private h2c listener that balances scoring calls. Scoring sits on an internal-only network. Secrets come from `infra/prod/secrets/*.env` (git-ignored, generated). Observability (`infra/observability/`): OpenTelemetry collector, Prometheus with alert rules, Grafana dashboards, Loki and Tempo, all on 127.0.0.1. Runbooks: `docs/runbooks/`.

## Environments

| Env | Purpose | Hosting | Deploy |
|---|---|---|---|
| local | Developer machine | docker compose (this folder) | manual |
| dev | Optional shared sandbox; only if the team needs one | Small container platform, no GPU | Not planned for Phase 0 |
| staging | Full stack, one small GPU node, seeded content | Decide in P1-OPS-1 (managed Kubernetes vs simpler container platform; start simple) | Auto from `main` (Phase 1) |
| prod | Phase 3, one Asia-Pacific region first | As staging, autoscaled | Manual approval |

IaC (Terraform/OpenTofu) will live in `infra/` from Phase 1.

## Secrets strategy

- Nothing secret in git. `.env*` is git-ignored except `.env.example`, which lists variable names only.
- Local: developer-generated dev-only values in `.env`.
- dev/staging/prod: a cloud secret manager (AWS Secrets Manager, GCP Secret Manager or equivalent), injected at runtime into containers. Separate secrets and separate IAM per environment; least privilege per service.
- CI: GitHub Actions secrets or OIDC federation to the cloud (no long-lived cloud keys). The Phase 0 CI needs no secrets.
- LLM/TTS keys: per-environment, with spend limits set at the provider; rotate on a schedule and on any suspected leak.
- Model weights are never committed (`.gitignore` blocks common weight extensions); they are versioned in object storage and referenced by `MODEL_VERSION`.
- Enable GitHub secret scanning and push protection on the repo.

## CI

`.github/workflows/ci.yml` runs on pull requests and pushes to `main`. Jobs are skipped when their inputs do not exist yet: Rust (fmt, clippy `-D warnings`, test, cargo-deny) needs a root `Cargo.toml`; OpenAPI lint needs `openapi/openapi.yaml`; content validation (YAML/JSON parse) needs `content/`. The `ci-ok` job is the single check to require in branch protection. Actions are pinned to major versions.

CI also runs the web job (pnpm install/typecheck/lint/test/build), a Postgres service for `cargo test`, compose validation and no-push Docker builds. Later: `sqlx prepare --check`, contract tests.

## Cost model

`infra/cost-model.csv` is a monthly estimate. Every row has a `price_status`: `ASSUMPTION` means a placeholder that has not been checked against a provider price list (a pricing page to verify is given where known); `FACT` means verified. At the time of writing no prices are verified, so treat totals as order-of-magnitude only. Before committing to a provider (P1-OPS-1), replace each assumption with a sourced price (URL plus date) and recompute `monthly_usd`.

Key lever: the GPU line dominates, so staging runs business hours only and prod autoscales on queue depth; also track LLM cost per active learner.
