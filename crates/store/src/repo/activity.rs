//! Practice activity per local day (streaks, activity calendar, weekly numbers).
//! Days are cut in an IANA time zone using Postgres's zone database.

use sqlx::PgExecutor;
use time::Date;
use uuid::Uuid;

use crate::{StoreError, StoreResult};

/// Whether Postgres knows the time zone `tz`.
pub async fn tz_known(ex: impl PgExecutor<'_>, tz: &str) -> StoreResult<bool> {
    match sqlx::query("SELECT now() AT TIME ZONE $1")
        .bind(tz)
        .execute(ex)
        .await
    {
        Ok(_) => Ok(true),
        Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("22023") => Ok(false),
        Err(e) => Err(StoreError::from(e)),
    }
}

/// Today's date in `tz`.
pub async fn today(ex: impl PgExecutor<'_>, tz: &str) -> StoreResult<Date> {
    let (d,): (Date,) = sqlx::query_as("SELECT (now() AT TIME ZONE $1)::date")
        .bind(tz)
        .fetch_one(ex)
        .await?;
    Ok(d)
}

/// Every local day (in `tz`) with at least one scored attempt that scored above 0, oldest
/// first. A take scored 0 does not count as practice, the same rule as completing a lesson.
pub async fn practice_days(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    tz: &str,
) -> StoreResult<Vec<Date>> {
    let rows: Vec<(Date,)> = sqlx::query_as(
        "SELECT DISTINCT (scored_at AT TIME ZONE $2)::date AS d FROM attempts
         WHERE user_id = $1 AND status = 'scored'
           AND EXISTS (SELECT 1 FROM attempt_results r WHERE r.attempt_id = attempts.id AND r.overall_score > 0)
         ORDER BY d",
    )
    .bind(user_id)
    .bind(tz)
    .fetch_all(ex)
    .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// Today's date in `tz`, every practice day (see [`practice_days`]) and, for each of
/// those days, how many distinct items got a scored take (same order), in one round trip.
pub async fn streak_inputs(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    tz: &str,
) -> StoreResult<(Date, Vec<Date>, Vec<i64>)> {
    Ok(sqlx::query_as(
        "WITH x AS (
            SELECT (scored_at AT TIME ZONE $2)::date AS d, count(DISTINCT item_id)::int8 AS n
              FROM attempts
             WHERE user_id = $1 AND status = 'scored'
               AND EXISTS (SELECT 1 FROM attempt_results r WHERE r.attempt_id = attempts.id AND r.overall_score > 0)
             GROUP BY 1
         )
         SELECT (now() AT TIME ZONE $2)::date,
                COALESCE((SELECT array_agg(d ORDER BY d) FROM x), '{}'),
                COALESCE((SELECT array_agg(n ORDER BY d) FROM x), '{}')",
    )
    .bind(user_id)
    .bind(tz)
    .fetch_one(ex)
    .await?)
}

/// `(date, scored attempts, practice seconds)` per local day over the last `days`
/// days including today, oldest first. Practice time per attempt is the gap since
/// the previous scored attempt, capped at 120 s (30 s for the first of a run).
pub async fn days(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    tz: &str,
    days: i32,
) -> StoreResult<Vec<(Date, i64, i64)>> {
    Ok(sqlx::query_as(
        "WITH a AS (
           SELECT (scored_at AT TIME ZONE $2)::date AS d,
                  EXTRACT(EPOCH FROM scored_at - lag(scored_at) OVER (ORDER BY scored_at)) AS gap
           FROM attempts
           WHERE user_id = $1 AND status = 'scored'
             AND EXISTS (SELECT 1 FROM attempt_results r WHERE r.attempt_id = attempts.id AND r.overall_score > 0)
             AND scored_at >= ((now() AT TIME ZONE $2)::date - $3)::timestamp AT TIME ZONE $2
         )
         SELECT d, count(*),
                COALESCE(sum(CASE WHEN gap IS NULL OR gap > 120 THEN 30 ELSE gap END), 0)::bigint
         FROM a WHERE d > (now() AT TIME ZONE $2)::date - $3
         GROUP BY d ORDER BY d",
    )
    .bind(user_id)
    .bind(tz)
    .bind(days)
    .fetch_all(ex)
    .await?)
}

/// `(attempts in total, attempts in the last 7 local days, mean overall score of the
/// takes scored above 0 in those 7 days)`. A 0 score is not practice (same rule as streaks).
pub async fn week_numbers(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    tz: &str,
) -> StoreResult<(i64, i64, Option<f64>)> {
    Ok(sqlx::query_as(
        "SELECT count(*),
                count(*) FILTER (WHERE a.created_at >= ((now() AT TIME ZONE $2)::date - 6)::timestamp AT TIME ZONE $2),
                (avg(r.overall_score) FILTER (
                    WHERE a.created_at >= ((now() AT TIME ZONE $2)::date - 6)::timestamp AT TIME ZONE $2
                      AND a.status = 'scored' AND r.overall_score > 0))::float8
         FROM attempts a LEFT JOIN attempt_results r ON r.attempt_id = a.id
         WHERE a.user_id = $1",
    )
    .bind(user_id)
    .bind(tz)
    .fetch_one(ex)
    .await?)
}

/// The local day in `tz` and when it ends (the next local midnight, as an instant).
pub async fn day_bounds(
    ex: impl PgExecutor<'_>,
    tz: &str,
) -> StoreResult<(Date, time::OffsetDateTime)> {
    Ok(sqlx::query_as(
        "SELECT (now() AT TIME ZONE $1)::date,
                (date_trunc('day', now() AT TIME ZONE $1) + interval '1 day') AT TIME ZONE $1",
    )
    .bind(tz)
    .fetch_one(ex)
    .await?)
}
