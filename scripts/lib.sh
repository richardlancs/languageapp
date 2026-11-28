#!/usr/bin/env bash
# Shared helpers for scripts/dev.sh and scripts/staging.sh. Source it; do not run it.
# shellcheck shell=bash

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ENV_FILE="${CLEARSPEAK_ENV_FILE:-$ROOT/.env}"
COMPOSE_FILE="$ROOT/infra/docker-compose.yml"
DEV_DIR="$ROOT/.dev"

log() { printf '==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

need() { command -v "$1" >/dev/null 2>&1 || die "$1 not found. $2"; }

rand_hex() { openssl rand -hex "${1:-16}"; }

# Fill KEY in $ENV_FILE only when it is present and blank (never overwrites a value).
set_blank() {
  local key="$1" value="$2"
  if grep -Eq "^${key}=\$" "$ENV_FILE"; then
    VAL="$value" KEY="$key" awk '
      BEGIN { FS = OFS = "=" }
      $0 == ENVIRON["KEY"] "=" { print ENVIRON["KEY"] "=" ENVIRON["VAL"]; next }
      { print }
    ' "$ENV_FILE" >"$ENV_FILE.tmp" && mv "$ENV_FILE.tmp" "$ENV_FILE"
  elif ! grep -Eq "^${key}=" "$ENV_FILE"; then
    printf '%s=%s\n' "$key" "$value" >>"$ENV_FILE"
  fi
}

get_env() { grep -E "^$1=" "$ENV_FILE" | head -1 | cut -d= -f2- || true; }

# Create .env from .env.example on first run and fill every blank with a local dev value.
# Secrets are random per machine. Safe to run repeatedly.
ensure_env() {
  need openssl "Install it (macOS ships with it)."
  if [ ! -f "$ENV_FILE" ]; then
    log "creating $ENV_FILE from .env.example (dev-only values, git-ignored)"
    cp "$ROOT/.env.example" "$ENV_FILE"
    chmod 600 "$ENV_FILE"
  fi
  set_blank POSTGRES_USER clearspeak
  set_blank POSTGRES_DB clearspeak
  set_blank POSTGRES_PASSWORD "$(rand_hex 16)"
  set_blank S3_ACCESS_KEY_ID "dev$(rand_hex 6)"
  set_blank S3_SECRET_ACCESS_KEY "$(rand_hex 20)"
  set_blank JWT_SIGNING_KEY "$(rand_hex 32)"
  set_blank S3_REGION us-east-1
  set_blank S3_BUCKET_AUDIO clearspeak-audio
  set_blank S3_BUCKET_REFERENCE clearspeak-reference
  set_blank S3_FORCE_PATH_STYLE true
  set_blank MODEL_VERSION local
  set_blank RUST_LOG info
  set_blank POSTGRES_PORT 55432
  local pgp s3p
  pgp="$(get_env POSTGRES_PORT)"
  s3p="$(get_env S3_PORT)"
  set_blank DATABASE_URL "postgres://$(get_env POSTGRES_USER):$(get_env POSTGRES_PASSWORD)@127.0.0.1:${pgp:-55432}/$(get_env POSTGRES_DB)"
  set_blank REDIS_URL "redis://127.0.0.1:$(get_env REDIS_PORT)"
  set_blank NATS_URL "nats://127.0.0.1:$(get_env NATS_CLIENT_PORT)"
  set_blank S3_ENDPOINT "http://127.0.0.1:${s3p:-18333}"
  set_blank VITE_API_URL "http://127.0.0.1:8080"
  set_blank CORS_ALLOWED_ORIGINS "http://127.0.0.1:$(get_env WEB_PORT),http://localhost:$(get_env WEB_PORT)"
  # Convenience: point at the Phase 0 model when it is in the usual sibling checkout.
  local p0="${CLEARSPEAK_PHASE0_DIR:-$HOME/languageapp-phase0-speech-ai}"
  if [ -f "$p0/ml/models/A.onnx" ]; then
    set_blank MODEL_PATH "$p0/ml/models/A.onnx"
    set_blank CLEARSPEAK_ML_DIR "$p0/ml"
  fi
}

# Export everything in .env into this shell.
load_env() {
  set -a
  # shellcheck disable=SC1090
  . "$ENV_FILE"
  set +a
  mkdir -p "$DEV_DIR/empty" "$DEV_DIR/logs" "$DEV_DIR/pids"
  [ -f "$DEV_DIR/.gitignore" ] || echo "*" >"$DEV_DIR/.gitignore"
}

compose() {
  docker compose --env-file "$ENV_FILE" -f "$COMPOSE_FILE" "$@"
}

need_docker() {
  need docker "Install Docker Desktop."
  docker info >/dev/null 2>&1 || die "the Docker daemon is not running. Start Docker Desktop."
}

# Apply crates/store/migrations to the compose Postgres. Uses sqlx-cli when installed (so the
# backend's own _sqlx_migrations bookkeeping stays authoritative); otherwise psql inside the
# container with a small tracking table, so no host psql is needed.
apply_migrations() {
  local dir="$ROOT/crates/store/migrations"
  [ -d "$dir" ] || { warn "no $dir yet; skipping migrations"; return 0; }
  if command -v sqlx >/dev/null 2>&1; then
    log "migrations via sqlx-cli"
    DATABASE_URL="$DATABASE_URL" sqlx migrate run --source "$dir"
    return
  fi
  log "migrations via psql in the postgres container"
  local psql=(compose exec -T postgres psql -v ON_ERROR_STOP=1 -q -U "$POSTGRES_USER" -d "$POSTGRES_DB")
  "${psql[@]}" -c "CREATE TABLE IF NOT EXISTS _cs_dev_migrations (name text PRIMARY KEY, applied_at timestamptz NOT NULL DEFAULT now())"
  local f name applied
  for f in "$dir"/*.sql; do
    [ -e "$f" ] || continue
    name="$(basename "$f")"
    applied="$("${psql[@]}" -tA -c "SELECT 1 FROM _cs_dev_migrations WHERE name = '$name'")"
    if [ "$applied" = "1" ]; then continue; fi
    echo "  applying $name"
    "${psql[@]}" -1 <"$f"
    "${psql[@]}" -c "INSERT INTO _cs_dev_migrations (name) VALUES ('$name')"
  done
}

# Run the seed binary (clearspeak-seed) against the current DATABASE_URL / S3_* environment.
run_seed() {
  [ -f "$ROOT/crates/seed/src/main.rs" ] || { warn "crates/seed not present; skipping seed"; return 0; }
  [ -d "$ROOT/content/bank" ] || { warn "content/bank not present yet; skipping seed"; return 0; }
  need cargo "Install Rust (rustup) and add ~/.cargo/bin to PATH."
  (cd "$ROOT" && cargo run -q -p clearspeak-seed -- --database-url "$DATABASE_URL" --content content/bank)
}

# Kill a process and all its descendants.
kill_tree() {
  local pid="$1" child
  for child in $(pgrep -P "$pid" 2>/dev/null || true); do kill_tree "$child"; done
  kill "$pid" 2>/dev/null || true
}
