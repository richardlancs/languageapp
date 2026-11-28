-- Phase 4, part 14: mobile. Drill packs, offline attempt uploads, devices and review reminders.

-- Immutable drill packs. (pack_id, version) never changes once written: pack_id is stable per
-- (user, l1, accent, size), version is a digest of the items and audio digests. The manifest
-- holds items and audio metadata only; presigned URLs are added per request.
CREATE TABLE drill_packs (
    pack_id    uuid        NOT NULL,
    version    text        NOT NULL CHECK (version ~ '^[0-9a-f]{16}$'),
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    manifest   jsonb       NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (pack_id, version)
);
CREATE INDEX drill_packs_user_idx ON drill_packs (user_id, created_at DESC);

-- sha256 and size of reference audio objects, so pack manifests can state them.
CREATE TABLE item_audio_digests (
    storage_key text        PRIMARY KEY,
    sha256      text        NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    bytes       bigint      NOT NULL CHECK (bytes >= 0),
    computed_at timestamptz NOT NULL DEFAULT now()
);

-- Offline attempts uploaded in a batch. Idempotent on (user_id, client_attempt_id).
-- local_result is the on-device first pass, kept for comparison only.
CREATE TABLE offline_attempts (
    user_id           uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    client_attempt_id uuid        NOT NULL,
    attempt_id        uuid        NOT NULL REFERENCES attempts (id) ON DELETE CASCADE,
    recorded_at       timestamptz NOT NULL,
    local_result      jsonb,
    received_at       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, client_attempt_id),
    UNIQUE (attempt_id)
);

-- Registered devices. token_key is the APNs/FCM token or the Web Push endpoint; one row per
-- (platform, token_key), re-pointed to the newest account that registers it.
CREATE TABLE devices (
    id           uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    platform     text        NOT NULL CHECK (platform IN ('web', 'ios', 'android')),
    token_key    text        NOT NULL CHECK (length(token_key) BETWEEN 1 AND 4096),
    -- Web Push only: {"p256dh": "...", "auth": "..."} (base64url).
    web_keys     jsonb,
    locale       text        NOT NULL DEFAULT 'en'
                             CHECK (locale IN ('en', 'zh-Hans', 'zh-Hant', 'ja', 'ko', 'vi', 'hi')),
    time_zone    text        CHECK (length(time_zone) BETWEEN 1 AND 64),
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (platform, token_key),
    CHECK ((platform = 'web') = (web_keys IS NOT NULL))
);
CREATE INDEX devices_user_idx ON devices (user_id);

-- Review reminder opt-in (off by default) and the learner's chosen local time.
CREATE TABLE reminder_prefs (
    user_id    uuid        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    enabled    boolean     NOT NULL DEFAULT false,
    local_time time        NOT NULL DEFAULT '19:00',
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- One row per learner per local day on which a reminder was claimed: at most one a day.
CREATE TABLE reminder_log (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    local_date date        NOT NULL,
    sent_at    timestamptz NOT NULL DEFAULT now(),
    due_count  integer     NOT NULL,
    delivered  integer     NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, local_date)
);
