# qa/

| Dir | What | Runs in CI |
|---|---|---|
| `contract/` | Redocly lint (CI `openapi` job) + Schemathesis against a live api-gateway | job `contract` |
| `e2e/` | Core loop over HTTP + WebSocket (register, upload WAV, `attempt.result` within 1.5 s) | job `e2e` (fake scorer) |
| `regression/` | 60 fixed speechocean762 utterances: phone F1/AUC and per-utterance drift | job `regression` (model-free parts; model part skips) |
| `benchmark/`, `annotation/` | benchmark-v0 design and labelling guidelines (P0-QA-1) | no |

Python deps: `pip install -r qa/requirements.txt`. Everything needs `cargo build --release -p clearspeak-api-gateway -p clearspeak-seed [-p clearspeak-scoring]`.

## Contract tests (`qa/contract/run.sh`)

Starts Postgres-backed api-gateway (in-memory blob store, `S3_ENDPOINT` unset), the fake gRPC scorer
(`qa/e2e/fake_scorer.py`, stubs generated from `proto/scoring.proto`), seeds `content/bank`, registers one
consented learner and runs Schemathesis (deterministic, `--max-examples 50`) with that bearer token.

Covered: `POST /v1/auth/register`, `POST /v1/auth/login`, `GET|PATCH /v1/me`, `GET /v1/items`, `GET /v1/items/{id}`,
`POST /v1/attempts` (JSON and multipart), `GET /v1/attempts/{id}`, `POST /v1/attempts/{id}/upload-complete`;
phases examples, coverage, fuzzing and stateful. Checks: all, except `ignored_auth` (a fixed token is injected, unauthenticated
access is covered by the Rust handler tests and the e2e) and `positive_data_acceptance` (semantic rules such as duplicate
consents, opaque cursors, undecodable audio legitimately reject schema-valid input).
Not covered: logout, OAuth, `/v1/ws` (covered by e2e against `ws-messages.schema.json`), progress, config.

`qa/contract/baseline.json` records known failures so CI is green but regressions fail. Currently accepted (change requests):
1. `GET /v1/items`, `/v1/items/{id}`: `ItemMeta.contrast.b` is `null` for single-phone contrasts (e.g. `{"a":"T","b":null,"position":"coda"}`), which the schema's `oneOf` rejects. Fix the schema or the data.
2. `POST /v1/auth/login`, `/v1/auth/register`: 415 on a missing/wrong Content-Type is undocumented.
3. `PATCH /v1/me`, `POST /v1/attempts`: negative-data cases accepted (200) or answered 413 where 4xx other than documented is expected.
Update after fixing: `BASELINE_UPDATE=1 qa/contract/run.sh`.

## End to end (`qa/e2e/run.sh`)

Brings up scorer + gateway on a scratch database, seeds, runs `core_loop.py`. Validates every HTTP body against
`openapi.yaml` and every WebSocket frame against `ws-messages.schema.json`.
* CI / `--fake`: fake scorer; asserts lifecycle `uploaded -> scoring -> scored -> attempt.result`, schemas, latency <= 1500 ms; then restarts the scorer failing and asserts the attempt ends `failed` with an `AttemptFailure`.
* Local with `CLEARSPEAK_ML_DIR`: real `scoring` binary and model, so762 clip `000030012`, same assertions, plus the presigned-PUT flow when `S3_ENDPOINT` is set.

```sh
S3_ENDPOINT=http://127.0.0.1:8333 S3_ACCESS_KEY_ID=devkey S3_SECRET_ACCESS_KEY=devsecret \
S3_BUCKET_AUDIO=content-reference-dev S3_BUCKET_REFERENCE=content-reference-dev \
CLEARSPEAK_ML_DIR=~/languageapp-phase0-speech-ai/ml PY=path/to/venv/bin/python qa/e2e/run.sh
```
(The dev SeaweedFS has no free volumes for new buckets, so reuse `content-reference-dev`.)

## Scoring regression (`qa/regression/`)

`run.py` scores `utterances.jsonl` (60 test-split utterances, seed 762: 30 with a human-flagged phone, 30 without)
with `target/release/scoring score`, then checks phone-level error-detection F1/precision/recall/AUC against the so762
labels and per-utterance drift of `overall_0_100` and word scores against the recorded values. All limits are in
`thresholds.yaml`. Baseline with the threshold classifier: F1 0.392, P 0.354, R 0.438, AUC 0.873.
After a model/classifier change: `run.py --update-expected`, review the diff, raise the floors.
CI runs the model-free parity tests (`cargo test -p clearspeak-speech -p clearspeak-mdd`) and the regression script, which prints SKIP.
