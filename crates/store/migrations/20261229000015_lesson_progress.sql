-- API 1.4: per-learner course lesson progress. Courses and lessons live in
-- content/courses (authored) or are generated per learner ("for-you"), so the IDs
-- are text, not foreign keys. Practice-word weakness is computed from attempts at
-- read time (no word_stats table).

CREATE TABLE lesson_progress (
    user_id      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    course_id    text NOT NULL CHECK (course_id ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(course_id) <= 64),
    lesson_id    text NOT NULL CHECK (lesson_id ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(lesson_id) <= 80),
    -- Only started lessons have a row; locked/available are derived.
    status       text NOT NULL CHECK (status IN ('in_progress', 'completed')),
    best_score   smallint CHECK (best_score BETWEEN 0 AND 100),
    -- Times the lesson was started.
    attempts     integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    -- First completion.
    completed_at timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, lesson_id),
    CHECK ((status = 'completed') = (completed_at IS NOT NULL))
);

CREATE INDEX lesson_progress_user_course_idx ON lesson_progress (user_id, course_id);

CREATE TRIGGER lesson_progress_set_updated_at BEFORE UPDATE ON lesson_progress
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();
