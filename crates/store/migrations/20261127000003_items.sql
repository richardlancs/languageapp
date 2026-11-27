-- Schema v1, part 3: exercise items and their reference audio.
-- Loaded from content/items/*.yaml by the content loader (upsert on content_id).

CREATE TABLE items (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    -- Stable ID from the content bank, for example mp-th-s-0001.
    content_id    text NOT NULL UNIQUE CHECK (content_id ~ '^[a-z0-9][a-z0-9-]*$'),
    kind          text NOT NULL CHECK (kind IN (
                      'minimal_pair', 'word', 'phrase', 'sentence', 'prompt', 'perception')),
    text          text NOT NULL CHECK (length(text) BETWEEN 1 AND 2000),
    -- Human-reviewed ARPAbet with stress digits: 'TH IH1 NG K / S IH1 NG K'.
    -- Empty for open prompts.
    phones        text NOT NULL DEFAULT '',
    skills        skill_id[] NOT NULL DEFAULT '{}',
    primary_skill skill_id,
    level         cefr_level NOT NULL,
    l1_tags       l1_code[] NOT NULL DEFAULT '{}',
    -- Sentence-stress marks (Phase 2).
    stress_marks  jsonb,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    -- Items referenced by attempts are retired, never deleted.
    retired_at    timestamptz,
    CHECK (primary_skill IS NULL OR primary_skill = ANY (skills))
);

CREATE INDEX items_skills_gin ON items USING gin (skills);
CREATE INDEX items_l1_tags_gin ON items USING gin (l1_tags);
CREATE INDEX items_kind_level_idx ON items (kind, level) WHERE retired_at IS NULL;

CREATE TRIGGER items_set_updated_at BEFORE UPDATE ON items
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE item_audio (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    item_id        uuid NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    accent         accent NOT NULL,
    voice          text NOT NULL CHECK (length(voice) BETWEEN 1 AND 64),
    -- Object-storage key; clients only ever get short-lived presigned URLs.
    storage_key    text NOT NULL UNIQUE,
    mime_type      text NOT NULL CHECK (mime_type IN ('audio/wav', 'audio/webm', 'audio/ogg', 'audio/mpeg', 'audio/mp4')),
    duration_ms    integer NOT NULL CHECK (duration_ms > 0),
    sample_rate_hz integer NOT NULL CHECK (sample_rate_hz > 0),
    source         text NOT NULL CHECK (source IN ('tts', 'human')),
    qa_status      text NOT NULL DEFAULT 'pending' CHECK (qa_status IN ('pending', 'approved', 'rejected')),
    created_at     timestamptz NOT NULL DEFAULT now(),
    UNIQUE (item_id, accent, voice)
);
