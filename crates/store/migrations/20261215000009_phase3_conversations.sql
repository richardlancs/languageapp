-- Phase 3, part 9 (P3-ENG-1): conversations with the AI partner.
--
-- Turn 0 is the partner's opening line. Learner turns link to their free-speech attempt
-- (task conversation_turn); partner turns carry the TTS audio key once synthesised.
-- Only scenario text, this conversation's turn texts, L1, level and UI language reach the LLM.

CREATE TABLE conversations (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    scenario_id text NOT NULL CHECK (scenario_id ~ '^[a-z0-9-]{1,64}$'),
    status      text NOT NULL DEFAULT 'active'
                    CHECK (status IN ('active', 'partner_turn', 'ended', 'abandoned')),
    -- ConversationSummary once ended.
    summary     jsonb CHECK (summary IS NULL OR jsonb_typeof(summary) = 'object'),
    started_at  timestamptz NOT NULL DEFAULT now(),
    ended_at    timestamptz,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CHECK (ended_at IS NULL OR ended_at >= started_at),
    CHECK ((status IN ('ended', 'abandoned')) = (ended_at IS NOT NULL))
);

CREATE INDEX conversations_user_started_idx ON conversations (user_id, started_at DESC);
-- At most one live conversation per learner.
CREATE UNIQUE INDEX conversations_one_live_idx ON conversations (user_id)
    WHERE status IN ('active', 'partner_turn');

CREATE TRIGGER conversations_set_updated_at BEFORE UPDATE ON conversations
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE conversation_turns (
    conversation_id uuid NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    turn_index      smallint NOT NULL CHECK (turn_index BETWEEN 0 AND 40),
    -- Denormalised for DSAR export/delete.
    user_id         uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role            text NOT NULL CHECK (role IN ('partner', 'learner')),
    text            text NOT NULL DEFAULT '' CHECK (length(text) <= 4000),
    attempt_id      uuid UNIQUE REFERENCES attempts (id) ON DELETE SET NULL,
    -- Object key of the partner's TTS audio (24 kHz WAV).
    audio_key       text,
    recasts         jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(recasts) = 'array'),
    latency_ms      integer CHECK (latency_ms >= 0),
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (conversation_id, turn_index),
    CHECK (role = 'learner' OR attempt_id IS NULL),
    CHECK (role = 'partner' OR audio_key IS NULL)
);

CREATE INDEX conversation_turns_user_idx ON conversation_turns (user_id);
