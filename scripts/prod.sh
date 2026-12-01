#!/usr/bin/env bash
# Local production-like stack (infra/docker-compose.prod.yml): release images, TLS at the edge,
# secrets from env files, healthchecks, restart policies, resource limits, observability.
#
#   scripts/prod.sh init-secrets        create infra/prod/secrets/*.env (idempotent, mode 600)
#   scripts/prod.sh up [--no-build]     build release images, start the stack, wait until healthy
#   scripts/prod.sh down [--volumes]    stop and remove containers (volumes kept unless --volumes)
#   scripts/prod.sh status              containers, health, resource use
#   scripts/prod.sh logs [service]      follow logs
#   scripts/prod.sh scale <svc> <n>     run n replicas of scoring (or api-gateway is NOT scalable yet)
#   scripts/prod.sh trust-ca [file]     write Caddy's local root CA certificate (default ./caddy-root.crt)
#   scripts/prod.sh config              validate the compose file for every profile
#   scripts/prod.sh backup | restore <dir> | drill      see scripts/backup.sh, restore.sh, restore-drill.sh
#
# Model files (scoring): set MODEL_PATH, LEXICON_PATH, MDD_MODEL_PATH in the shell or in .env; their
# directories are mounted read-only. Without MODEL_PATH, scoring starts without a model (unhealthy
# for real scoring); the load test swaps in the fake (qa/load/run.sh).
set -euo pipefail
# shellcheck source=prod-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/prod-lib.sh"

rand_hex() { openssl rand -hex "${1:-16}"; }

write_secret_file() { # name  (content on stdin); never overwrites
  local f="$SECRETS_DIR/$1"
  if [ -e "$f" ]; then cat >/dev/null; return 0; fi
  (umask 077; cat >"$f")
  log "created infra/prod/secrets/$1"
}

