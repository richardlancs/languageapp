# Observability and scaling

## Where things are (local)
| What | URL | Notes |
|---|---|---|
| Grafana | http://127.0.0.1:3300 | user `admin`, password in `infra/prod/secrets/grafana.env`; folder Clearspeak: request latency, scoring and attempts, errors/queues/resources |
| Prometheus | http://127.0.0.1:9091 | targets, alerts (`/alerts`), rules in `infra/observability/rules/` |
| Loki, Tempo | via Grafana Explore | logs from every container (Alloy), traces from OTLP |
| OTLP | 127.0.0.1:4317 (gRPC), 4318 (HTTP) | for binaries run on the host |
| Mailpit, stripe-mock | http://127.0.0.1:8026, :12112 | test doubles |

Start only the observability stack beside `scripts/dev.sh`: `docker compose -f infra/docker-compose.prod.yml --profile observability up -d` (needs `scripts/prod.sh init-secrets` first).

## What is live without code changes
Edge metrics (Caddy): request rate, latency histograms and status for the public site (`server="public"`) and for every gateway-to-scoring call (`server="scoring"`); container CPU and memory (collector `docker_stats`); Postgres and NATS exporters; all container logs. Alerts `ApiHighErrorRate`, `ApiDown`, `ScoringDown`, `ScoringLatencyHigh`, `ApiLatencyHigh`, Postgres and container alerts run on these.

## What needs the binaries wired (change requests)
Application series (`clearspeak_*`: per-route latency, stage budget, attempts, error codes, LLM latency, ASR/TTS real-time factor, queue lag) appear once each binary does:
```rust
let _telemetry = clearspeak_telemetry::init("api-gateway")?;   // first line of main, inside tokio
```
and the gateway adds `clearspeak-telemetry = { workspace = true, features = ["axum"] }` and
`.layer(axum::middleware::from_fn(clearspeak_telemetry::metrics::http_metrics))` on its router, then calls the `record_*` helpers in `clearspeak_telemetry::metrics` at the attempt, scoring, error and LLM sites (metric names and labels are documented in that module). The compose prod profile already sets `LOG_FORMAT=json`, `METRICS_ADDR=0.0.0.0:9464` and `OTEL_EXPORTER_OTLP_ENDPOINT=http://otel-collector:4317`, so no environment changes are needed. Prometheus scrapes `api-gateway:9464` and `scoring:9464` per replica (the two targets show `down` until wired). Verify the pipeline without the binaries: `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4317 METRICS_ADDR=127.0.0.1:9464 cargo run -p clearspeak-telemetry --example demo`, then search service `telemetry-demo` in Tempo.

Client IPs: the gateway keys rate limits on the TCP peer, which behind the edge is the proxy for every learner. The edge sets `X-Real-IP` and `X-Forwarded-For`, and the compose file passes `TRUSTED_PROXY_CIDRS=172.31.250.0/24`; the gateway must trust those headers only from that range (security finding F-09). Until it does, per-IP limits (register, login) are shared by all users in this profile.

## Alerts
Alerts fire in Prometheus and show in Grafana. There is no Alertmanager or pager: routing to a person is a launch decision (email, chat, on-call tool). When chosen, add Alertmanager with a route per `severity` label (`page`, `ticket`) and keep the `runbook` annotation in the message.

## Scaling (manual, replaces autoscaling locally)
- Scoring is stateless: `scripts/prod.sh scale scoring 3`. The edge balances each gRPC call across replicas (least connections), re-resolving DNS every 5 s. The Docker VM has limited CPU and memory; replicas share them (`SCORING_CPUS`, `SCORING_MEM`, `INFERENCE_THREADS` set the per-replica share).
- api-gateway is **not** safe to scale beyond one instance yet: rate limits and the WebSocket hub are in process (security finding F-09). A Redis-backed limiter and a shared hub (or sticky routing) come first.
- Postgres, NATS, S3 are single instances here; real deployments use managed services.
- Capacity numbers and the traffic assumptions are in `qa/load/README.md`.
