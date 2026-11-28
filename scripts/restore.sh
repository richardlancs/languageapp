#!/usr/bin/env bash
# Restore a backup made by scripts/backup.sh.
#
#   scripts/restore.sh <backup-dir> --scratch              restore into scratch database
#                                                          clearspeak_restore and buckets <name>-restore
#                                                          (safe: production data is untouched)
#   scripts/restore.sh <backup-dir> --in-place --confirm-replace-data
#                                                          DROP and recreate the production database and
#                                                          overwrite bucket contents. Stop the gateway first
#                                                          (scripts/prod.sh scale ... or compose stop api-gateway).
set -euo pipefail
# shellcheck source=prod-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/prod-lib.sh"

SRC="${1:-}"; MODE="${2:-}"
[ -d "$SRC" ] || die "usage: restore.sh <backup-dir> --scratch | --in-place --confirm-replace-data"
need_docker

(cd "$SRC" && shasum -a 256 -c --quiet SHA256SUMS) \
  || die "checksum mismatch: $SRC is damaged"
log "checksums verified"

AUDIO="$(secret_get s3.env S3_BUCKET_AUDIO)"
REFERENCE="$(secret_get s3.env S3_BUCKET_REFERENCE)"
DB="$(secret_get postgres.env POSTGRES_DB)"

case "$MODE" in
  --scratch) TARGET_DB="${DB}_restore"; SUFFIX="-restore" ;;
  --in-place)
    [ "${3:-}" = "--confirm-replace-data" ] || die "--in-place replaces production data; add --confirm-replace-data"
    TARGET_DB="$DB"; SUFFIX="" ;;
  *) die "usage: restore.sh <backup-dir> --scratch | --in-place --confirm-replace-data" ;;
esac

log "postgres: recreate $TARGET_DB and pg_restore"
pg_exec -d postgres -c "DROP DATABASE IF EXISTS \"$TARGET_DB\" WITH (FORCE)" -c "CREATE DATABASE \"$TARGET_DB\""
pcompose exec -T postgres sh -c "exec pg_restore --no-owner --exit-on-error -U \"\$POSTGRES_USER\" -d \"$TARGET_DB\"" <"$SRC/postgres.dump"

for b in "$AUDIO" "$REFERENCE"; do
  tb="$b$SUFFIX"
  log "s3: sync $b -> $tb"
  docker run --rm --network "$(prod_network)" --env-file "$SECRETS_DIR/s3.env" -e AWS_DEFAULT_REGION=us-east-1 \
    -v "$SRC/s3/$b:/in:ro" amazon/aws-cli:2.17.0 --endpoint-url http://s3.localhost:19433 \
    s3api head-bucket --bucket "$tb" 2>/dev/null \
    || docker run --rm --network "$(prod_network)" --env-file "$SECRETS_DIR/s3.env" -e AWS_DEFAULT_REGION=us-east-1 \
         amazon/aws-cli:2.17.0 --endpoint-url http://s3.localhost:19433 s3 mb "s3://$tb" >/dev/null
  docker run --rm --network "$(prod_network)" --env-file "$SECRETS_DIR/s3.env" -e AWS_DEFAULT_REGION=us-east-1 \
    -v "$SRC/s3/$b:/in:ro" amazon/aws-cli:2.17.0 --endpoint-url http://s3.localhost:19433 \
    s3 sync /in "s3://$tb" --only-show-errors
done
log "restore finished (database $TARGET_DB, buckets suffix '${SUFFIX:-none}')"