cmd_init_secrets() {
  need openssl "macOS ships with it."
  mkdir -p "$SECRETS_DIR"
  chmod 700 "$SECRETS_DIR"
  # Derive shared values from an already-generated file so re-runs stay consistent.
  local pg_pw s3_key s3_secret scoring_secret grafana_pw
  if [ -f "$SECRETS_DIR/postgres.env" ]; then pg_pw="$(secret_get postgres.env POSTGRES_PASSWORD)"; else pg_pw="$(rand_hex 16)"; fi
  if [ -f "$SECRETS_DIR/s3.env" ]; then
    s3_key="$(secret_get s3.env S3_ACCESS_KEY_ID)"; s3_secret="$(secret_get s3.env S3_SECRET_ACCESS_KEY)"
  else s3_key="prod$(rand_hex 6)"; s3_secret="$(rand_hex 20)"; fi
  if [ -f "$SECRETS_DIR/scoring.env" ]; then scoring_secret="$(secret_get scoring.env SCORING_SHARED_SECRET)"; else scoring_secret="$(rand_hex 24)"; fi
  grafana_pw="$(rand_hex 12)"

  write_secret_file postgres.env <<EOT
POSTGRES_USER=clearspeak
POSTGRES_DB=clearspeak
POSTGRES_PASSWORD=$pg_pw
EOT
  write_secret_file s3.env <<EOT
S3_ACCESS_KEY_ID=$s3_key
S3_SECRET_ACCESS_KEY=$s3_secret
AWS_ACCESS_KEY_ID=$s3_key
AWS_SECRET_ACCESS_KEY=$s3_secret
S3_BUCKET_AUDIO=clearspeak-audio
S3_BUCKET_REFERENCE=clearspeak-reference
EOT
  write_secret_file scoring.env <<EOT
SCORING_SHARED_SECRET=$scoring_secret
EOT
  write_secret_file gateway.env <<EOT
DATABASE_URL=postgres://clearspeak:$pg_pw@postgres:5432/clearspeak
SCORING_SHARED_SECRET=$scoring_secret
S3_ACCESS_KEY_ID=$s3_key
S3_SECRET_ACCESS_KEY=$s3_secret
S3_BUCKET_AUDIO=clearspeak-audio
S3_BUCKET_REFERENCE=clearspeak-reference
DSAR_HASH_SALT=$(rand_hex 16)
STRIPE_SECRET_KEY=sk_test_local_stripe_mock_only
STRIPE_WEBHOOK_SECRET=whsec_local_stripe_mock_only
EOT
  write_secret_file pgexporter.env <<EOT
DATA_SOURCE_NAME=postgresql://clearspeak:$pg_pw@postgres:5432/clearspeak?sslmode=disable
EOT
  write_secret_file grafana.env <<EOT
GF_SECURITY_ADMIN_USER=admin
GF_SECURITY_ADMIN_PASSWORD=$grafana_pw
EOT
  # Files created by an older version of this script gain newer keys without being rewritten.
  grep -q '^DSAR_HASH_SALT=' "$SECRETS_DIR/gateway.env" || printf 'DSAR_HASH_SALT=%s\n' "$(rand_hex 16)" >>"$SECRETS_DIR/gateway.env"
  chmod 600 "$SECRETS_DIR"/*.env
  log "secrets ready (values are not printed; read them from infra/prod/secrets/)"
}

# Model env -> bind-mount directories (same convention as scripts/staging.sh).
export_model_mounts() {
  if [ -f "$ROOT/.env" ]; then
    set -a
    # shellcheck disable=SC1091
    . "$ROOT/.env"
    set +a
  fi
  if [ -n "${MODEL_PATH:-}" ]; then
    [ -f "$MODEL_PATH" ] || die "MODEL_PATH=$MODEL_PATH does not exist"
    CS_MODEL_DIR="$(cd "$(dirname "$MODEL_PATH")" && pwd)"; export CS_MODEL_DIR
    CS_MODEL_FILE="$(basename "$MODEL_PATH")"; export CS_MODEL_FILE
  fi
  if [ -n "${LEXICON_PATH:-}" ] && [ -f "$LEXICON_PATH" ]; then
    CS_LEXICON_DIR="$(cd "$(dirname "$LEXICON_PATH")" && pwd)"; export CS_LEXICON_DIR
    CS_LEXICON_FILE="$(basename "$LEXICON_PATH")"; export CS_LEXICON_FILE
  fi
  # An empty MDD_MODEL_PATH would mount nothing and the service would fall back to the GOP threshold
  # baseline, a classifier we never evaluated with this model. Use the committed one.
  if [ -z "${MDD_MODEL_PATH:-}" ] && [ -f "$ROOT/ml/mdd/model/mdd-gbdt-v3.json" ]; then
    MDD_MODEL_PATH="$ROOT/ml/mdd/model/mdd-gbdt-v3.json"; export MDD_MODEL_PATH
  fi
  if [ -n "${MDD_MODEL_PATH:-}" ] && [ -f "$MDD_MODEL_PATH" ]; then
    CS_MDD_DIR="$(cd "$(dirname "$MDD_MODEL_PATH")" && pwd)"; export CS_MDD_DIR
    CS_MDD_FILE="$(basename "$MDD_MODEL_PATH")"; export CS_MDD_FILE
  fi
  mkdir -p "$ROOT/.dev/empty"
}

# Print the model, classifier and (after start) the self-test result the scoring service runs with.
# The service itself refuses to start when the pair was not evaluated (SCORING_SELF_TEST, see
# crates/scoring/src/config.rs); this only makes the pair visible.
print_stack() {
  local when="$1"
  if [ "$when" = before ]; then
    if [ -n "${MODEL_PATH:-}" ] && [ -f "$MODEL_PATH" ]; then
      echo "model:       $(basename "$MODEL_PATH") sha256 $(shasum -a 256 "$MODEL_PATH" | cut -d' ' -f1)  (MODEL_VERSION=${MODEL_VERSION:-local})"
    else
      echo "model:       none"
    fi
    if [ -n "${MDD_MODEL_PATH:-}" ] && [ -f "$MDD_MODEL_PATH" ]; then
      echo "classifier:  $(basename "$MDD_MODEL_PATH") $(python3 - "$MDD_MODEL_PATH" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
fs = d.get("feature_source")
print("version %s, feature_source %s" % (d.get("version", "?"), json.dumps(fs) if fs else "not declared (format before v3)"))
PY
)"
    else
      echo "classifier:  none (GOP threshold baseline)"
    fi
    echo "self-test:   ${SCORING_SELF_TEST:-on} (the service refuses to start on a mismatch)"
  else
    local line
    line="$(pcompose --profile prod logs scoring 2>/dev/null | grep -E 'self-test|SCORING_SELF_TEST' | tail -n 1 | sed 's/\x1b\[[0-9;]*m//g' || true)"
    echo "self-test result: ${line:-no self-test line in the scoring log}"
  fi
}

cmd_up() {
  need_docker
  cmd_init_secrets
  export_model_mounts
  local build=(--build)
  [ "${1:-}" = "--no-build" ] && build=()
  # F-02: scoring must never run without the shared secret in this profile.
  [ -n "$(secret_get scoring.env SCORING_SHARED_SECRET)" ] || die "SCORING_SHARED_SECRET is empty in infra/prod/secrets/scoring.env"
  [ "$(secret_get gateway.env SCORING_SHARED_SECRET)" = "$(secret_get scoring.env SCORING_SHARED_SECRET)" ] || die "gateway.env and scoring.env disagree on SCORING_SHARED_SECRET"
  [ "$(secret_get gateway.env DSAR_HASH_SALT | wc -c)" -ge 17 ] || die "DSAR_HASH_SALT in gateway.env must be at least 16 characters (delete gateway.env and rerun init-secrets)"
  [ -n "${MODEL_PATH:-}" ] || warn "MODEL_PATH is empty: scoring starts without a model"
  print_stack before
  [ -f "$ROOT/web/app/pnpm-lock.yaml" ] || die "web/app/pnpm-lock.yaml missing; the web image needs it"
  log "starting the prod profile (first build compiles release binaries; this is slow)"
  pcompose --profile prod up -d "${build[@]}" --wait --wait-timeout 600
  echo
  print_stack after
  echo "site:       https://localhost:${EDGE_HTTPS_PORT:-8443}   (run: scripts/prod.sh trust-ca)"
  echo "grafana:    http://127.0.0.1:${GRAFANA_PORT:-3300}   (user admin; password in infra/prod/secrets/grafana.env)"
  echo "prometheus: http://127.0.0.1:${PROMETHEUS_PORT:-9091}"
  echo "mailpit:    http://127.0.0.1:${MAILPIT_UI_PORT:-8026}"
}

cmd_down() {
  need_docker
  if [ "${1:-}" = "--volumes" ]; then pcompose --profile prod down -v; else pcompose --profile prod down; fi
}

cmd_status() {
  need_docker
  pcompose --profile prod ps -a
  echo
  local ids
  mapfile -t ids < <(pcompose --profile prod ps -q 2>/dev/null)
  [ "${#ids[@]}" -gt 0 ] && docker stats --no-stream --format 'table {{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}' "${ids[@]}" || true
}

cmd_scale() {
  need_docker
  local svc="${1:-}" n="${2:-}"
  [ "$svc" = scoring ] || die "only 'scoring' is stateless and balanced by the edge; got '$svc'"
  case "$n" in ''|*[!0-9]*) die "usage: prod.sh scale scoring <n>" ;; esac
  [ "$n" -ge 1 ] || die "replica count must be >= 1"
  export_model_mounts
  pcompose --profile prod up -d --no-recreate --scale "scoring=$n" --wait scoring
  log "scoring replicas: $n (the edge re-resolves DNS every 5 s)"
}

cmd_trust_ca() {
  need_docker
  local out="${1:-$PWD/caddy-root.crt}"
  pcompose --profile prod exec -T edge cat /data/caddy/pki/authorities/local/root.crt >"$out"
  log "wrote $out. Use: curl --cacert $out https://localhost:${EDGE_HTTPS_PORT:-8443}/healthz"
  echo "To trust it system-wide on macOS (asks for your password): sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain $out"
}

cmd_config() {
  need_docker
  cmd_init_secrets >/dev/null
  mkdir -p "$ROOT/.dev/empty"
  local p
  for p in prod observability; do
    pcompose --profile "$p" config --quiet
    echo "profile $p: ok"
  done
}

case "${1:-help}" in
  init-secrets) cmd_init_secrets ;;
  up) shift; cmd_up "${1:-}" ;;
  down) shift; cmd_down "${1:-}" ;;
  status) cmd_status ;;
  logs) shift; need_docker; pcompose --profile prod logs -f --tail 100 "$@" ;;
  scale) shift; cmd_scale "${1:-}" "${2:-}" ;;
  trust-ca) shift; cmd_trust_ca "${1:-}" ;;
  config) cmd_config ;;
  backup) shift; exec "$(dirname "${BASH_SOURCE[0]}")/backup.sh" "$@" ;;
  restore) shift; exec "$(dirname "${BASH_SOURCE[0]}")/restore.sh" "$@" ;;
  drill) shift; exec "$(dirname "${BASH_SOURCE[0]}")/restore-drill.sh" "$@" ;;
  *) sed -n '2,19p' "$0"; [ "${1:-help}" = help ] || exit 2 ;;
esac
