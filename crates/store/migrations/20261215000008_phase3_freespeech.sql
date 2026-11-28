-- Phase 3, part 8 (P3-ML-1 / P3-BE-2): free-speech attempts.
--
-- A free-speech attempt is an ordinary `attempts` row with `task` set (NULL = read speech).
-- Prompt items accept up to 90 s of audio (enforced by the gateway, MAX_FREE_SPEECH_MS);
-- read-speech attempts stay at 30 s. The full FreeSpeechResult (transcript, per-word scores,
-- low-confidence regions) lives in `attempt_free_speech`; `attempt_results` keeps the
-- scored-words-only ScoringResult so the Phase 1/2 attempt views keep working.

ALTER TABLE attempts ADD COLUMN task text
    CHECK (task IN ('picture_description', 'open_question', 'interview_answer', 'conversation_turn'));

CREATE TABLE attempt_free_speech (
    attempt_id            uuid PRIMARY KEY REFERENCES attempts (id) ON DELETE CASCADE,
    -- Denormalised from attempts for the per-user trend query.
    user_id               uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    task                  text NOT NULL
                              CHECK (task IN ('picture_description', 'open_question', 'interview_answer', 'conversation_turn')),
    result                jsonb NOT NULL,
    duration_ms           integer NOT NULL CHECK (duration_ms BETWEEN 0 AND 90000),
    intelligibility_0_100 smallint CHECK (intelligibility_0_100 BETWEEN 0 AND 100),
    reliable              boolean NOT NULL DEFAULT false,
    model_version         text NOT NULL,
    created_at            timestamptz NOT NULL DEFAULT now(),
    CHECK (jsonb_typeof(result) = 'object'),
    CHECK ((result ->> 'attempt_id') = attempt_id::text),
    CHECK (NOT reliable OR intelligibility_0_100 IS NOT NULL)
);

CREATE INDEX attempt_free_speech_user_idx ON attempt_free_speech (user_id, created_at);

-- Conversation turns have no catalogue item; their attempts point at this retired system
-- item (never served: retired items are excluded from listings and the engine's bank, and
-- the content seeder only ever un-retires items present in the bank).
INSERT INTO items (content_id, kind, text, level, retired_at)
VALUES ('sys-conversation-turn', 'prompt', 'Conversation turn (system item, never served).', 'A1', now())
ON CONFLICT (content_id) DO NOTHING;

-- The outbox carries the Phase 3 subjects too (clearspeak_events::subjects::ALL).
ALTER TABLE event_outbox DROP CONSTRAINT event_outbox_subject_check;
ALTER TABLE event_outbox ADD CONSTRAINT event_outbox_subject_check CHECK (subject IN (
    'attempt.scored', 'mastery.updated', 'session.completed', 'placement.completed',
    'consent.revoked', 'free_speech.scored', 'conversation.ended', 'report.generated',
    'subscription.updated', 'dsar.completed'));
