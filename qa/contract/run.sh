#!/usr/bin/env bash
# Property-based contract test: Schemathesis fuzzes the running api-gateway against
# openapi/openapi.yaml for auth (register, login), me (incl. DSAR), items, attempts (incl. prosody,
# coach and free-speech), sessions, placement, progress (incl. intelligibility) and, from Phase 3,
# scenarios, conversations, weekly reports, goals, plans and billing (incl. the Stripe webhook).
# Backed by Postgres, an in-memory blob store (S3_ENDPOINT unset), the fake gRPC scorer, the
# in-process fake free-speech service (ASR_PROVIDER=fake), fake TTS and the fake payment provider.
# See qa/contract/README.md for what is and is not covered.
#
# Env: DATABASE_URL (default postgres://$USER@localhost:5432/cs_qa; schema wiped), PY (python with
#      qa/requirements.txt), BIN_DIR (default target/release), MAX_EXAMPLES (default 50),
#      CONTRACT_PORT (8098), CONTRACT_SCORING_PORT (50098).
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
PY=${PY:-python3}
BIN_DIR=${BIN_DIR:-$ROOT/target/release}
PORT=${CONTRACT_PORT:-8098}
SPORT=${CONTRACT_SCORING_PORT:-50098}
export DATABASE_URL=${DATABASE_URL:-postgres://${USER:-postgres}@localhost:5432/cs_qa}
WORK=$(mktemp -d)
PIDS=()
trap 'for p in "${PIDS[@]:-}"; do [ -n "$p" ] && kill "$p" 2>/dev/null || true; done; wait 2>/dev/null || true; [ "${KEEP_LOGS:-0}" = 1 ] || rm -rf "$WORK"' EXIT
SCHEMATHESIS=${SCHEMATHESIS:-"$(dirname "$(command -v "$PY")")/schemathesis"}
[ -x "$SCHEMATHESIS" ] || SCHEMATHESIS=schemathesis

wait_port() {
  for _ in $(seq 1 150); do
    (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null && return 0
    kill -0 "$4" 2>/dev/null || { echo "$3 exited early:"; tail -30 "$WORK/$3.log"; exit 1; }
    sleep 0.2
  done
  echo "$3 did not open $1:$2"; exit 1
}

psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -q -c 'DROP SCHEMA public CASCADE; CREATE SCHEMA public;' >/dev/null 2>&1 || echo "(schema not reset; assuming fresh db)"
"$PY" -I "$ROOT/qa/e2e/fake_scorer.py" --addr 127.0.0.1:$SPORT >"$WORK/scoring.log" 2>&1 & PIDS+=($!)
wait_port 127.0.0.1 $SPORT scoring "${PIDS[0]}"
"$BIN_DIR/api-gateway" migrate >"$WORK/migrate.log" 2>&1 || { cat "$WORK/migrate.log"; exit 1; }
"$BIN_DIR/clearspeak-seed" --database-url "$DATABASE_URL" --bank content/bank >"$WORK/seed.log" 2>&1 || { cat "$WORK/seed.log"; exit 1; }
# Coach: deterministic fake provider; events: in-process bus (NATS_URL empty).
API_BIND_ADDR=127.0.0.1:$PORT SCORING_GRPC_ADDR=127.0.0.1:$SPORT CONTENT_DIR=$ROOT/content SESSION_COOKIE_SECURE=false \
  LLM_PROVIDER=fake NATS_URL= ASR_PROVIDER=fake TTS_PROVIDER=fake STRIPE_SECRET_KEY= \
  "$BIN_DIR/api-gateway" serve >"$WORK/gateway.log" 2>&1 & PIDS+=($!)
wait_port 127.0.0.1 $PORT gateway "${PIDS[1]}"

# One real, fully consented learner whose token authorises the protected operations.
TOKEN=$(curl -fsS -X POST "http://127.0.0.1:$PORT/v1/auth/register" -H 'content-type: application/json' -d '{
  "email":"contract@example.com","password":"correct-horse-battery-staple","l1":"zh","age_confirmed":true,
  "consents":[{"type":"terms_of_service","policy_version":"2026-11-01","granted":true},
              {"type":"privacy_policy","policy_version":"2026-11-01","granted":true},
              {"type":"audio_processing","policy_version":"2026-11-01","granted":true}]}' |
  "$PY" -c 'import json,sys; print(json.load(sys.stdin)["token"])')

# Rate limiting (429) is a documented response; Schemathesis accepts it. Logout, OAuth, ws and
# config are out of scope (see README).
set +e
export SCHEMATHESIS_HOOKS="$ROOT/qa/contract/hooks.py"
$SCHEMATHESIS run "$ROOT/openapi/openapi.yaml" --url "http://127.0.0.1:$PORT" \
  --include-path-regex '^/v1/(auth/(register|login)|me|items|attempts|sessions|placement|progress|scenarios|conversations|reports|goals|plans|billing|drill-packs|devices)' \
  --exclude-path-regex '^/v1/attempts/batch' \
  -H "Authorization: Bearer $TOKEN" \
  --checks all --exclude-checks ignored_auth,positive_data_acceptance \
  ${BASELINE_UPDATE:+--baseline-update} --baseline "$ROOT/qa/contract/baseline.json" \
  --max-examples "${MAX_EXAMPLES:-50}" --seed 1 --generation-deterministic \
  --workers 1 --request-timeout 10 --no-color \
  --report junit --report-dir "${REPORT_DIR:-$WORK/report}" 2>&1 | tee "$WORK/schemathesis.log"
rc=${PIPESTATUS[0]}
set -e
[ -n "${REPORT_DIR:-}" ] || true
[ $rc = 0 ] || { echo "--- gateway log tail"; tail -15 "$WORK/gateway.log"; }
exit $rc
