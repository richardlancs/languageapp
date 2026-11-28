#!/usr/bin/env bash
# Bring up the core loop (Postgres db, scoring or a fake scorer, api-gateway), seed items, run
# qa/e2e/core_loop.py, tear down. Used by CI (fake scorer) and locally (real model).
#
#   qa/e2e/run.sh                      fake scorer, or the real model when CLEARSPEAK_ML_DIR is set
#   qa/e2e/run.sh --fake               force the fake scorer
#
# Env: DATABASE_URL (default postgres://$USER@localhost:5432/cs_qa; the db must exist, its public
#      schema is wiped first), PY (python with qa/requirements.txt installed; default python3),
#      E2E_PORT (8099), E2E_SCORING_PORT (50099), BIN_DIR (default target/release; built if missing),
#      S3_ENDPOINT/S3_ACCESS_KEY_ID/S3_SECRET_ACCESS_KEY/S3_BUCKET_AUDIO/S3_BUCKET_REFERENCE (optional;
#      when set the gateway uses S3 and the presigned flow is exercised too),
#      MODEL_PATH / LEXICON_PATH (default under $CLEARSPEAK_ML_DIR).
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
PY=${PY:-python3}
PORT=${E2E_PORT:-8099}
SPORT=${E2E_SCORING_PORT:-50099}
BIN_DIR=${BIN_DIR:-$ROOT/target/release}
export DATABASE_URL=${DATABASE_URL:-postgres://${USER:-postgres}@localhost:5432/cs_qa}
WORK=$(mktemp -d)
PIDS=()
cleanup() {
  for p in "${PIDS[@]:-}"; do [ -n "$p" ] && kill "$p" 2>/dev/null || true; done
  wait 2>/dev/null || true
  [ "${KEEP_LOGS:-0}" = 1 ] || rm -rf "$WORK"
}
trap cleanup EXIT

MODE=fake
if [ "${1:-}" != "--fake" ] && [ -n "${CLEARSPEAK_ML_DIR:-}" ]; then MODE=real; fi

for b in api-gateway clearspeak-seed $([ $MODE = real ] && echo scoring); do
  if [ ! -x "$BIN_DIR/$b" ]; then
    echo "building $b"; cargo build --release -p "$([ $b = api-gateway ] && echo clearspeak-api-gateway || { [ $b = scoring ] && echo clearspeak-scoring || echo clearspeak-seed; })"
  fi
done

wait_port() { # host port label pid
  for _ in $(seq 1 150); do
    (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null && return 0
    kill -0 "$4" 2>/dev/null || { echo "$3 exited early:"; tail -30 "$WORK/$3.log"; exit 1; }
    sleep 0.2
  done
  echo "$3 did not open $1:$2"; tail -30 "$WORK/$3.log"; exit 1
}

echo "== reset database ${DATABASE_URL##*/}"
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -q -c 'DROP SCHEMA public CASCADE; CREATE SCHEMA public;' >/dev/null 2>&1 || {
  # roles without DROP SCHEMA rights (CI service db is fresh anyway)
  echo "(could not reset schema; assuming a fresh database)"; }

start_scorer() { # extra args for the fake
  if [ $MODE = real ]; then
    MODEL_PATH=${MODEL_PATH:-$CLEARSPEAK_ML_DIR/models/A.onnx} LEXICON_PATH=${LEXICON_PATH:-$CLEARSPEAK_ML_DIR/data/cmudict.dict} \
      SCORING_GRPC_ADDR=127.0.0.1:$SPORT S3_ENDPOINT= "$BIN_DIR/scoring" serve >"$WORK/scoring.log" 2>&1 &
  else
    "$PY" -I "$ROOT/qa/e2e/fake_scorer.py" --addr 127.0.0.1:$SPORT "$@" >"$WORK/scoring.log" 2>&1 &
  fi
  SCORER_PID=$!; PIDS+=("$SCORER_PID")
  wait_port 127.0.0.1 "$SPORT" scoring "$SCORER_PID"
}
start_scorer

echo "== migrate + seed content/bank"
"$BIN_DIR/api-gateway" migrate >"$WORK/migrate.log" 2>&1 || { cat "$WORK/migrate.log"; exit 1; }
"$BIN_DIR/clearspeak-seed" --database-url "$DATABASE_URL" --bank content/bank >"$WORK/seed.log" 2>&1 || { cat "$WORK/seed.log"; exit 1; }
if [ $MODE = real ]; then
  psql "$DATABASE_URL" -q -c "INSERT INTO items (content_id, kind, text, level, l1_tags) VALUES
    ('so762-000030012', 'sentence', 'Mark is going to see elephant.', 'A2', '{zh}') ON CONFLICT DO NOTHING"
fi

start_gateway() {
  API_BIND_ADDR=127.0.0.1:$PORT SCORING_GRPC_ADDR=127.0.0.1:$SPORT CONTENT_DIR=$ROOT/content SESSION_COOKIE_SECURE=false \
    RUST_LOG=${RUST_LOG:-info} "$BIN_DIR/api-gateway" serve >"$WORK/gateway.log" 2>&1 &
  GW_PID=$!; PIDS+=("$GW_PID")
  wait_port 127.0.0.1 "$PORT" gateway "$GW_PID"
}
start_gateway

export API=http://127.0.0.1:$PORT
[ -n "${S3_ENDPOINT:-}" ] && export E2E_PRESIGNED=1
rc=0
"$PY" -I "$ROOT/qa/e2e/core_loop.py" --mode $MODE || rc=$?

if [ $MODE = fake ] && [ $rc = 0 ]; then
  echo; echo "== scorer outage"
  kill "$SCORER_PID"; wait "$SCORER_PID" 2>/dev/null || true
  start_scorer --fail
  "$PY" -I "$ROOT/qa/e2e/core_loop.py" --mode fail || rc=$?
fi
if [ $rc != 0 ]; then echo "--- gateway log tail"; tail -20 "$WORK/gateway.log"; echo "--- scoring log tail"; tail -10 "$WORK/scoring.log"; fi
exit $rc
