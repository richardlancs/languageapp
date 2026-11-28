# DSAR runbook (export and delete)

**Code:** `crates/dsar` (`DsarService`) · **Table:** `dsar_jobs` (migration `20261215000012_phase3_dsar.sql`) · **Contract:** `/v1/me/dsar*` in `openapi/openapi.yaml`.

## Wiring (gateway and worker)

```rust
let svc = DsarService::new(pool, audio_blobs, DsarConfig::from_env()?) // DSAR_HASH_SALT, >= 16 chars, secret
    .with_sink(Arc::new(EventsSink))              // publishes dsar.completed (subject "dsar.completed")
    .with_provider_eraser(Arc::new(StripeEraser)) // cancel subscription + delete customer
    .with_corpus_purger(Arc::new(CorpusPurge));   // training-corpus purge
tokio::spawn(async move { svc.run_forever(Duration::from_secs(60), stop_rx).await });
```

Handlers: `request_export`, `request_delete` (after re-authentication, F-08), `cancel`, `get`, `list`, `download_url` (302 to the presigned URL). Errors: `InvalidState` -> 409 `invalid_state`, `NotFound` -> 404, `Storage` -> 500.

## Lifecycle

- Export: `queued -> running -> ready` (24 h) `-> completed` (archive deleted). Archive: `dsar/<user_id>/<job_id>.zip` in the audio bucket; layout `manifest.json`, `data/<table>.json`, `audio/...`.
- Delete: `scheduled` (7 days; account blocked, sessions revoked at request) `-> running -> completed`. Cancel any time while `scheduled`.
- Failure: `failed` with `last_error`; retried with backoff (2, 4, 8, 16 minutes), then left `failed` after 5 attempts and logged at error level: **a person must look**.

## Operating

- Status: `SELECT id, kind, status, attempts, last_error, scheduled_for FROM dsar_jobs ORDER BY requested_at DESC;`
- Stuck `running` jobs are retried automatically after 15 minutes (lease).
- Re-run verification for an erased learner: `DsarService::verify_user_erased(user_id)` (zero rows left in every table with a `user_id`, `attempt_id` or `conversation_id` column, plus `event_outbox`).
- Deadline standard: complete within 30 days; target export within 48 h (retention-policy section 5).

## Restore from backup

After restoring a database backup, replay erasures: for every `dsar_jobs` row with `kind = 'delete'` and `status = 'completed'` the learner id is gone, so keep a separate list of erased user hashes (`user_id_hash`) and re-run deletion for restored users whose `DsarService::user_hash(id)` matches. (Tooling for this is not built; tracked as a follow-up.)

## Adding a table with learner data

1. Add it to `EXPORT_TABLES` and `DELETE_ORDER` (children first) in `crates/dsar/src/lib.rs`; `ANONYMISE_TABLES` only with a written reason.
2. Run `cargo test -p clearspeak-dsar` and `python3 qa/security/check_dsar_coverage.py`; both fail on a gap.
3. If it holds object keys in an `audio_key` column, nothing else is needed (prefix ending in `/` = `original` + `normalised.wav`, otherwise an exact key).
