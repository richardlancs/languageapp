#!/usr/bin/env bash
# Load test of the local prod stack at 5x the assumed launch traffic (250 virtual learners).
#
#   qa/load/run.sh fake            fake scoring (CI fake, 120 ms per call): measures gateway, edge, DB, storage
#   qa/load/run.sh real            the real scoring service and model (needs MODEL_PATH and LEXICON_PATH)
#   qa/load/run.sh down            stop the stack this script started
#
# Env: VUS (250), HOLD (5m), RAMP (1m), THINK_S (17), SCORING_REPLICAS (1), FAKE_SCORING_DELAY_MS (120),
#      MODEL_PATH, LEXICON_PATH (real mode; same variables as scripts/prod.sh), KEEP_UP=1 to leave the stack running.
# Output: qa/load/out/<mode>-<timestamp>/{summary.json,k6.log,stats.txt,conditions.txt}.
# The machine is shared with other jobs; conditions.txt records the load average so numbers can be judged.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
export CS_ROOT="$ROOT"
# shellcheck source=scripts/prod-lib.sh
. "$ROOT/scripts/prod-lib.sh"
MODE="${1:-}"
VUS="${VUS:-250}"; HOLD="${HOLD:-5m}"; RAMP="${RAMP:-1m}"; THINK_S="${THINK_S:-17}"
REPLICAS="${SCORING_REPLICAS:-1}"
FILES=(-f "$PROD_COMPOSE_FILE")
case "$MODE" in
  fake) FILES+=(-f "$ROOT/qa/load/compose.fake-scoring.yml") ;;
  real) ;;
  down) docker compose -f "$PROD_COMPOSE_FILE" -f "$ROOT/qa/load/compose.fake-scoring.yml" --profile prod down; exit 0 ;;
  *) sed -n '2,12p' "$0"; exit 2 ;;
esac
dc() { docker compose "${FILES[@]}" --profile prod "$@"; }
need_docker
RUN="$ROOT/qa/load/out/$MODE-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$RUN"

# 1. stack
"$ROOT/scripts/prod.sh" init-secrets >/dev/null
if [ "$MODE" = real ]; then
  : "${MODEL_PATH:?real mode needs MODEL_PATH}"; : "${LEXICON_PATH:?real mode needs LEXICON_PATH}"
  CS_MODEL_DIR="$(cd "$(dirname "$MODEL_PATH")" && pwd)"; export CS_MODEL_DIR
  CS_MODEL_FILE="$(basename "$MODEL_PATH")"; export CS_MODEL_FILE
  CS_LEXICON_DIR="$(cd "$(dirname "$LEXICON_PATH")" && pwd)"; export CS_LEXICON_DIR
  CS_LEXICON_FILE="$(basename "$LEXICON_PATH")"; export CS_LEXICON_FILE
fi
mkdir -p "$ROOT/.dev/empty"
log "starting stack ($MODE scoring, $REPLICAS replica(s))"
dc up -d --build --scale "scoring=$REPLICAS" --wait --wait-timeout 600

# 2. data: items through the seed binary (temporary loopback tunnel to Postgres), users by SQL.
PGPW="$(secret_get postgres.env POSTGRES_PASSWORD)"
docker rm -f cs-load-pgtunnel >/dev/null 2>&1 || true
docker run -d --name cs-load-pgtunnel --network "$(prod_network)" -p 127.0.0.1:55998:5432 alpine/socat \
  TCP-LISTEN:5432,fork,reuseaddr TCP:postgres:5432 >/dev/null
trap 'docker rm -f cs-load-pgtunnel >/dev/null 2>&1 || true' EXIT
export PATH="$HOME/.cargo/bin:$PATH"
sleep 2
log "seeding content bank"
(cd "$ROOT" && cargo run -q --release -p clearspeak-seed -- \
  --database-url "postgres://clearspeak:${PGPW}@127.0.0.1:55998/clearspeak" --bank content/bank) >"$RUN/seed.log" 2>&1 || { tail -5 "$RUN/seed.log"; exit 1; }
