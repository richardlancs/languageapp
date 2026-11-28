-- Phase 3 billing (P3-BE-1): Stripe customers, subscriptions, processed webhook
-- events and per-day usage counters. Stripe runs in test mode only.

CREATE TABLE billing_customers (
    user_id              uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    provider_customer_id text NOT NULL UNIQUE,
    created_at           timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE subscriptions (
    user_id                  uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    provider_subscription_id text UNIQUE,
    plan_id                  text NOT NULL CHECK (plan_id IN ('free', 'plus')),
    status                   text NOT NULL CHECK (status IN
        ('incomplete', 'trialing', 'active', 'past_due', 'canceled', 'unpaid')),
    interval                 text NOT NULL CHECK (interval IN ('month', 'year')),
    current_period_end       timestamptz NOT NULL,
    cancel_at_period_end     boolean NOT NULL DEFAULT false,
    -- Provider `created` time of the newest event applied; older events are ignored.
    last_event_at            timestamptz NOT NULL,
    created_at               timestamptz NOT NULL DEFAULT now(),
    updated_at               timestamptz NOT NULL DEFAULT now()
);
CREATE TRIGGER subscriptions_set_updated_at BEFORE UPDATE ON subscriptions
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- Idempotency + replay protection: one row per processed provider event.
CREATE TABLE billing_events (
    provider_event_id text PRIMARY KEY,
    event_type        text NOT NULL,
    user_id           uuid,
    received_at       timestamptz NOT NULL DEFAULT now()
);

-- Usage per learner-local day (`day` is computed in the learner's time zone).
CREATE TABLE usage_daily (
    user_id uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    day     date NOT NULL,
    kind    text NOT NULL CHECK (kind IN ('attempts', 'free_speech_seconds', 'conversation_turns')),
    used    integer NOT NULL CHECK (used >= 0),
    PRIMARY KEY (user_id, day, kind)
);
