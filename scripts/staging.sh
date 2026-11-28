#!/usr/bin/env bash
# Local stand-in for staging: everything as containers with release builds, in its own compose
# project and on its own host ports, so it can run beside scripts/dev.sh.
#
#   scripts/staging.sh up       build images, start postgres/s3/redis/nats/scoring/api/web, migrate
#   scripts/staging.sh down     stop and remove the containers (volumes kept; --volumes wipes)
#   scripts/staging.sh status
#   scripts/staging.sh logs [service]
#   scripts/staging.sh seed     run clearspeak-seed against the staging database and S3
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
export PATH="$HOME/.cargo/bin:$PATH"

setup() {
  need_docker
  ensure_env
  load_env
  # Staging overrides (shell values win over --env-file in compose).
  export COMPOSE_PROJECT_NAME=clearspeak-staging
  export POSTGRES_PORT=56432 REDIS_PORT=57379 NATS_CLIENT_PORT=55222 NATS_MONITOR_PORT=59222
  export S3_PORT=19333 API_HOST_PORT=18080 WEB_HOST_PORT=18081 SCORING_HOST_PORT=50052
  export VITE_API_URL="http://127.0.0.1:$API_HOST_PORT"
  export CORS_ALLOWED_ORIGINS="http://127.0.0.1:$WEB_HOST_PORT,http://localhost:$WEB_HOST_PORT"
  # Host-side URLs for apply_migrations / seed.
  export DATABASE_URL="postgres://$POSTGRES_USER:$POSTGRES_PASSWORD@127.0.0.1:$POSTGRES_PORT/$POSTGRES_DB"
  export S3_ENDPOINT="http://127.0.0.1:$S3_PORT"
  # Mount the directory holding each model file so sidecars (A.onnx.data) come along.
  if [ -n "${MODEL_PATH:-}" ]; then
    [ -f "$MODEL_PATH" ] || die "MODEL_PATH=$MODEL_PATH does not exist"
    export CS_MODEL_DIR; CS_MODEL_DIR="$(cd "$(dirname "$MODEL_PATH")" && pwd)"
    export CS_MODEL_FILE; CS_MODEL_FILE="$(basename "$MODEL_PATH")"
  fi
  if [ -n "${LEXICON_PATH:-}" ] && [ -f "$LEXICON_PATH" ]; then
    export CS_LEXICON_DIR; CS_LEXICON_DIR="$(cd "$(dirname "$LEXICON_PATH")" && pwd)"
    export CS_LEXICON_FILE; CS_LEXICON_FILE="$(basename "$LEXICON_PATH")"
  fi
  if [ -n "${MDD_MODEL_PATH:-}" ] && [ -f "$MDD_MODEL_PATH" ]; then
    export CS_MDD_DIR; CS_MDD_DIR="$(cd "$(dirname "$MDD_MODEL_PATH")" && pwd)"
    export CS_MDD_FILE; CS_MDD_FILE="$(basename "$MDD_MODEL_PATH")"
  fi
}

cmd_up() {
  setup
  [ -n "${MODEL_PATH:-}" ] || warn "MODEL_PATH is empty: scoring will start without a model (see docs/runbook-local.md)"
  [ -f "$ROOT/web/app/package.json" ] || die "web/app has no package.json yet; the web image cannot build"
  [ -f "$ROOT/web/app/pnpm-lock.yaml" ] || die "web/app/pnpm-lock.yaml missing; the web image uses --frozen-lockfile"
  log "building and starting the staging stack (first build compiles release binaries; this is slow)"
  compose --profile staging up -d --build --wait --wait-timeout 300
  apply_migrations
  echo
  echo "web:  http://127.0.0.1:$WEB_HOST_PORT"
  echo "api:  http://127.0.0.1:$API_HOST_PORT"
  echo "s3:   $S3_ENDPOINT   postgres: 127.0.0.1:$POSTGRES_PORT"
}

cmd_down() {
  setup
  if [ "${1:-}" = "--volumes" ]; then compose --profile staging down -v; else compose --profile staging down; fi
}

case "${1:-help}" in
  up) cmd_up ;;
  down) shift; cmd_down "${1:-}" ;;
  status) setup; compose --profile staging ps ;;
  logs) shift; setup; compose --profile staging logs -f --tail 100 "$@" ;;
  seed) setup; apply_migrations; run_seed ;;
  *) sed -n '2,10p' "$0"; [ "${1:-help}" = help ] || exit 2 ;;
esac
