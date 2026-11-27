-- Schema v1, part 4: learning sessions, attempts and scoring results.

-- A learning session (a guided practice block), not an auth session.
CREATE TABLE sessions (
    id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind       text NOT NULL DEFAULT 'practice'
                   CHECK (kind IN ('practice', 'review', 'placement', 'free_speech', 'conversation')),
    -- Engine's plan for the session (Phase 2).
    plan       jsonb,
    started_at timestamptz NOT NULL DEFAULT now(),
    ended_at   timestamptz,
    CHECK (ended_at IS NULL OR ended_at >= started_at)
);

CREATE INDEX sessions_user_started_idx ON sessions (user_id, started_at DESC);

CREATE TABLE attempts (
    id                 uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id            uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    item_id            uuid NOT NULL REFERENCES items (id) ON DELETE RESTRICT,
    session_id         uuid REFERENCES sessions (id) ON DELETE SET NULL,
    status             text NOT NULL DEFAULT 'created'
                           CHECK (status IN ('created', 'uploaded', 'scoring', 'scored', 'failed')),
    -- Object-storage prefix audio/{user_id}/{attempt_id}/ (original + normalised).
    -- Opaque: no PII beyond the two UUIDs.
    audio_key          text UNIQUE,
    audio_mime         text,
    audio_duration_ms  integer CHECK (audio_duration_ms > 0),
    model_version      text,
    -- Machine-readable failure reason, for example audio_too_short, scoring_timeout.
    failure_code       text CHECK (failure_code ~ '^[a-z][a-z0-9_]*$'),
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    uploaded_at        timestamptz,
    scored_at          timestamptz,
    -- Retention: audio is deleted after this time unless consent extends it.
    audio_retain_until timestamptz,
    -- Set when both original and normalised audio objects have been deleted.
    audio_deleted_at   timestamptz,
    CHECK (status <> 'scored' OR scored_at IS NOT NULL),
    CHECK (status <> 'failed' OR failure_code IS NOT NULL),
    CHECK (audio_deleted_at IS NULL OR audio_key IS NOT NULL)
);

CREATE INDEX attempts_user_created_idx ON attempts (user_id, created_at);
CREATE INDEX attempts_session_idx ON attempts (session_id) WHERE session_id IS NOT NULL;
CREATE INDEX attempts_item_idx ON attempts (item_id);
-- Sweeper for attempts stuck mid-pipeline.
CREATE INDEX attempts_in_flight_idx ON attempts (updated_at)
    WHERE status IN ('uploaded', 'scoring');
-- Retention job: audio still present, oldest deadline first.
CREATE INDEX attempts_audio_retention_idx ON attempts (audio_retain_until)
    WHERE audio_key IS NOT NULL AND audio_deleted_at IS NULL;

CREATE TRIGGER attempts_set_updated_at BEFORE UPDATE ON attempts
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- The full ScoringResult (contract in docs/02-system-architecture.md) plus
-- the extracted overall score. One row per attempt: writes are idempotent on attempt_id.
CREATE TABLE attempt_results (
    attempt_id    uuid PRIMARY KEY REFERENCES attempts (id) ON DELETE CASCADE,
    result        jsonb NOT NULL,
    overall_score smallint NOT NULL CHECK (overall_score BETWEEN 0 AND 100),
    model_version text NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CHECK (jsonb_typeof(result) = 'object'),
    CHECK ((result ->> 'attempt_id') = attempt_id::text),
    CHECK ((result ->> 'overall_0_100')::smallint = overall_score),
    CHECK ((result ->> 'model_version') = model_version)
);

-- Normalised per-phone rows for analytics and the learner model.
-- A phone that exercises several skills (phone:TH and contrast:TH-S) has one row per skill.
CREATE TABLE phone_results (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    attempt_id  uuid NOT NULL REFERENCES attempts (id) ON DELETE CASCADE,
    -- Denormalised from attempts for the (user_id, skill_id) index.
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    skill_id    skill_id NOT NULL,
    word_index  smallint NOT NULL CHECK (word_index >= 0),
    phone_index smallint NOT NULL CHECK (phone_index >= 0),
    expected    arpabet_phone NOT NULL,
    -- NULL = deletion.
    recognized  arpabet_phone,
    score       smallint NOT NULL CHECK (score BETWEEN 0 AND 100),
    gop         real NOT NULL,
    confidence  real NOT NULL CHECK (confidence BETWEEN 0 AND 1),
    error       text CHECK (error IN ('substitution', 'deletion', 'insertion', 'distortion')),
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (attempt_id, word_index, phone_index, skill_id),
    CHECK (error IS DISTINCT FROM 'deletion' OR recognized IS NULL)
);

CREATE INDEX phone_results_user_skill_idx ON phone_results (user_id, skill_id);
