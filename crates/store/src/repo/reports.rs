//! Weekly reports and goals (`weekly_reports`, `goals`, migration 10), plus the read
//! models a weekly goal's progress is computed from.

use serde_json::Value;
use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// Store (or replace) a generated report.
pub async fn upsert_report(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    week: &str,
    report: &Value,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO weekly_reports (user_id, week, report) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, week) DO UPDATE SET report = EXCLUDED.report",
    )
    .bind(user_id)
    .bind(week)
    .bind(report)
    .execute(ex)
    .await?;
    Ok(())
}

/// Reports newest first, weeks strictly before `before` (cursor), at most `limit`.
pub async fn list_reports(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    before: Option<&str>,
    limit: i64,
) -> StoreResult<Vec<(String, Value)>> {
    Ok(sqlx::query_as(
        "SELECT week, report FROM weekly_reports
         WHERE user_id = $1 AND ($2::text IS NULL OR week < $2)
         ORDER BY week DESC LIMIT $3",
    )
    .bind(user_id)
    .bind(before)
    .bind(limit)
    .fetch_all(ex)
    .await?)
}

/// One report.
pub async fn get_report(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    week: &str,
) -> StoreResult<Option<Value>> {
    Ok(sqlx::query_as::<_, (Value,)>(
        "SELECT report FROM weekly_reports WHERE user_id = $1 AND week = $2",
    )
    .bind(user_id)
    .bind(week)
    .fetch_optional(ex)
    .await?
    .map(|(v,)| v))
}

/// A stored goal.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct GoalRow {
    /// ISO week.
    pub week: String,
    /// Kind wire string.
    pub kind: String,
    /// Skill (`skill_mastery` only).
    pub skill_id: Option<String>,
    /// Target.
    pub target: f32,
    /// When it was first met.
    pub achieved_at: Option<OffsetDateTime>,
}

