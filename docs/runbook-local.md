# Local runbook

Everything runs on this Mac. No cloud, no deploys, no paid services.

## Prerequisites

- Docker Desktop (running) with the Compose plugin.
- Rust via rustup (`export PATH=$HOME/.cargo/bin:$PATH`; the scripts do this themselves).
- pnpm 10 and Node 22 for the web app (`brew install pnpm`).
- `openssl` (ships with macOS). Migrations run through `cargo run -p clearspeak-api-gateway -- migrate` (no sqlx-cli or psql needed).

Host ports are chosen not to collide with services already on this machine
(Homebrew Postgres on 5432, the `cs-dev-s3` SeaweedFS on 8333). The scripts never stop or touch those.

| Service | Dev (`dev.sh`) | Staging (`staging.sh`) |
|---|---|---|
| Postgres | 55432 | 56432 |
| S3 (SeaweedFS) | 18333 | 19333 |
| Redis / NATS | 56379 / 54222 | 57379 / 55222 |
| scoring gRPC | 50051 (native) | 50052 |
| api-gateway | 8080 (native) | 18080 |
| web | 5173 (native Vite) | 18081 |

## First run

```sh
scripts/dev.sh up
```

On the first run this creates `.env` from `.env.example` (git-ignored, mode 600) and fills every blank
with a random dev-only secret or a local default. It also sets `MODEL_PATH` to the Phase 0 model when
`~/languageapp-phase0-speech-ai/ml/models/A.onnx` exists. Then it starts the deps in Docker (Postgres,
SeaweedFS plus the two buckets, Redis, NATS), applies `crates/store/migrations`, and builds and starts
`scoring`, `api-gateway` and the Vite dev server natively. Any component that does not exist yet (no
`main.rs`, no `web/app/package.json`) is skipped with a warning.

Load the seed content: `scripts/dev.sh seed`. It runs
`clearspeak-seed --bank content/bank`, and adds `--audio-manifest ml/tts/out/manifest.json --s3`
(uploads reference audio to `S3_BUCKET_REFERENCE`) when that manifest exists. `ml/tts/out/` is
git-ignored; copy it from the content worktree or regenerate it with `ml/tts/` first.

### Gateway settings

`api-gateway` reads `DATABASE_URL`, `API_BIND_ADDR`, `SCORING_GRPC_ADDR`, `SCORING_TIMEOUT_MS`,
`S3_ENDPOINT` + `S3_*` (recordings in `S3_BUCKET_AUDIO`, reference audio in `S3_BUCKET_REFERENCE`;
without `S3_ENDPOINT` it falls back to an in-memory store), `CONTENT_DIR` (feedback templates, default
`./content`), `CORS_ALLOWED_ORIGINS`, `WEB_BASE_URL`, `SESSION_COOKIE_SECURE` and the optional
`OAUTH_GOOGLE_*`. It applies migrations on start; `api-gateway migrate` applies them and exits.
`SCORING_SHARED_SECRET` (generated into `.env` by `scripts/dev.sh`) makes the scoring gRPC server require
`authorization: Bearer <secret>`; the gateway sends it. Leave it empty only on a machine nobody else can reach, and
keep scoring bound to loopback or the compose network (the compose file publishes it on `127.0.0.1` only). The server
rejects requests above 8 MiB and, for `audio_key` requests, keys that are not `audio/<uuid>/<uuid>/normalised.wav`.
`RETENTION_SWEEP_SECS` (default 300, 0 disables) sets how often the gateway deletes recordings past
`audio_retain_until` and attempts abandoned before upload completed (1 hour); revoking `audio_processing` or
`audio_storage` deletes the user's stored recordings immediately, and failed deletions are retried by the sweeper.
Scoring also needs `LEXICON_PATH` (CMUdict) besides `MODEL_PATH`.

The conversation partner speaks with Kokoro (`crates/tts`, cargo feature `kokoro`). `scripts/dev.sh up` builds
the gateway with that feature when `KOKORO_MODEL` and `KOKORO_VOICES` (default `~/clearspeak-models/kokoro/`) and
`LEXICON_PATH` exist; without them the partner's replies are text only. `TTS_PROVIDER=fake` is a test tone for
automated tests, not speech, and never runs unless set by name.

### Pointing at the model

Set these in `.env` (absolute paths):

```
MODEL_PATH=$CLEARSPEAK_ML_DIR/models/A.onnx
CLEARSPEAK_ML_DIR=$CLEARSPEAK_ML_DIR
```

`A.onnx.data` must stay next to `A.onnx` (external weights). `LEXICON_PATH` and `MDD_MODEL_PATH`
are set the same way when those artefacts exist. Model files are never baked into images and never committed.

## Daily commands

```sh
scripts/dev.sh status          # processes, ports, containers
scripts/dev.sh logs            # follow all native logs
scripts/dev.sh logs scoring    # one of scoring | api-gateway | web | deps
scripts/dev.sh seed            # migrations + clearspeak-seed
scripts/dev.sh down            # stop everything, keep data
scripts/dev.sh reset           # stop and wipe all deps data (asks first)
```

Logs: `.dev/logs/<name>.log` for native processes; `scripts/dev.sh logs deps` for containers.
PIDs: `.dev/pids/`. The whole `.dev/` directory is git-ignored.

## Containerised staging stand-in

```sh
scripts/staging.sh up      # release builds of scoring, api-gateway, web + all deps; migrates
scripts/staging.sh status
scripts/staging.sh logs api-gateway
scripts/staging.sh seed    # seed the staging database and S3
scripts/staging.sh down    # add --volumes to wipe its data
```

It uses its own compose project (`clearspeak-staging`) and ports, so it can run next to `dev.sh`.
The first build compiles release binaries and is slow; later builds reuse the cargo-chef dependency
layer. The model directory is bind-mounted read-only into the scoring container.
`staging.sh up` needs `web/app/package.json` and `pnpm-lock.yaml`.

## CI notes

`.github/workflows/ci.yml` runs Rust (with a Postgres 16 service and `DATABASE_URL`), web
(`pnpm install --frozen-lockfile`, typecheck, lint, test, build; skipped until `web/app/package.json`
exists), compose validation, and a no-push docker build of the two images. The model is not available
in CI, so any test that needs it must skip unless `CLEARSPEAK_ML_DIR` is set (CI leaves it unset);
the web `package.json` must define `typecheck`, `lint`, `test` and `build` scripts.

## Troubleshooting

- **"Docker daemon is not running"**: start Docker Desktop.
- **Port already in use**: change the port in `.env` (`POSTGRES_PORT`, `S3_PORT`, `WEB_PORT`, ...). Do not stop Homebrew Postgres or `cs-dev-s3`.
- **scoring exits immediately**: read `.dev/logs/scoring.log`; usually `MODEL_PATH` is empty or wrong.
- **Postgres password changed in `.env` but login fails**: the volume keeps the old password. `scripts/dev.sh reset`.
- **Buckets missing**: `docker compose --env-file .env -f infra/docker-compose.yml --profile deps up s3-init`.
- **Migrations fail halfway**: each file runs in one transaction and is recorded in `_sqlx_migrations` only after it succeeds; fix and rerun `scripts/dev.sh seed`. A database migrated by the old psql fallback (`_cs_dev_migrations` table) needs `scripts/dev.sh reset` once.
- **ONNX Runtime library not found in the scoring image**: the Dockerfile copies any `libonnxruntime*.so*` the `ort` build downloaded into `/usr/local/lib`; check `docker build` output for the `ls -la /ort-libs` listing.
- **Stale native process**: `scripts/dev.sh down` clears pid files; `lsof -i :8080` to find an orphan.
