//! Course lesson progress (`lesson_progress`, API 1.4) and the attempt history the
//! word-weakness engine reads.

use sqlx::PgExecutor;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::StoreResult;

/// A `lesson_progress` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LessonProgressRow {
    /// Course.
    pub course_id: String,
    /// Lesson.
    pub lesson_id: String,
    /// `in_progress` or `completed`.
    pub status: String,
    /// Best mean overall score.
    pub best_score: Option<i16>,
    /// Times started.
    pub attempts: i32,
    /// First completion.
    pub completed_at: Option<OffsetDateTime>,
    /// Latest start or finish.
    pub updated_at: OffsetDateTime,
}

/// All of a learner's lesson rows.
pub async fn list(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<Vec<LessonProgressRow>> {
    Ok(sqlx::query_as(
        "SELECT course_id, lesson_id, status, best_score, attempts, completed_at, updated_at
         FROM lesson_progress WHERE user_id = $1 ORDER BY course_id, lesson_id",
    )
    .bind(user_id)
    .fetch_all(ex)
    .await?)
}

/// Record a start: a new `in_progress` row, or one more attempt on an existing one
/// (a completed lesson stays completed).
pub async fn start(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    course_id: &str,
    lesson_id: &str,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO lesson_progress (user_id, course_id, lesson_id, status, attempts)
         VALUES ($1, $2, $3, 'in_progress', 1)
         ON CONFLICT (user_id, lesson_id) DO UPDATE SET attempts = lesson_progress.attempts + 1,
             updated_at = now()",
    )
    .bind(user_id)
    .bind(course_id)
    .bind(lesson_id)
    .execute(ex)
    .await?;
    Ok(())
}

/// Record how a lesson session ended: keep the best score; on completion set
/// `completed` and the first completion time.
pub async fn finish(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    course_id: &str,
    lesson_id: &str,
    completed: bool,
    score: Option<i16>,
    now: OffsetDateTime,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO lesson_progress (user_id, course_id, lesson_id, status, best_score, attempts, completed_at)
         VALUES ($1, $2, $3, CASE WHEN $4 THEN 'completed' ELSE 'in_progress' END, $5, 1,
                 CASE WHEN $4 THEN $6::timestamptz END)
         ON CONFLICT (user_id, lesson_id) DO UPDATE SET
             status = CASE WHEN $4 OR lesson_progress.status = 'completed' THEN 'completed' ELSE 'in_progress' END,
             best_score = GREATEST(lesson_progress.best_score, EXCLUDED.best_score),
             completed_at = COALESCE(lesson_progress.completed_at, EXCLUDED.completed_at)",
    )
    .bind(user_id)
    .bind(course_id)
    .bind(lesson_id)
    .bind(completed)
    .bind(score)
    .bind(now)
    .execute(ex)
    .await?;
    Ok(())
}

/// One scored attempt for the weakness engine.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct WordAttemptRow {
    /// Item.
    pub item_id: Uuid,
    /// Scored at.
    pub scored_at: OffsetDateTime,
    /// Overall score.
    pub overall: i16,
    /// Distinct phone positions with a confident verdict.
    pub judged: i32,
    /// Expected phone of each confident error verdict (one per position).
    pub errors: Vec<String>,
    /// Expected phone of each confident `accented` verdict (one per position);
    /// empty for results stored before Phase 5A.
    pub accented: Vec<String>,
}

/// The learner's scored attempts of the last 180 days (newest first, at most
/// `limit`), with phone verdicts at or above `min_confidence`. One statement.
pub async fn word_history(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    min_confidence: f32,
    limit: i64,
) -> StoreResult<Vec<WordAttemptRow>> {
    Ok(sqlx::query_as(
        "SELECT a.item_id, a.scored_at, r.overall_score AS overall,
                (SELECT count(*) FROM (SELECT DISTINCT p.word_index, p.phone_index FROM phone_results p
                   WHERE p.attempt_id = a.id AND p.confidence >= $2) j)::int4 AS judged,
                COALESCE((SELECT array_agg(e.x ORDER BY e.w, e.i) FROM (
                   SELECT DISTINCT p.word_index AS w, p.phone_index AS i, p.expected::text AS x
                   FROM phone_results p
                   WHERE p.attempt_id = a.id AND p.confidence >= $2 AND p.error IS NOT NULL) e),
                   '{}') AS errors,
                COALESCE((SELECT array_agg(e.x ORDER BY e.w, e.i) FROM (
                   SELECT DISTINCT p.word_index AS w, p.phone_index AS i, p.expected::text AS x
                   FROM phone_results p
                   WHERE p.attempt_id = a.id AND p.confidence >= $2 AND p.level = 'accented') e),
                   '{}') AS accented
         FROM attempts a JOIN attempt_results r ON r.attempt_id = a.id
         WHERE a.user_id = $1 AND a.status = 'scored' AND a.scored_at IS NOT NULL
           AND a.scored_at > now() - interval '180 days'
         ORDER BY a.scored_at DESC
         LIMIT $3",
    )
    .bind(user_id)
    .bind(min_confidence)
    .bind(limit)
    .fetch_all(ex)
    .await?)
}

/// Streak inputs with and without one session's attempts, in one statement, days cut
/// in the learner's profile time zone (`UTC` when unset): `(zone, today, days, items,
/// days without the session, items without the session)`; see
/// [`crate::repo::activity::streak_inputs`].
#[allow(clippy::type_complexity)]
pub async fn streak_inputs_around_session(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    session_id: Uuid,
) -> StoreResult<(String, Date, Vec<Date>, Vec<i64>, Vec<Date>, Vec<i64>)> {
    Ok(sqlx::query_as(
        "WITH z AS (
            SELECT COALESCE((SELECT time_zone FROM user_profiles WHERE user_id = $1), 'UTC') AS tz
         ), x AS (
            SELECT (a.scored_at AT TIME ZONE z.tz)::date AS d,
                   count(DISTINCT a.item_id)::int8 AS n,
                   count(DISTINCT a.item_id) FILTER (WHERE a.session_id IS DISTINCT FROM $2)::int8 AS m
              FROM attempts a, z
             WHERE a.user_id = $1 AND a.status = 'scored'
               AND EXISTS (SELECT 1 FROM attempt_results r WHERE r.attempt_id = a.id AND r.overall_score > 0)
             GROUP BY 1
         )
         SELECT z.tz, (now() AT TIME ZONE z.tz)::date,
                COALESCE((SELECT array_agg(d ORDER BY d) FROM x), '{}'),
                COALESCE((SELECT array_agg(n ORDER BY d) FROM x), '{}'),
                COALESCE((SELECT array_agg(d ORDER BY d) FROM x WHERE m > 0), '{}'),
                COALESCE((SELECT array_agg(m ORDER BY d) FROM x WHERE m > 0), '{}')
         FROM z",
    )
    .bind(user_id)
    .bind(session_id)
    .fetch_one(ex)
    .await?)
}
