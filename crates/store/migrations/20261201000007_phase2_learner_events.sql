-- Phase 2 (P2-BE-1, P2-BE-2): learner model, sessions, placement, coach, prosody,
-- transactional event outbox and consumer dedupe. docs/phase2-plan.md, interface 8.

-- Learning sessions: lifecycle, the selector's pending pick, the learner snapshot at
-- start (for the summary) and the stored summary (end is idempotent).
-- `plan` holds a SessionPlan, or a PlacementState for kind = 'placement'.
ALTER TABLE sessions
    ADD COLUMN status         text NOT NULL DEFAULT 'active'
                                  CHECK (status IN ('active', 'completed', 'abandoned')),
    ADD COLUMN current_choice jsonb CHECK (current_choice IS NULL OR jsonb_typeof(current_choice) = 'object'),
    ADD COLUMN learner_before jsonb CHECK (learner_before IS NULL OR jsonb_typeof(learner_before) = 'object'),
    ADD COLUMN summary        jsonb CHECK (summary IS NULL OR jsonb_typeof(summary) = 'object'),
    ADD COLUMN updated_at     timestamptz NOT NULL DEFAULT now(),
    ADD CONSTRAINT sessions_plan_object CHECK (plan IS NULL OR jsonb_typeof(plan) = 'object'),
    ADD CONSTRAINT sessions_status_ended CHECK (status = 'active' OR ended_at IS NOT NULL);

-- Sessions from before Phase 2 that already ended.
UPDATE sessions SET status = 'completed' WHERE ended_at IS NOT NULL;

-- At most one active learning session and one active placement per learner.
CREATE UNIQUE INDEX sessions_one_active_practice ON sessions (user_id)
    WHERE status = 'active' AND kind <> 'placement';
CREATE UNIQUE INDEX sessions_one_active_placement ON sessions (user_id)
    WHERE status = 'active' AND kind = 'placement';

CREATE TRIGGER sessions_set_updated_at BEFORE UPDATE ON sessions
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

ALTER TABLE user_profiles ADD COLUMN placement_completed_at timestamptz;

-- Current learner-model state per (user, skill): MasteryState JSON plus the columns
-- the dashboard filters on.
CREATE TABLE mastery_states (
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    skill_id   skill_id NOT NULL,
    state      jsonb NOT NULL CHECK (jsonb_typeof(state) = 'object'),
    p_mastery  real NOT NULL CHECK (p_mastery BETWEEN 0 AND 1),
    due_at     timestamptz,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, skill_id),
    CHECK ((state ->> 'skill_id') = skill_id::text)
);

CREATE INDEX mastery_states_due_idx ON mastery_states (user_id, due_at) WHERE due_at IS NOT NULL;

-- Evidence folded into the model: one row per (attempt, skill). Primary key = the
-- idempotency key of SkillEvidence. Keeps the stream replayable and feeds the
-- per-day history in any time zone.
CREATE TABLE skill_evidence (
    attempt_id  uuid NOT NULL REFERENCES attempts (id) ON DELETE CASCADE,
    skill_id    skill_id NOT NULL,
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    evidence    jsonb NOT NULL CHECK (jsonb_typeof(evidence) = 'object'),
    p_after     real NOT NULL CHECK (p_after BETWEEN 0 AND 1),
    observed_at timestamptz NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (attempt_id, skill_id)
);

CREATE INDEX skill_evidence_user_skill_idx ON skill_evidence (user_id, skill_id, observed_at);

-- Daily mastery per skill (UTC days): last p_mastery of the day and evidence count.
CREATE TABLE mastery_daily (
    user_id   uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    skill_id  skill_id NOT NULL,
    day       date NOT NULL,
    p_mastery real NOT NULL CHECK (p_mastery BETWEEN 0 AND 1),
    attempts  integer NOT NULL CHECK (attempts >= 0),
    PRIMARY KEY (user_id, skill_id, day)
);

-- Streaks and activity: scored attempts per user by time.
CREATE INDEX attempts_user_scored_idx ON attempts (user_id, scored_at) WHERE status = 'scored';

-- Prosody detail (pitch contour, syllables) behind GET /v1/attempts/{id}/prosody.
CREATE TABLE attempt_prosody (
    attempt_id uuid PRIMARY KEY REFERENCES attempts (id) ON DELETE CASCADE,
    detail     jsonb NOT NULL CHECK (jsonb_typeof(detail) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((detail ->> 'attempt_id') = attempt_id::text)
);

-- Final coach text per attempt (GET /v1/attempts/{id}/coach, WS coach.done).
CREATE TABLE coach_messages (
    attempt_id uuid PRIMARY KEY REFERENCES attempts (id) ON DELETE CASCADE,
    text       text NOT NULL CHECK (length(text) <= 4000),
    source     text NOT NULL CHECK (source IN ('llm', 'cache', 'template')),
    provider   text,
    model      text,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- Transactional outbox: events are written in the same transaction as the state
-- change and relayed to NATS (or the in-process bus) afterwards. At-least-once;
-- dedupe_key is the Nats-Msg-Id.
CREATE TABLE event_outbox (
    id           bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    dedupe_key   text NOT NULL UNIQUE CHECK (length(dedupe_key) BETWEEN 1 AND 256),
    subject      text NOT NULL CHECK (subject IN ('attempt.scored', 'mastery.updated',
                     'session.completed', 'placement.completed', 'consent.revoked')),
    payload      jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    created_at   timestamptz NOT NULL DEFAULT now(),
    published_at timestamptz,
    attempts     integer NOT NULL DEFAULT 0,
    last_error   text
);

CREATE INDEX event_outbox_pending_idx ON event_outbox (id) WHERE published_at IS NULL;

-- Consumer-side idempotency: written in the same transaction as the state change.
CREATE TABLE processed_events (
    consumer     text NOT NULL CHECK (consumer ~ '^[a-z][a-z0-9-]{0,63}$'),
    dedupe_key   text NOT NULL CHECK (length(dedupe_key) BETWEEN 1 AND 256),
    processed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (consumer, dedupe_key)
);

-- Local stand-in for ClickHouse. Only events of users with an active `analytics`
-- consent are written (analytics-sink consumer).
CREATE TABLE analytics_events (
    dedupe_key text PRIMARY KEY,
    subject    text NOT NULL,
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    payload    jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    ts         timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX analytics_events_user_idx ON analytics_events (user_id, ts);
