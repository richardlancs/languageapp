# Backup and restore

## What is backed up
- Postgres: `pg_dump -Fc` of the application database (custom format, no ownership).
- Object storage: both S3 buckets (recordings and reference audio) synced to disk.
- A `MANIFEST.txt` and `SHA256SUMS` per backup; restore verifies the checksums first.
Everything else is rebuildable: images from git, content from `content/`, dashboards from `infra/observability/`. Secrets in `infra/prod/secrets/` are **not** in the backup: store them in a password manager.

## Take a backup
```sh
scripts/backup.sh            # infra/prod/backups/<UTC timestamp>/, keeps the newest 7
```
Safe under traffic (pg_dump is a consistent snapshot; S3 sync copies what exists at that time, so recordings uploaded during the copy may be missing from the dump's point in time: restore both and let the gateway's retention sweep reconcile abandoned attempts). RPO equals the interval between backups. Schedule it (cron/launchd locally; a managed scheduler in a real deployment) and copy the directory off the machine.

## Restore drill (run monthly, and after schema changes)
```sh
scripts/restore-drill.sh     # backup -> restore into scratch DB and buckets -> compare -> clean up
```
It fails (exit 1) if any table's row count or either bucket's object count or total size differs from live data, and prints backup and restore durations (the RTO for the current data size). Record the result and date in the incident log.

## Real restore
1. Declare the incident, stop writes: `docker compose -f infra/docker-compose.prod.yml --profile prod stop api-gateway`.
2. Optionally keep the damaged state: `scripts/backup.sh`.
3. Inspect first, in scratch: `scripts/restore.sh <backup-dir> --scratch` (database `clearspeak_restore`, buckets `<name>-restore`). Compare with `scripts/restore-drill.sh --keep-scratch` style queries.
4. Replace: `scripts/restore.sh <backup-dir> --in-place --confirm-replace-data`. This drops and recreates the production database and overwrites bucket contents. It cannot be undone except from another backup.
5. Start the gateway, verify (`/healthz`, one attempt, row counts), then announce data loss window = time of backup to time of incident.

Credentials: restoring with `--in-place` reuses the secrets in `infra/prod/secrets/`; if the Postgres password differs from the one the dump was taken with, nothing changes (dumps hold no passwords, `--no-owner`).
