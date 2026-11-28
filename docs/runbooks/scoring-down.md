# Scoring down or slow

Alerts: `ScoringDown`, `ScoringLatencyHigh`, `AttemptStageLatencyHigh`. Symptom: attempts end `failed`, API returns `scoring_unavailable`, or results take over 1.5 s.

Architecture: api-gateway -> edge (Caddy, gRPC-aware h2c balancer on the internal network, port 50050) -> N `scoring` replicas. The edge re-resolves the `scoring` DNS name every 5 s and skips replicas that fail to connect for 10 s.

## Diagnose
1. `scripts/prod.sh status`: how many `scoring` containers, are they `healthy`, memory near the limit (OOM kills restart them)?
2. Edge view: Grafana *scoring and attempts* panel "Scoring calls per second and failures". 5xx at the balancer with no healthy replica means all replicas are down; 5xx on a subset means one replica is bad.
3. Replica logs: `scripts/prod.sh logs scoring` (JSON). Common causes:
   - `MODEL_PATH` empty or wrong: scoring cannot load the model. Check `.env`/shell `MODEL_PATH`, `LEXICON_PATH`, and that the `.onnx.data` sidecar sits next to the model.
   - Out of memory: raise `SCORING_MEM`, lower `INFERENCE_THREADS`, or add replicas.
   - `SCORING_SHARED_SECRET` mismatch (gateway logs `Unauthenticated` from scoring): `infra/prod/secrets/scoring.env` and `gateway.env` must hold the same value; `scripts/prod.sh up` refuses to start otherwise. Rotate by editing both files and restarting `scoring` and `api-gateway`.
4. Slow rather than down: CPU saturated? Compare container CPU to its limit (`SCORING_CPUS`). Check whether the host is busy (`uptime`, other jobs): on this Mac the ML training job competes for cores.

## Fix
- Restart the unhealthy replica: `docker compose -f infra/docker-compose.prod.yml --profile prod up -d --force-recreate --no-deps scoring` (keeps the replica count only if you pass `--scale scoring=N`; use `scripts/prod.sh scale scoring N` afterwards).
- Add capacity: `scripts/prod.sh scale scoring 3`. This is the manual stand-in for autoscaling; the load test (`qa/load/README.md`) records what one replica sustains.
- Bad model or build: roll back, [rollback.md](rollback.md).
- While scoring is down the app keeps serving everything else; attempts fail fast (1.5 s) rather than hang. Say so in the status update.

## Verify
`ScoringDown` resolves, attempts reach `scored` (run `scripts/smoke_core_loop.py` against the stack or try one in the web app), p95 back under 1 s on the dashboard.
