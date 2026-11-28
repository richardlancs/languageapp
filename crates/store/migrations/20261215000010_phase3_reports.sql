-- Phase 3, part 10 (P3-ENG-2): weekly reports and weekly goals.

CREATE TABLE weekly_reports (
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- ISO week, for example 2026-W48.
    week       text NOT NULL CHECK (week ~ '^[0-9]{4}-W(0[1-9]|[1-4][0-9]|5[0-3])$'),
    report     jsonb NOT NULL CHECK (jsonb_typeof(report) = 'object'),
    emailed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, week),
    CHECK ((report ->> 'week') = week)
);

CREATE INDEX weekly_reports_user_week_idx ON weekly_reports (user_id, week DESC);

CREATE TABLE goals (
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    week       text NOT NULL CHECK (week ~ '^[0-9]{4}-W(0[1-9]|[1-4][0-9]|5[0-3])$'),
    kind       text NOT NULL CHECK (kind IN ('practice_minutes', 'active_days', 'skill_mastery', 'intelligibility')),
    skill_id   skill_id,
    target     real NOT NULL CHECK (target >= 0 AND target <= 10080),
    achieved_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, week),
    CHECK ((kind = 'skill_mastery') = (skill_id IS NOT NULL))
);

CREATE TRIGGER goals_set_updated_at BEFORE UPDATE ON goals
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();
