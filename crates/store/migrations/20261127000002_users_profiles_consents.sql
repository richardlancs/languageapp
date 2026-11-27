-- Schema v1, part 2: accounts, learner profiles and consent records.
-- Auth sessions (opaque tokens) live in Redis, not here.

CREATE TABLE users (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    email             text NOT NULL CHECK (length(email) BETWEEN 3 AND 320),
    email_verified_at timestamptz,
    -- argon2id PHC string; NULL for OAuth-only accounts.
    password_hash     text,
    -- ISO 3166-1 alpha-2, used for regional privacy rules.
    country_code      char(2) CHECK (country_code ~ '^[A-Z]{2}$'),
    -- 18+ self-attestation. The API refuses attempts while this is NULL.
    age_confirmed_at  timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    -- Start of the erasure workflow (DSAR delete). Row is hard-deleted later.
    deleted_at        timestamptz
);

-- One live account per email, case-insensitive.
CREATE UNIQUE INDEX users_email_live_key ON users (lower(email)) WHERE deleted_at IS NULL;

CREATE TRIGGER users_set_updated_at BEFORE UPDATE ON users
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TABLE user_profiles (
    user_id       uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    display_name  text CHECK (length(display_name) BETWEEN 1 AND 80),
    l1            l1_code NOT NULL,
    target_accent accent NOT NULL DEFAULT 'us',
    level         cefr_level,
    -- Goal slugs, for example {work_meetings, ielts}.
    goals         text[] NOT NULL DEFAULT '{}',
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);

CREATE TRIGGER user_profiles_set_updated_at BEFORE UPDATE ON user_profiles
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Consent records are append-only: revoke by setting revoked_at once,
-- re-grant by inserting a new row. Never store IP addresses here.
CREATE TABLE consents (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id        uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    consent_type   text NOT NULL CHECK (consent_type IN (
                       'terms_of_service', 'privacy_policy', 'audio_processing',
                       'audio_storage', 'model_training', 'analytics')),
    policy_version text NOT NULL CHECK (length(policy_version) BETWEEN 1 AND 64),
    granted_at     timestamptz NOT NULL DEFAULT now(),
    revoked_at     timestamptz,
    -- Where the decision was made.
    source         text NOT NULL DEFAULT 'web'
                       CHECK (source IN ('web', 'ios', 'android', 'support', 'migration')),
    -- Non-identifying context only (UI surface, locale). No IP, no user agent string.
    metadata       jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(metadata) = 'object'),
    CHECK (revoked_at IS NULL OR revoked_at >= granted_at)
);

-- At most one active grant per (user, type).
CREATE UNIQUE INDEX consents_active_key ON consents (user_id, consent_type)
    WHERE revoked_at IS NULL;
-- "Who currently allows model_training?" style queries.
CREATE INDEX consents_type_revoked_idx ON consents (consent_type, revoked_at);

-- Enforce append-only: the only permitted UPDATE sets revoked_at from NULL.
CREATE FUNCTION consents_append_only() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.id IS DISTINCT FROM OLD.id
       OR NEW.user_id IS DISTINCT FROM OLD.user_id
       OR NEW.consent_type IS DISTINCT FROM OLD.consent_type
       OR NEW.policy_version IS DISTINCT FROM OLD.policy_version
       OR NEW.granted_at IS DISTINCT FROM OLD.granted_at
       OR NEW.source IS DISTINCT FROM OLD.source
       OR NEW.metadata IS DISTINCT FROM OLD.metadata
       OR OLD.revoked_at IS NOT NULL THEN
        RAISE EXCEPTION 'consents rows are append-only; only revoked_at may be set, once'
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER consents_append_only BEFORE UPDATE ON consents
    FOR EACH ROW EXECUTE FUNCTION consents_append_only();
