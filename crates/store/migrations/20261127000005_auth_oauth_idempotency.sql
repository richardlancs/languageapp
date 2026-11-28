-- Schema v1, part 5 (P1-BE-1, P1-BE-3): auth sessions, OAuth identities and
-- login state, idempotency keys for attempt creation, stored feedback.
--
-- Auth sessions live in Postgres (not Redis, as part 2 anticipated): Phase 1 runs
-- without Redis, and a revocation must survive a restart. Only SHA-256 hashes of
-- the opaque tokens are stored, so a database leak does not leak live sessions.

CREATE TABLE auth_sessions (
    id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- SHA-256 of the opaque session token (cookie cs_session / Bearer).
    token_hash bytea NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    -- SHA-256 of the CSRF token handed out with this session (cookie cs_csrf).
    csrf_hash  bytea NOT NULL CHECK (length(csrf_hash) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    CHECK (expires_at > created_at),
    CHECK (revoked_at IS NULL OR revoked_at >= created_at)
);

CREATE INDEX auth_sessions_user_live_idx ON auth_sessions (user_id) WHERE revoked_at IS NULL;
-- Cleanup job: delete rows past expiry.
CREATE INDEX auth_sessions_expires_idx ON auth_sessions (expires_at);

-- External identities (OIDC `iss`-scoped subject) linked to a user.
CREATE TABLE oauth_identities (
    id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    provider   text NOT NULL CHECK (provider ~ '^[a-z][a-z0-9_]{0,31}$'),
    subject    text NOT NULL CHECK (length(subject) BETWEEN 1 AND 255),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (provider, subject)
);

CREATE INDEX oauth_identities_user_idx ON oauth_identities (user_id);

-- In-flight OIDC authorization-code + PKCE logins. Single use, short lived.
CREATE TABLE oauth_login_states (
    -- SHA-256 of the `state` parameter.
    state_hash    bytea PRIMARY KEY CHECK (length(state_hash) = 32),
    provider      text NOT NULL CHECK (provider ~ '^[a-z][a-z0-9_]{0,31}$'),
    -- PKCE code_verifier (RFC 7636); needed in clear for the token exchange.
    pkce_verifier text NOT NULL CHECK (length(pkce_verifier) BETWEEN 43 AND 128),
    nonce         text NOT NULL CHECK (length(nonce) BETWEEN 16 AND 128),
    -- Relative path in the web app to land on after login.
    return_to     text NOT NULL DEFAULT '/' CHECK (return_to ~ '^/' AND length(return_to) <= 512),
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    CHECK (expires_at > created_at)
);

CREATE INDEX oauth_login_states_expires_idx ON oauth_login_states (expires_at);

-- Idempotency-Key handling for POST /v1/attempts (24 h replay window).
CREATE TABLE idempotency_keys (
    user_id         uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    key             text NOT NULL CHECK (length(key) BETWEEN 8 AND 128),
    -- SHA-256 of the canonical request, to detect a key reused for another request.
    request_hash    bytea NOT NULL CHECK (length(request_hash) = 32),
    -- Attempt reserved for this key (no FK: reserved before the attempt row exists).
    attempt_id      uuid NOT NULL,
    -- NULL while the first request is still in progress.
    response_status smallint CHECK (response_status BETWEEN 200 AND 599),
    response_body   jsonb,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, key),
    CHECK ((response_status IS NULL) = (response_body IS NULL))
);

CREATE INDEX idempotency_keys_created_idx ON idempotency_keys (created_at);

-- Learner-facing tips from the feedback composer, stored with the result so
-- GET /v1/attempts/{id} and attempt.result return the same content.
ALTER TABLE attempt_results
    ADD COLUMN feedback jsonb NOT NULL DEFAULT '[]'
        CHECK (jsonb_typeof(feedback) = 'array');

-- OAuth sign-ups have no L1 until onboarding sets it (PATCH /v1/me).
-- Email/password registration still requires it (enforced by the API).
ALTER TABLE user_profiles ALTER COLUMN l1 DROP NOT NULL;
