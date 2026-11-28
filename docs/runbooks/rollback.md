# Rollback

Principle: **roll back the code, not the data.** Migrations are forward-only and applied by the gateway at start, so older gateway images must tolerate the newer schema; keep migrations backward compatible for one release (add columns, do not drop or rename in the same release).

## Images
Compose images are tagged `clearspeak/<service>:${CS_IMAGE_TAG:-local}`. Before a deploy, tag what is running so you can return to it:
```sh
docker tag clearspeak/api-gateway:local clearspeak/api-gateway:prev
docker tag clearspeak/scoring:local clearspeak/scoring:prev
docker tag clearspeak/web:local clearspeak/web:prev
```
Deploy a new build with `scripts/prod.sh up` (rebuilds `:local`). In a real environment use immutable tags (git SHA) instead of `local`.

## Roll back
1. Stop the bleeding: confirm with the dashboards that the new build is the cause (errors began at deploy time).
2. Return to the previous images (a rebuilt `:local` is replaced by the saved `:prev`):
```sh
export CS_IMAGE_TAG=prev
scripts/prod.sh up --no-build        # recreates only services whose image changed
```
3. Verify: `scripts/prod.sh status` all healthy; error ratio and p95 back to baseline on *request latency*; one attempt succeeds end to end.
4. If the new schema broke the old code, do not edit the database by hand. Restore the pre-deploy backup into scratch (`scripts/restore.sh <dir> --scratch`), compare, and decide with the data owner. A full replace is `scripts/restore.sh <dir> --in-place --confirm-replace-data` with the gateway stopped, and loses everything written since the backup.
5. Record what was rolled back and why; file the fix against the build, not the rollback.

## Before every deploy
`scripts/backup.sh` (and `scripts/restore-drill.sh` after migrations that add tables), tag current images as `:prev`, and have this page open.
