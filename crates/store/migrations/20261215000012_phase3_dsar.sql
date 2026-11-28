-- Phase 3 (P3-SEC-1): data-subject requests (export my data, delete my account).
--
-- dsar_jobs deliberately has NO foreign key to users: a delete job must outlive the
-- user row it erases. `user_id` is set to NULL once the deletion is verified and
-- `dsar.completed` has been published; `user_id_hash` (salted SHA-256, hex) stays as
-- the only trace, so we can still answer "did we erase this account?" without
-- keeping an identifier.

CREATE TABLE dsar_jobs (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id              uuid,
    user_id_hash         text NOT NULL CHECK (length(user_id_hash) = 64),
    kind                 text NOT NULL CHECK (kind IN ('export', 'delete')),
    status               text NOT NULL CHECK (status IN (
                             'scheduled', 'queued', 'running', 'ready',
                             'completed', 'cancelled', 'failed')),
    requested_at         timestamptz NOT NULL DEFAULT now(),
    -- Delete: when the hard delete may run (requested_at + grace period).
    scheduled_for        timestamptz,
    started_at           timestamptz,
    completed_at         timestamptz,
    -- Export: when the archive stops being downloadable and is removed.
    expires_at           timestamptz,
    size_bytes           bigint CHECK (size_bytes >= 0),
    -- Export archive object key (audio bucket, dsar/<user_id>/<job_id>.zip). Never exported.
    archive_key          text,
    -- Worker bookkeeping: retries and the last error (no personal data in messages).
    attempts             integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at      timestamptz,
    last_error           text CHECK (length(last_error) <= 2000),
    -- Export: the manifest (table row counts, audio file names). Delete: the
    -- verification result (rows and objects left per table; all zero) and the
    -- pseudonymised consent evidence kept for legal defence.
    manifest             jsonb CHECK (manifest IS NULL OR jsonb_typeof(manifest) = 'object'),
    verification         jsonb CHECK (verification IS NULL OR jsonb_typeof(verification) = 'object'),
    consent_evidence     jsonb CHECK (consent_evidence IS NULL OR jsonb_typeof(consent_evidence) = 'array'),
    -- Delete: when `dsar.completed` reached the bus (NULL = still to publish).
    event_published_at   timestamptz,
    CHECK (kind <> 'delete' OR status <> 'scheduled' OR scheduled_for IS NOT NULL)
);

-- One open job per (user, kind): the API answers 409 invalid_state on a second request.
CREATE UNIQUE INDEX dsar_jobs_one_open_key ON dsar_jobs (user_id, kind)
    WHERE user_id IS NOT NULL
      AND status IN ('scheduled', 'queued', 'running', 'failed');

CREATE INDEX dsar_jobs_user_idx ON dsar_jobs (user_id, requested_at DESC) WHERE user_id IS NOT NULL;
-- Worker poll: due scheduled deletes and queued/failed work.
CREATE INDEX dsar_jobs_due_idx ON dsar_jobs (status, scheduled_for, next_attempt_at)
    WHERE status IN ('scheduled', 'queued', 'running', 'failed');
-- Export expiry sweeper.
CREATE INDEX dsar_jobs_expiry_idx ON dsar_jobs (expires_at) WHERE status = 'ready';
-- Completion events still to publish.
CREATE INDEX dsar_jobs_unpublished_idx ON dsar_jobs (completed_at)
    WHERE kind = 'delete' AND status = 'completed' AND event_published_at IS NULL;
