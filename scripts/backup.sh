#!/usr/bin/env bash
# Back up the local prod stack: Postgres (pg_dump custom format) and both S3 buckets (aws s3 sync),
# plus a manifest with sha256 checksums. Safe to run while the stack serves traffic.
#
#   scripts/backup.sh [--keep N]       write infra/prod/backups/<UTC timestamp>/ and keep the newest N (default 7)
#
# Env: BACKUP_DIR (default infra/prod/backups, git-ignored).
# RPO of this scheme is the interval you run it at; restore steps: docs/runbooks/backup-restore.md.
set -euo pipefail
# shellcheck source=prod-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/prod-lib.sh"

KEEP=7
if [ "${1:-}" = "--keep" ]; then KEEP="${2:?--keep needs a number}"; fi
need_docker

TS="$(date -u +%Y%m%dT%H%M%SZ)"
OUT="$BACKUP_DIR/$TS"
mkdir -p "$OUT/s3"
start=$(date +%s)

log "postgres: pg_dump -Fc"
# shellcheck disable=SC2016  # variables expand inside the container on purpose
pcompose exec -T postgres sh -c 'exec pg_dump -Fc --no-owner -U "$POSTGRES_USER" "$POSTGRES_DB"' >"$OUT/postgres.dump"
[ -s "$OUT/postgres.dump" ] || die "empty pg_dump output"

log "s3: sync buckets"
for b in "$(secret_get s3.env S3_BUCKET_AUDIO)" "$(secret_get s3.env S3_BUCKET_REFERENCE)"; do
  mkdir -p "$OUT/s3/$b"
  docker run --rm --network "$(prod_network)" --env-file "$SECRETS_DIR/s3.env" \
    -e AWS_DEFAULT_REGION=us-east-1 -v "$OUT/s3/$b:/out" amazon/aws-cli:2.17.0 \
    --endpoint-url http://s3.localhost:19433 s3 sync "s3://$b" /out --only-show-errors
done

log "manifest"
(
  cd "$OUT"
  {
    echo "created_utc=$TS"
    echo "duration_seconds=$(( $(date +%s) - start ))"
    echo "postgres_dump_bytes=$(wc -c <postgres.dump | tr -d ' ')"
    echo "s3_objects=$(find s3 -type f | wc -l | tr -d ' ')"
  } >MANIFEST.txt
  sums="$(find . -type f ! -name SHA256SUMS ! -name MANIFEST.txt -print0 | sort -z | xargs -0 shasum -a 256)"
  printf '%s\n' "$sums" >SHA256SUMS
)
log "backup written to $OUT ($(du -sh "$OUT" | cut -f1))"

# Retention: keep the newest $KEEP backups.
# shellcheck disable=SC2012
old="$(ls -1d "$BACKUP_DIR"/*/ 2>/dev/null | sort -r | tail -n +"$((KEEP + 1))" || true)"
if [ -n "$old" ]; then
  while IFS= read -r d; do
    log "pruning $d"
    rm -rf "${d:?}"
  done <<<"$old"
fi
echo "$OUT"
