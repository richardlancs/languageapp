#!/usr/bin/env bash
# One-command local dev stack. Deps run in Docker (host ports 55432/18333/...), the Rust
# services and the Vite dev server run natively with logs in .dev/logs.
#
#   scripts/dev.sh up       start deps, migrate, then scoring + api-gateway + web
#   scripts/dev.sh down     stop native processes and the deps containers (data is kept)
#   scripts/dev.sh status   what is running
#   scripts/dev.sh logs [scoring|api-gateway|web|deps]   follow logs (default: all native)
#   scripts/dev.sh seed     run migrations and clearspeak-seed
#   scripts/dev.sh reset    down, then wipe all deps data (asks first; --yes to skip)
#   scripts/dev.sh env      only create/refresh .env
set -euo pipefail
# shellcheck source=scripts/lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
export PATH="$HOME/.cargo/bin:$PATH"

PIDS="$DEV_DIR/pids"
LOGS="$DEV_DIR/logs"

is_running() { [ -f "$PIDS/$1.pid" ] && kill -0 "$(cat "$PIDS/$1.pid")" 2>/dev/null; }

start_bg() { # name, command...
  local name="$1"; shift
  if is_running "$name"; then echo "  $name already running (pid $(cat "$PIDS/$name.pid"))"; return; fi
  nohup "$@" >"$LOGS/$name.log" 2>&1 &
  echo $! >"$PIDS/$name.pid"
  echo "  $name started (pid $!), log: .dev/logs/$name.log"
}

start_rust() { # name, package, binary, [cargo features]
  local name="$1" pkg="$2" bin="$3" feats="${4:-}"
  if [ ! -f "$ROOT/crates/${pkg#clearspeak-}/src/main.rs" ]; then
    warn "$name: crates/${pkg#clearspeak-} has no main.rs yet, skipping"; return
  fi
  need cargo "Install Rust (rustup) and add ~/.cargo/bin to PATH."
  log "building $pkg${feats:+ (features: $feats)}"
  if ! (cd "$ROOT" && cargo build -p "$pkg" --bin "$bin" ${feats:+--features "$feats"} 2>&1 | tail -5); then
    warn "$name: build failed, skipping"; return
  fi
  [ -x "$ROOT/target/debug/$bin" ] || { warn "$name: binary target/debug/$bin missing, skipping"; return; }
  start_bg "$name" env -C "$ROOT" "$ROOT/target/debug/$bin"
}

start_web() {
  if [ ! -f "$ROOT/web/app/package.json" ]; then warn "web/app has no package.json yet, skipping web"; return; fi
  need pnpm "Install pnpm (corepack enable, or brew install pnpm)."
  [ -d "$ROOT/web/app/node_modules" ] || (cd "$ROOT/web/app" && pnpm install)
  start_bg web env -C "$ROOT/web/app" pnpm dev --host 127.0.0.1 --port "${WEB_PORT:-5173}"
}

cmd_up() {
  need_docker
  ensure_env
  load_env
  if [ -z "${MODEL_PATH:-}" ]; then
    warn "MODEL_PATH is empty in .env; see docs/runbook-local.md"
  elif [ ! -f "$MODEL_PATH" ]; then
    warn "MODEL_PATH=$MODEL_PATH does not exist; scoring will fail to load the model"
  fi
  log "starting deps (postgres, s3, redis, nats)"
  compose --profile deps up -d --wait --wait-timeout 180
  apply_migrations
  log "starting native services"
  start_rust scoring clearspeak-scoring scoring
  # The conversation partner speaks with Kokoro when its files are here; otherwise its
  # replies are text only.
  local gw_feats="" kokoro_model="${KOKORO_MODEL:-$HOME/clearspeak-models/kokoro/kokoro-v1.0.onnx}"
  local kokoro_voices="${KOKORO_VOICES:-$HOME/clearspeak-models/kokoro/voices-v1.0.bin}"
  if [ "${TTS_PROVIDER:-}" != "off" ] && [ -f "$kokoro_model" ] && [ -f "$kokoro_voices" ] && [ -n "${LEXICON_PATH:-}" ]; then
    gw_feats="kokoro"
  elif [ "${TTS_PROVIDER:-}" != "off" ]; then
    warn "Kokoro files or LEXICON_PATH missing: the conversation partner will reply in text only (see docs/runbook-local.md)"
  fi
  start_rust api-gateway clearspeak-api-gateway api-gateway "$gw_feats"
  start_web
  echo
  cmd_status
}

cmd_down() {
  ensure_env
  load_env
  local n
  for n in web api-gateway scoring; do
    if is_running "$n"; then
      log "stopping $n"; kill_tree "$(cat "$PIDS/$n.pid")"
    fi
    rm -f "${PIDS:?}/${n:?}.pid"
  done
  if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    log "stopping deps containers (volumes kept)"
    compose --profile deps down
  fi
}

port_state() { if nc -z 127.0.0.1 "$1" 2>/dev/null; then echo "listening"; else echo "closed"; fi; }

cmd_status() {
  ensure_env
  load_env
  local n
  for n in scoring api-gateway web; do
    if is_running "$n"; then echo "$n: running (pid $(cat "$PIDS/$n.pid"))"; else echo "$n: stopped"; fi
  done
  echo "ports: postgres ${POSTGRES_PORT}=$(port_state "${POSTGRES_PORT}") s3 ${S3_PORT}=$(port_state "${S3_PORT}") web ${WEB_PORT}=$(port_state "${WEB_PORT}")"
  echo
  if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then compose --profile deps ps; fi
}

cmd_logs() {
  local what="${1:-}"
  ensure_env; load_env
  case "$what" in
    deps) compose --profile deps logs -f --tail 100 ;;
    scoring|api-gateway|web) tail -n 100 -F "$LOGS/$what.log" ;;
    "") shopt -s nullglob; local f=("$LOGS"/*.log)
        [ ${#f[@]} -gt 0 ] || die "no logs yet in .dev/logs (run scripts/dev.sh up)"
        tail -n 50 -F "${f[@]}" ;;
    *) die "unknown log target '$what' (scoring|api-gateway|web|deps)" ;;
  esac
}

cmd_seed() {
  need_docker; ensure_env; load_env
  compose --profile deps up -d --wait --wait-timeout 180
  apply_migrations
  run_seed
}

cmd_reset() {
  if [ "${1:-}" != "--yes" ]; then
    printf 'This deletes ALL local Postgres/S3/Redis/NATS data for the dev stack (volumes). Type "reset" to continue: '
    read -r a; [ "$a" = "reset" ] || die "aborted"
  fi
  cmd_down
  if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    compose --profile deps down -v
  fi
  rm -rf "${LOGS:?}" "${PIDS:?}"
  log "reset done; run scripts/dev.sh up (and seed) to start fresh"
}

case "${1:-help}" in
  up) cmd_up ;;
  down) cmd_down ;;
  status) cmd_status ;;
  logs) shift; cmd_logs "${1:-}" ;;
  seed) cmd_seed ;;
  reset) shift; cmd_reset "${1:-}" ;;
  env) ensure_env; echo "$ENV_FILE ready" ;;
  *) sed -n '2,12p' "$0"; [ "${1:-help}" = help ] || exit 2 ;;
esac
