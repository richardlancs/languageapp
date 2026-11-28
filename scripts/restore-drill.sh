#!/usr/bin/env bash
# Restore drill: take a fresh backup, restore it into scratch resources, compare row counts of every
# table and object counts/sizes of both buckets with the live data, report RPO/RTO timings, and clean
# up. Exit code 0 means every comparison matched.
#
#   scripts/restore-drill.sh [--keep-scratch]
set -euo pipefail
# shellcheck source=prod-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/prod-lib.sh"
HERE="$(dirname "${BASH_SOURCE[0]}")"
KEEP_SCRATCH=0; [ "${1:-}" = "--keep-scratch" ] && KEEP_SCRATCH=1
need_docker

DB="$(secret_get postgres.env POSTGRES_DB)"
AUDIO="$(secret_get s3.env S3_BUCKET_AUDIO)"
REFERENCE="$(secret_get s3.env S3_BUCKET_REFERENCE)"

t0=$(date +%s)
BK="$("$HERE/backup.sh" --keep 3 | tail -1)"
t1=$(date +%s)
"$HERE/restore.sh" "$BK" --scratch
t2=$(date +%s)

# Exact row counts for every user table, as "schema.table count" lines.
counts() { # database
  pg_exec -d "$1" -At -c "
    SELECT format('%I.%I %s', schemaname, relname,
           (xpath('/row/c/text()', query_to_xml(format('select count(*) as c from %I.%I', schemaname, relname), false, true, '')))[1]::text)
    FROM pg_stat_user_tables ORDER BY 1"
}
s3_summary() { # bucket
  docker run --rm --network "$(prod_network)" --env-file "$SECRETS_DIR/s3.env" -e AWS_DEFAULT_REGION=us-east-1 \
    amazon/aws-cli:2.17.0 --endpoint-url http://s3.localhost:19433 s3 ls "s3://$1" --recursive --summarize \
    | grep -E 'Total (Objects|Size)' | tr -d ' ' | tr '\n' ' '
}

fail=0
live="$(counts "$DB")"; rest="$(counts "${DB}_restore")"
if [ "$live" = "$rest" ]; then
  log "PASS postgres: $(echo "$live" | wc -l | tr -d ' ') tables, identical row counts"
else
  fail=1; warn "FAIL postgres row counts differ"; diff <(echo "$live") <(echo "$rest") || true
fi
for b in "$AUDIO" "$REFERENCE"; do
  a="$(s3_summary "$b")"; c="$(s3_summary "$b-restore")"
  if [ "$a" = "$c" ]; then log "PASS s3 $b: $a"; else fail=1; warn "FAIL s3 $b: live [$a] restored [$c]"; fi
done
t3=$(date +%s)

if [ "$KEEP_SCRATCH" = 0 ]; then
  log "cleaning scratch database and buckets"
  pg_exec -d postgres -c "DROP DATABASE IF EXISTS \"${DB}_restore\" WITH (FORCE)" >/dev/null
  for b in "$AUDIO-restore" "$REFERENCE-restore"; do
    docker run --rm --network "$(prod_network)" --env-file "$SECRETS_DIR/s3.env" -e AWS_DEFAULT_REGION=us-east-1 \
      amazon/aws-cli:2.17.0 --endpoint-url http://s3.localhost:19433 s3 rb "s3://$b" --force >/dev/null
  done
fi
echo "timings: backup $((t1 - t0))s, restore (RTO for this data size) $((t2 - t1))s, verify $((t3 - t2))s"
echo "backup used: $BK"
if [ "$fail" = 0 ]; then echo "RESTORE DRILL PASSED"; else echo "RESTORE DRILL FAILED"; exit 1; fi