/// The learner's latest goal (any week).
pub async fn current_goal(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<Option<GoalRow>> {
    Ok(sqlx::query_as(
        "SELECT week, kind, skill_id::text AS skill_id, target, achieved_at FROM goals
         WHERE user_id = $1 ORDER BY week DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(ex)
    .await?)
}

/// Set the goal of a week.
pub async fn put_goal(ex: impl PgExecutor<'_>, user_id: Uuid, g: &GoalRow) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO goals (user_id, week, kind, skill_id, target, achieved_at)
         VALUES ($1, $2, $3, $4::text::skill_id, $5, $6)
         ON CONFLICT (user_id, week) DO UPDATE SET kind = EXCLUDED.kind, skill_id = EXCLUDED.skill_id,
             target = EXCLUDED.target, achieved_at = EXCLUDED.achieved_at",
    )
    .bind(user_id)
    .bind(&g.week)
    .bind(&g.kind)
    .bind(&g.skill_id)
    .bind(g.target)
    .bind(g.achieved_at)
    .execute(ex)
    .await?;
    Ok(())
}

/// Scored attempts that started in `[from, to)`: `(scored_at, duration_ms, skill ids)`.
pub async fn scored_attempts_between(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> StoreResult<Vec<(OffsetDateTime, i32, Vec<String>)>> {
    Ok(sqlx::query_as(
        "SELECT a.scored_at, coalesce(a.audio_duration_ms, 0),
                coalesce(array_agg(DISTINCT p.skill_id::text) FILTER (WHERE p.skill_id IS NOT NULL), '{}')
         FROM attempts a LEFT JOIN phone_results p ON p.attempt_id = a.id
         WHERE a.user_id = $1 AND a.status = 'scored' AND a.scored_at >= $2 AND a.scored_at < $3
         GROUP BY a.id, a.scored_at, a.audio_duration_ms ORDER BY a.scored_at",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_all(ex)
    .await?)
}

/// Sessions completed in `[from, to)`.
pub async fn sessions_completed_between(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> StoreResult<Vec<(Uuid, OffsetDateTime)>> {
    Ok(sqlx::query_as(
        "SELECT id, ended_at FROM sessions
         WHERE user_id = $1 AND kind <> 'placement' AND ended_at >= $2 AND ended_at < $3 ORDER BY ended_at",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_all(ex)
    .await?)
}

/// Conversations ended in `[from, to)`: `(ended_at, duration_ms)`.
pub async fn conversations_ended_between(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> StoreResult<Vec<(OffsetDateTime, i64)>> {
    Ok(sqlx::query_as(
        "SELECT ended_at, (extract(epoch FROM ended_at - started_at) * 1000)::int8 FROM conversations
         WHERE user_id = $1 AND status = 'ended' AND ended_at >= $2 AND ended_at < $3 ORDER BY ended_at",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_all(ex)
    .await?)
}

/// Last `mastery_daily` value per skill strictly before `at`, and up to `to`
/// (`(skill, p_before, p_end)`), for every skill with evidence before `to`.
pub async fn mastery_window(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    at: OffsetDateTime,
    to: OffsetDateTime,
) -> StoreResult<Vec<(String, Option<f32>, f32)>> {
    Ok(sqlx::query_as(
        "SELECT s.skill_id::text,
                (SELECT d.p_mastery FROM mastery_daily d WHERE d.user_id = $1 AND d.skill_id = s.skill_id
                   AND d.day < ($2 AT TIME ZONE 'UTC')::date ORDER BY d.day DESC LIMIT 1),
                (SELECT d.p_mastery FROM mastery_daily d WHERE d.user_id = $1 AND d.skill_id = s.skill_id
                   AND d.day < ($3 AT TIME ZONE 'UTC')::date ORDER BY d.day DESC LIMIT 1)
         FROM (SELECT DISTINCT skill_id FROM mastery_daily WHERE user_id = $1
               AND day < ($3 AT TIME ZONE 'UTC')::date) s",
    )
    .bind(user_id)
    .bind(at)
    .bind(to)
    .fetch_all(ex)
    .await?)
}

/// Daily reliable intelligibility in `[from, to)` in a fixed UTC offset given in
/// seconds: `(day, rounded mean, answers, last_at)`.
pub async fn intelligibility_days_between(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    from: OffsetDateTime,
    to: OffsetDateTime,
    offset_s: i32,
) -> StoreResult<Vec<(String, i32, i64, OffsetDateTime)>> {
    Ok(sqlx::query_as(
        "SELECT to_char((created_at + make_interval(secs => $4))::date, 'YYYY-MM-DD'),
                round(avg(intelligibility_0_100))::int, count(*), max(created_at)
         FROM attempt_free_speech
         WHERE user_id = $1 AND reliable AND created_at >= $2 AND created_at < $3
         GROUP BY 1 ORDER BY 1",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .bind(f64::from(offset_s))
    .fetch_all(ex)
    .await?)
}

/// UTC offset (seconds) of `tz` at `at`.
pub async fn utc_offset_s(
    ex: impl PgExecutor<'_>,
    tz: &str,
    at: OffsetDateTime,
) -> StoreResult<i32> {
    let (s,): (f64,) = sqlx::query_as(
        "SELECT extract(epoch FROM ($2 AT TIME ZONE $1) - ($2 AT TIME ZONE 'UTC'))::float8",
    )
    .bind(tz)
    .bind(at)
    .fetch_one(ex)
    .await?;
    Ok(s as i32)
}

/// Learners due a report: `(user_id, time_zone)` with any scored attempt in the 8 days
/// before `now` and no report for `week` yet. The caller checks local Monday 06:00.
pub async fn report_candidates(
    ex: impl PgExecutor<'_>,
    now: OffsetDateTime,
) -> StoreResult<Vec<(Uuid, Option<String>, String, bool, String)>> {
    Ok(sqlx::query_as(
        "SELECT u.id, p.time_zone, p.ui_locale, p.notify_weekly_report_email, u.email
         FROM users u JOIN user_profiles p ON p.user_id = u.id
         WHERE u.deleted_at IS NULL AND EXISTS (
             SELECT 1 FROM attempts a WHERE a.user_id = u.id AND a.status = 'scored'
               AND a.scored_at >= $1 - interval '15 days')",
    )
    .bind(now)
    .fetch_all(ex)
    .await?)
}

/// Mark a report emailed.
pub async fn mark_emailed(ex: impl PgExecutor<'_>, user_id: Uuid, week: &str) -> StoreResult<()> {
    sqlx::query("UPDATE weekly_reports SET emailed_at = now() WHERE user_id = $1 AND week = $2")
        .bind(user_id)
        .bind(week)
        .execute(ex)
        .await?;
    Ok(())
}

/// Whether a report exists.
pub async fn report_exists(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    week: &str,
) -> StoreResult<bool> {
    let (b,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM weekly_reports WHERE user_id = $1 AND week = $2)",
    )
    .bind(user_id)
    .bind(week)
    .fetch_one(ex)
    .await?;
    Ok(b)
}
