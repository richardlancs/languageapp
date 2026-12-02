# qa/

| Dir | What | Runs in CI |
|---|---|---|
| `contract/` | Redocly lint (CI `openapi` job) + Schemathesis against a live api-gateway | job `contract` |
| `e2e/` | Core loop over HTTP + WebSocket (register, upload WAV, `attempt.result` within 1.5 s) | job `e2e` (fake scorer) |
| `regression/` | 60 fixed speechocean762 utterances: phone F1/AUC and per-utterance drift | job `regression` (model-free parts; model part skips) |
| `launch/` | P3-QA-1 launch test plan, bug bar, exploratory charters, bug list, suite results | no |
| `a11y/` | axe-core WCAG 2.1 AA scan of every web/app route (mock) and web/site page, keyboard notes, `report.md` | no (manual) |
| `browsers/` | cross-browser/device matrix with what was actually tested | no |
| `benchmark/`, `annotation/` | benchmark-v0 design and labelling guidelines (P0-QA-1) | no |

Testing the web app's PWA/offline mode (the service worker is off in dev) and running the dev server on a
port that is not in `CORS_ALLOWED_ORIGINS`: see `web/app/README.md` ("Testing the PWA and offline mode",
"Dev on a different port"). In short: `VITE_ENABLE_SW=1 pnpm dev`, or `pnpm build && pnpm preview`.

Python deps: `pip install -r qa/requirements.txt`. Everything needs `cargo build --release -p clearspeak-api-gateway -p clearspeak-seed [-p clearspeak-scoring]`.

## Contract tests (`qa/contract/run.sh`)

Starts Postgres-backed api-gateway (in-memory blob store, `S3_ENDPOINT` unset), the fake gRPC scorer
(`qa/e2e/fake_scorer.py`, stubs generated from `proto/scoring.proto`), seeds `content/bank`, registers one
consented learner and runs Schemathesis (deterministic, `--max-examples 50`) with that bearer token.

Covered: `POST /v1/auth/register`, `POST /v1/auth/login`, `GET|PATCH /v1/me`, `GET /v1/items`, `GET /v1/items/{id}`,
`POST /v1/attempts` (JSON and multipart), `GET /v1/attempts/{id}`, `POST /v1/attempts/{id}/upload-complete`,
`GET /v1/attempts/{id}/prosody|coach`, `/v1/sessions` (start, get, next, skip, end), `/v1/placement` (start, get, answers),
`/v1/progress/summary|skills|skills/{skill_id}/history|activity` (from OpenAPI 1.1.0-draft.1; coach `LLM_PROVIDER=fake`);
phases examples, coverage, fuzzing and stateful. Checks: all, except `ignored_auth` (a fixed token is injected, unauthenticated
access is covered by the Rust handler tests and the e2e) and `positive_data_acceptance` (semantic rules such as duplicate
consents, opaque cursors, undecodable audio legitimately reject schema-valid input).
Not covered: logout, OAuth, `/v1/ws` (covered by e2e against `ws-messages.schema.json`), config.

`qa/contract/baseline.json` records known failures so CI is green but regressions fail. It is empty as of OpenAPI 1.0.0-draft.4 (the contrast, 415, negative-data and cursor findings were fixed in the spec or the gateway).
Update after fixing: `BASELINE_UPDATE=1 qa/contract/run.sh`.

## End to end (`qa/e2e/run.sh`)

Brings up scorer + gateway on a scratch database, seeds, runs `core_loop.py`. Validates every HTTP body against
`openapi.yaml` and every WebSocket frame against `ws-messages.schema.json`.
* CI / `--fake`: fake scorer; asserts lifecycle `uploaded -> scoring -> scored -> attempt.result`, schemas, latency <= 1500 ms; then restarts the scorer failing and asserts the attempt ends `failed` with an `AttemptFailure`.
* Local with `CLEARSPEAK_ML_DIR`: real `scoring` binary and model, so762 clip `000030012`, same assertions, plus the presigned-PUT flow when `S3_ENDPOINT` is set.

```sh
S3_ENDPOINT=http://127.0.0.1:8333 S3_ACCESS_KEY_ID=$S3_ACCESS_KEY_ID S3_SECRET_ACCESS_KEY=$S3_SECRET_ACCESS_KEY \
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
