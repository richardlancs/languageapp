# Section brief: Infrastructure and DevOps

**Owner:** DevOps lead / DevOps agent
**Read first:** `docs/02-system-architecture.md`

## Mission

Make every service easy to build, test and run locally, and cheap and reliable to run in the cloud. GPU cost is our biggest line item; treat it as a product metric.

Nothing in this plan is deployed yet. Deploys to any environment happen only once the owning phase starts and with approval.

## Environments

| Env | Purpose | Notes |
|---|---|---|
| local | `docker compose up`: Postgres, Redis, NATS, MinIO (S3), scoring on CPU | CPU INT8 model for dev |
| staging | Full stack, one small GPU node, seeded content | Auto-deploy from `main` (from Phase 1) |
| production | Phase 3 | Regions: start with one Asia-Pacific region (for example Singapore or Tokyo) close to learners; add more by demand and data-residency needs |

## Hosting approach

- Containers (distroless images; Rust binaries are static or near-static). Kubernetes (managed) or a simpler container platform; decide in P0-OPS-1 by team size. Start simple.
- GPU inference: a dedicated node pool for the scoring service with autoscaling on queue depth and GPU utilisation. Evaluate cloud GPU providers on price per inference-hour; keep the ONNX/CUDA build portable.
- Managed Postgres, managed Redis, NATS in-cluster or managed, S3-compatible object storage with lifecycle rules (audio retention per security doc).
- CDN for web app and reference audio.
- IaC with Terraform/OpenTofu in `/infra`.

## CI/CD

- GitHub Actions: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `cargo deny check`, `sqlx prepare --check`, OpenAPI lint and contract tests, frontend lint/test/build, Docker build.
- Caching with `sccache` or `Swatinem/rust-cache`.
- Model artefacts versioned in object storage (or a model registry), referenced by version in config; never committed to git (use Git LFS only for small test fixtures).
- Branch protection on `main`: PR review + green CI.

## Observability

`tracing` + OpenTelemetry → metrics, logs, traces (Grafana stack or a hosted equivalent). Key dashboards: attempt latency by stage (matches the latency budget), scoring GPU utilisation and queue depth, error rates by code, LLM latency/cost, per-learner cost.

---

## Phase 0

### P0-OPS-1 Repo, CI, environments plan, secrets
Set up CI workflow, `.env.example`, `docker-compose.yml` for local, secrets strategy (cloud secret manager; nothing in git), cost model spreadsheet for GPU and LLM.
**Done:** CI green on PRs; `docker compose up` brings up dependencies.

## Phase 1

### P1-OPS-1 Staging
Staging environment with GPU scoring node, object storage, Postgres, Redis, NATS; one-command deploy to staging.
**Done:** a staging deploy of the core loop works end to end.

## Phase 3

### P3-OPS-1 Production readiness
Production environment, autoscaling, backups and restore drill, load test at 5× launch traffic, alerting and on-call runbooks, cost alarms.
**Done:** load test and restore drill pass; runbooks reviewed.
