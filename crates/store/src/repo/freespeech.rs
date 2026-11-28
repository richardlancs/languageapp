//! Free-speech results (`attempt_free_speech`, migration 08).

use serde_json::Value;
use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// A stored free-speech result.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct FreeSpeechRow {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Task wire string.
    pub task: String,
    /// `FreeSpeechResult` JSON.
    pub result: Value,
    /// Audio length.
    pub duration_ms: i32,
    /// Intelligibility, if computed.
    pub intelligibility_0_100: Option<i16>,
    /// Whether the intelligibility score is reliable.
    pub reliable: bool,
    /// Stored.
    pub created_at: OffsetDateTime,
}

/// Fields for a new free-speech result.
#[derive(Debug, Clone)]
pub struct NewFreeSpeech<'a> {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Task wire string.
    pub task: &'a str,
    /// `FreeSpeechResult` JSON.
    pub result: &'a Value,
    /// Audio length.
    pub duration_ms: i32,
    /// Intelligibility, if computed.
    pub intelligibility_0_100: Option<i16>,
    /// Whether it is reliable.
    pub reliable: bool,
    /// Free-speech model version.
    pub model_version: &'a str,
}

/// Insert once; `false` if a result already exists for the attempt.
pub async fn insert(ex: impl PgExecutor<'_>, r: &NewFreeSpeech<'_>) -> StoreResult<bool> {
    let done = sqlx::query(
        "INSERT INTO attempt_free_speech
             (attempt_id, user_id, task, result, duration_ms, intelligibility_0_100, reliable, model_version)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (attempt_id) DO NOTHING",
    )
    .bind(r.attempt_id)
    .bind(r.user_id)
    .bind(r.task)
    .bind(r.result)
    .bind(r.duration_ms)
    .bind(r.intelligibility_0_100)
    .bind(r.reliable)
    .bind(r.model_version)
    .execute(ex)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The free-speech result of an attempt.
pub async fn get(ex: impl PgExecutor<'_>, attempt_id: Uuid) -> StoreResult<Option<FreeSpeechRow>> {
    Ok(sqlx::query_as(
        "SELECT attempt_id, user_id, task, result, duration_ms, intelligibility_0_100, reliable, created_at
         FROM attempt_free_speech WHERE attempt_id = $1",
    )
    .bind(attempt_id)
    .fetch_optional(ex)
    .await?)
}

/// One day of the intelligibility trend.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TrendRow {
    /// Day in the requested zone (`YYYY-MM-DD`).
    pub day: String,
    /// Rounded mean of reliable scores.
    pub score: i32,
    /// Reliable answers that day.
    pub answers: i64,
    /// Last answer.
    pub last_at: OffsetDateTime,
}

/// Daily mean of reliable intelligibility scores over the last `days` days in `tz`,
/// oldest first.
pub async fn intelligibility_trend(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    tz: &str,
    days: i32,
) -> StoreResult<Vec<TrendRow>> {
    Ok(sqlx::query_as(
        "SELECT to_char((created_at AT TIME ZONE $2)::date, 'YYYY-MM-DD') AS day,
                round(avg(intelligibility_0_100))::int AS score,
                count(*) AS answers,
                max(created_at) AS last_at
         FROM attempt_free_speech
         WHERE user_id = $1 AND reliable
           AND (created_at AT TIME ZONE $2)::date > (now() AT TIME ZONE $2)::date - $3
         GROUP BY 1 ORDER BY 1",
    )
    .bind(user_id)
    .bind(tz)
    .bind(days)
    .fetch_all(ex)
    .await?)
}

/// Model version and calibration of the learner's latest intelligibility score.
pub async fn latest_intelligibility_model(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
) -> StoreResult<Option<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT result -> 'intelligibility' ->> 'model_version',
                result -> 'intelligibility' ->> 'calibration'
         FROM attempt_free_speech
         WHERE user_id = $1 AND result -> 'intelligibility' ->> 'model_version' IS NOT NULL
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(ex)
    .await?)
}