docker rm -f cs-load-pgtunnel >/dev/null 2>&1 || true

CA="$RUN/ca.crt"
"$ROOT/scripts/prod.sh" trust-ca "$CA" >/dev/null
log "registering the template learner"
curl -fsS --cacert "$CA" -o /dev/null -X POST https://localhost:8443/v1/auth/register -H 'content-type: application/json' -d \
  '{"email":"load-template@example.invalid","password":"correct-horse-battery-staple","l1":"zh","age_confirmed":true,"consents":[{"type":"terms_of_service","policy_version":"2026-11-01","granted":true},{"type":"privacy_policy","policy_version":"2026-11-01","granted":true},{"type":"audio_processing","policy_version":"2026-11-01","granted":true}]}' \
  || log "template learner already exists (ok)"
python3 -I "$ROOT/qa/load/seed_users.py" --count "$VUS" --out "$RUN/tokens.json"

# 3. audio fixture: a real speech clip in real mode, else a 2 s synthetic clip.
python3 -I - "$RUN/fixture.wav" "${LOAD_WAV:-$HOME/languageapp-phase0-speech-ai/ml/data/speechocean762/WAVE/SPEAKER0003/000030012.WAV}" "$MODE" <<'PY'
import math, pathlib, shutil, struct, sys, wave
out, src, mode = sys.argv[1:4]
if mode == "real" and pathlib.Path(src).exists():
    shutil.copy(src, out)
else:
    rate = 16000
    frames = [int(9000 * 0.5 * (1 + math.sin(2 * math.pi * 3 * n / rate)) * sum(math.sin(2 * math.pi * f * n / rate) / (i + 1) for i, f in enumerate((140, 280, 420))) / 2) for n in range(rate * 2)]
    with wave.open(out, "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(rate); w.writeframes(struct.pack(f"<{len(frames)}h", *frames))
PY

# 4. run k6 on the compose network (it maps localhost:8443 to the edge container).
EDGE_IP="$(docker inspect -f "{{(index .NetworkSettings.Networks \"$(prod_network)\").IPAddress}}" "$(dc ps -q edge)")"
{
  echo "date_utc=$(date -u +%FT%TZ)"; echo "mode=$MODE"; echo "scoring_replicas=$REPLICAS"; echo "vus=$VUS hold=$HOLD ramp=$RAMP think_s=$THINK_S"
  echo "loadavg_before=$(uptime | sed 's/.*load averages*: //')"
  echo "docker_vm=$(docker info --format '{{.NCPU}} cpus, {{.MemTotal}} bytes')"
  [ "$MODE" = fake ] && echo "fake_scoring_delay_ms=${FAKE_SCORING_DELAY_MS:-120}"
} >"$RUN/conditions.txt"
( while sleep 20; do date -u +%T; docker stats --no-stream --format '{{.Name}} cpu={{.CPUPerc}} mem={{.MemUsage}}' | grep clearspeak-prod; done >>"$RUN/stats.txt" 2>&1 ) &
STATS_PID=$!
log "k6: $VUS VUs, ramp $RAMP, hold $HOLD"
set +e
docker run --rm --network "$(prod_network)" -v "$RUN:/work" -v "$ROOT/qa/load/k6:/scripts:ro" \
  -e TARGET_IP="$EDGE_IP" -e VUS="$VUS" -e HOLD="$HOLD" -e RAMP="$RAMP" -e THINK_S="$THINK_S" \
  grafana/k6:1.2.3 run --summary-export /work/summary.json /scripts/core-loop.js 2>&1 | tee "$RUN/k6.log" | tail -45
K6_RC=${PIPESTATUS[0]}
set -e
kill "$STATS_PID" 2>/dev/null || true
echo "loadavg_after=$(uptime | sed 's/.*load averages*: //')" >>"$RUN/conditions.txt"
log "results in $RUN (k6 exit code $K6_RC; non-zero means a threshold failed)"
[ "${KEEP_UP:-0}" = 1 ] || log "stack left running; stop with: qa/load/run.sh down"
exit "$K6_RC"
