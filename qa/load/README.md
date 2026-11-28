# Load test (P3-OPS-1)

k6 (Docker image `grafana/k6`, tool only) against the local prod stack. Assumed launch traffic (a
placeholder until a person sets it, `docs/phase3-plan.md` item 15): 50 concurrent learners at peak,
2.5 scored read attempts/s. The test runs **5x**: 250 virtual learners, about 12.5 attempts/s.

```sh
qa/load/run.sh fake      # fake scoring (qa/e2e/fake_scorer.py, 120 ms per call): gateway, edge, DB, storage
qa/load/run.sh real      # real scoring and model: MODEL_PATH=... LEXICON_PATH=... qa/load/run.sh real
qa/load/run.sh down
```

`run.sh` starts the prod stack, seeds the content bank, creates the learners by SQL
(`seed_users.py`: the gateway limits registration to 10 per hour per IP), runs k6 on the compose
network, samples container CPU/memory every 20 s and writes `qa/load/out/<mode>-<time>/`
(`summary.json`, `k6.log`, `stats.txt`, `conditions.txt`; git-ignored).

Each learner loops: `GET /v1/me`, `GET /v1/items`, multipart `POST /v1/attempts`, poll
`GET /v1/attempts/{id}` until scored (this POST-to-scored time is `attempt_result_ms`, the
user-visible latency), `GET /v1/progress/summary`, think about 17 s. Thresholds (the plan's pass
criteria): `attempt_result_ms` p95 < 1500, `http_req_failed` < 0.5%.

Not covered here: WebSocket free-speech streams (25 at 5x) and conversations (15 at 5x). Their
endpoints belong to `phase3/streaming` and are not in this branch's images; extend `k6/` with a
`k6/experimental/websockets` scenario at integration. The "concurrent conversations under the 2.5 s
turn budget" real-model number likewise needs the integrated ASR, LLM and TTS stack.

Results are in `RESULTS.md`.
