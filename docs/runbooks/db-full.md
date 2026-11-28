# Database full or saturated

Alerts: `PostgresDatabaseLarge` (size above the budget in the rule, default 8 GiB), `PostgresConnectionsHigh` (over 80% of `max_connections`, 200 in the prod profile), `PostgresDown`. Disk exhaustion shows as Postgres crash-looping with `No space left on device` in its logs.

## Triage
1. `docker compose -f infra/docker-compose.prod.yml --profile prod exec postgres sh -c 'psql -U "$POSTGRES_USER" "$POSTGRES_DB"'`.
2. Space: `SELECT relname, pg_size_pretty(pg_total_relation_size(oid)) FROM pg_class WHERE relkind='r' ORDER BY pg_total_relation_size(oid) DESC LIMIT 10;` and `docker system df -v` for the volume and the Docker VM disk (Docker Desktop: Settings, Resources, Disk image size).
3. Connections: `SELECT state, count(*) FROM pg_stat_activity GROUP BY 1;` and long queries `SELECT pid, now()-query_start AS age, left(query,80) FROM pg_stat_activity WHERE state <> 'idle' ORDER BY age DESC LIMIT 10;`. The gateway pool is 20 connections per gateway instance; many instances times 20 can exceed the limit.

## Fix, least destructive first
1. **Take a backup before anything else if the database is still up:** `scripts/backup.sh`.
2. Kill a runaway query: `SELECT pg_terminate_backend(<pid>);`.
3. Reclaim space: `VACUUM (VERBOSE, ANALYZE) <table>;` (plain VACUUM does not block writes; `VACUUM FULL` locks the table, avoid under load). Expired sessions: rows in `auth_sessions` past `expires_at` can be deleted. Audio rows and objects follow the retention sweep (`RETENTION_SWEEP_SECS`); check it is running (gateway logs).
4. Grow the volume or the Docker VM disk, then restart Postgres. Locally: raise the disk image limit in Docker Desktop.
5. Connections: lower the gateway pool, add a pooler (PgBouncer) before adding gateway replicas, or raise `max_connections` in the compose `postgres` command (each connection costs memory; keep the container memory limit in step).
6. Never delete files inside the data directory by hand, and never `DROP` tables to save space without a verified backup (`scripts/restore-drill.sh`).

## Prevent
Tune the size alert to the real volume size. Review retention (`docs/security/`) so recordings and attempts do not grow without bound. Run the restore drill after any schema change that adds a large table.
