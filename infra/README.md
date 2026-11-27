# Infrastructure

Nothing here is deployed. No cloud accounts or resources exist yet. This folder holds the local dev stack and the plan.

## Local development

Requires Docker with the Compose plugin (not installed on the author's Mac as of Phase 0; this file has not been run).

```sh
cp .env.example .env        # then fill in dev-only values (see below)
docker compose --env-file .env -f infra/docker-compose.yml up -d
docker compose -f infra/docker-compose.yml ps    # all services should become "healthy"
```

Services (bound to 127.0.0.1 only): Postgres 16, Redis 7, NATS 2.10 with JetStream, SeaweedFS S3 gateway on 8333 (replaces MinIO, whose images are no longer published). Data lives in named volumes; `docker compose ... down -v` wipes it.

Example dev values for `.env` (invent your own; never reuse real credentials):
`DATABASE_URL=postgres://<user>:<pw>@localhost:5432/<db>`, `REDIS_URL=redis://localhost:6379`, `NATS_URL=nats://localhost:4222`, `S3_ENDPOINT=http://localhost:8333`, `S3_FORCE_PATH_STYLE=true`. Create the S3 buckets named in `S3_BUCKET_*` with any S3 client, e.g. `aws --endpoint-url http://localhost:8333 s3 mb s3://<bucket>`.

The scoring service (CPU INT8 model) is added to the compose file once it exists (Phase 1).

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

Later additions (per the brief): `sqlx prepare --check`, frontend lint/test/build, Docker build, contract tests.

## Cost model

`infra/cost-model.csv` is a monthly estimate. Every row has a `price_status`: `ASSUMPTION` means a placeholder that has not been checked against a provider price list (a pricing page to verify is given where known); `FACT` means verified. At the time of writing no prices are verified, so treat totals as order-of-magnitude only. Before committing to a provider (P1-OPS-1), replace each assumption with a sourced price (URL plus date) and recompute `monthly_usd`.

Key lever: the GPU line dominates, so staging runs business hours only and prod autoscales on queue depth; also track LLM cost per active learner.
