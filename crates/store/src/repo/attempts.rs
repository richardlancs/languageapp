//! `attempts`, `attempt_results` and `phone_results`.
//!
//! Status changes go through [`transition`], a compare-and-set on the current
//! status, so concurrent workers or client retries cannot apply the same step twice.
//! Whether a step is legal is decided in `clearspeak-core` (the state machine);
//! this module only persists it.

use clearspeak_domain::{FeedbackTip, ScoringResult};
use sqlx::{PgConnection, PgExecutor};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// An `attempts` row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AttemptRow {
    /// ID.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Item.
    pub item_id: Uuid,
    /// Learning session.
    pub session_id: Option<Uuid>,
    /// Status string.
    pub status: String,
    /// Object-storage prefix.
    pub audio_key: Option<String>,
    /// MIME type of the original upload.
    pub audio_mime: Option<String>,
    /// Normalised duration.
    pub audio_duration_ms: Option<i32>,
    /// Scoring model version.
    pub model_version: Option<String>,
    /// Failure code.
    pub failure_code: Option<String>,
    /// Created.
    pub created_at: OffsetDateTime,
    /// Updated.
    pub updated_at: OffsetDateTime,
    /// Retention deadline.
    pub audio_retain_until: Option<OffsetDateTime>,
    /// Audio deleted.
    pub audio_deleted_at: Option<OffsetDateTime>,
    /// Free-speech task (Phase 3); `None` = read speech.
    pub task: Option<String>,
}

const COLS: &str = "id, user_id, item_id, session_id, status, audio_key, audio_mime, audio_duration_ms, \
     model_version, failure_code, created_at, updated_at, audio_retain_until, audio_deleted_at, task";

/// Fields for a new attempt.
#[derive(Debug, Clone)]
pub struct NewAttempt<'a> {
    /// Pre-generated ID (also the idempotency and scoring key).
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Item.
    pub item_id: Uuid,
    /// Learning session.
    pub session_id: Option<Uuid>,
    /// Object-storage prefix `audio/{user_id}/{attempt_id}/`.
    pub audio_key: &'a str,
    /// Declared MIME type.
    pub audio_mime: &'a str,
    /// Retention deadline computed from the consents held now.
    pub audio_retain_until: OffsetDateTime,
    /// Free-speech task (Phase 3); `None` = read speech.
    pub task: Option<&'a str>,
}

/// Insert an attempt in `created`.
pub async fn insert(ex: impl PgExecutor<'_>, a: &NewAttempt<'_>) -> StoreResult<AttemptRow> {
    let sql = format!(
        "INSERT INTO attempts (id, user_id, item_id, session_id, audio_key, audio_mime, audio_retain_until, task)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING {COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(a.id)
        .bind(a.user_id)
        .bind(a.item_id)
        .bind(a.session_id)
        .bind(a.audio_key)
        .bind(a.audio_mime)
        .bind(a.audio_retain_until)
        .bind(a.task)
        .fetch_one(ex)
        .await?)
}

/// Attempt by ID.
pub async fn get(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<Option<AttemptRow>> {
    let sql = format!("SELECT {COLS} FROM attempts WHERE id = $1");
    Ok(sqlx::query_as(&sql).bind(id).fetch_optional(ex).await?)
}

/// Attempt by ID, only if owned by `user_id`.
pub async fn get_owned(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    user_id: Uuid,
) -> StoreResult<Option<AttemptRow>> {
    let sql = format!("SELECT {COLS} FROM attempts WHERE id = $1 AND user_id = $2");
    Ok(sqlx::query_as(&sql)
        .bind(id)
        .bind(user_id)
        .fetch_optional(ex)
        .await?)
}

/// Extra columns written with a transition.
#[derive(Debug, Clone, Default)]
pub struct TransitionData<'a> {
    /// Normalised audio duration (on `uploaded`).
    pub audio_duration_ms: Option<i32>,
    /// Failure code (on `failed`).
    pub failure_code: Option<&'a str>,
    /// Model version (on `scored`).
    pub model_version: Option<&'a str>,
}

/// Compare-and-set `from -> to`. Returns the updated row, or `None` if the
/// attempt was no longer in `from` (someone else moved it).
pub async fn transition(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    from: &str,
    to: &str,
    data: &TransitionData<'_>,
) -> StoreResult<Option<AttemptRow>> {
    let sql = format!(
        "UPDATE attempts SET
             status = $3,
             uploaded_at = CASE WHEN $3 = 'uploaded' THEN now() ELSE uploaded_at END,
             scored_at = CASE WHEN $3 = 'scored' THEN now() ELSE scored_at END,
             audio_duration_ms = coalesce($4, audio_duration_ms),
             failure_code = coalesce($5, failure_code),
             model_version = coalesce($6, model_version)
         WHERE id = $1 AND status = $2
         RETURNING {COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(id)
        .bind(from)
        .bind(to)
        .bind(data.audio_duration_ms)
        .bind(data.failure_code)
        .bind(data.model_version)
        .fetch_optional(ex)
        .await?)
}

/// Record that the attempt's audio objects were deleted.
pub async fn mark_audio_deleted(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<()> {
    sqlx::query(
        "UPDATE attempts SET audio_deleted_at = now() WHERE id = $1 AND audio_deleted_at IS NULL",
    )
    .bind(id)
    .execute(ex)
    .await?;
    Ok(())
}

/// Attempts whose audio is still stored and is due for deletion: retention elapsed, or
/// abandoned in `created` since before `abandoned_before`. Oldest first.
pub async fn list_due_audio(
    ex: impl PgExecutor<'_>,
    abandoned_before: OffsetDateTime,
    limit: i64,
) -> StoreResult<Vec<AttemptRow>> {
    let sql = format!(
        "SELECT {COLS} FROM attempts
         WHERE audio_key IS NOT NULL AND audio_deleted_at IS NULL
           AND (audio_retain_until < now() OR (status = 'created' AND created_at < $1))
         ORDER BY created_at LIMIT $2"
    );
    Ok(sqlx::query_as(&sql)
        .bind(abandoned_before)
        .bind(limit)
        .fetch_all(ex)
        .await?)
}

/// A user's attempts whose audio is still stored.
pub async fn list_stored_audio_for_user(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
) -> StoreResult<Vec<AttemptRow>> {
    let sql = format!(
        "SELECT {COLS} FROM attempts
         WHERE user_id = $1 AND audio_key IS NOT NULL AND audio_deleted_at IS NULL"
    );
    Ok(sqlx::query_as(&sql).bind(user_id).fetch_all(ex).await?)
}

/// Make a user's stored audio due now, so the retention sweeper retries any
/// deletion that fails (consent revoked).
pub async fn expire_user_audio(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<u64> {
    let r = sqlx::query(
        "UPDATE attempts SET audio_retain_until = now()
         WHERE user_id = $1 AND audio_key IS NOT NULL AND audio_deleted_at IS NULL",
    )
    .bind(user_id)
    .execute(ex)
    .await?;
    Ok(r.rows_affected())
}

/// Mark one attempt's audio due now after a failed deletion, for the sweeper to retry.
pub async fn mark_audio_retry(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<()> {
    sqlx::query(
        "UPDATE attempts SET audio_retain_until = least(coalesce(audio_retain_until, now()), now())
         WHERE id = $1 AND audio_deleted_at IS NULL",
    )
    .bind(id)
    .execute(ex)
    .await?;
    Ok(())
}

/// Re-compute `audio_retain_until` for every attempt of a user whose audio still
/// exists (after an `audio_storage` grant or revocation).
pub async fn recompute_retention(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    keep_days: i32,
) -> StoreResult<u64> {
    let r = sqlx::query(
        "UPDATE attempts SET audio_retain_until = created_at + make_interval(days => $2)
         WHERE user_id = $1 AND audio_key IS NOT NULL AND audio_deleted_at IS NULL",
    )
    .bind(user_id)
    .bind(keep_days)
    .execute(ex)
    .await?;
    Ok(r.rows_affected())
}

/// One normalised phone row for `phone_results`.
#[derive(Debug, Clone)]
pub struct PhoneResultRow {
    /// Skill.
    pub skill_id: String,
    /// Word index.
    pub word_index: i16,
    /// Phone index within the word.
    pub phone_index: i16,
    /// Expected phone.
    pub expected: String,
    /// Recognised phone, `None` = deletion.
    pub recognized: Option<String>,
    /// 0..=100.
    pub score: i16,
    /// GOP.
    pub gop: f32,
    /// 0..=1.
    pub confidence: f32,
    /// Error kind.
    pub error: Option<String>,
    /// Phase 5A level (`native`, `accented`, `wrong`, `unjudged`); `None` = pre-5A scorer.
    pub level: Option<String>,
    /// Phase 5A probability the phone is not native-like.
    pub p_accented: Option<f32>,
    /// Phase 5A probability the phone is not the intended phoneme.
    pub p_wrong: Option<f32>,
}

/// Persist the result, feedback and phone rows. Idempotent on `attempt_id`:
/// returns `false` (and writes nothing) if a result already exists.
pub async fn insert_result(
    conn: &mut PgConnection,
    user_id: Uuid,
    result: &ScoringResult,
    feedback: &[FeedbackTip],
    phones: &[PhoneResultRow],
) -> StoreResult<bool> {
    let r = sqlx::query(
        "INSERT INTO attempt_results (attempt_id, result, overall_score, model_version, feedback,
                                      utterance_status)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (attempt_id) DO NOTHING",
    )
    .bind(result.attempt_id)
    .bind(sqlx::types::Json(result))
    .bind(i16::from(result.overall_0_100))
    .bind(&result.model_version)
    .bind(sqlx::types::Json(feedback))
    .bind(result.utterance_check.as_ref().map(|c| {
        serde_json::to_value(c.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    }))
    .execute(&mut *conn)
    .await?;
    if r.rows_affected() == 0 {
        return Ok(false);
    }
    if !phones.is_empty() {
        let mut q = sqlx::QueryBuilder::new(
            "INSERT INTO phone_results (attempt_id, user_id, skill_id, word_index, phone_index, expected, \
             recognized, score, gop, confidence, error, level, p_accented, p_wrong) ",
        );
        q.push_values(phones, |mut b, p| {
            b.push_bind(result.attempt_id)
                .push_bind(user_id)
                .push_bind(&p.skill_id)
                .push_bind(p.word_index)
                .push_bind(p.phone_index)
                .push_bind(&p.expected)
                .push_bind(&p.recognized)
                .push_bind(p.score)
                .push_bind(p.gop)
                .push_bind(p.confidence)
                .push_bind(&p.error)
                .push_bind(&p.level)
                .push_bind(p.p_accented)
                .push_bind(p.p_wrong);
        });
        q.push(" ON CONFLICT DO NOTHING");
        q.build().execute(&mut *conn).await?;
    }
    Ok(true)
}

/// Stored result and feedback.
pub async fn get_result(
    ex: impl PgExecutor<'_>,
    attempt_id: Uuid,
) -> StoreResult<Option<(ScoringResult, Vec<FeedbackTip>)>> {
    let row: Option<(serde_json::Value, serde_json::Value)> =
        sqlx::query_as("SELECT result, feedback FROM attempt_results WHERE attempt_id = $1")
            .bind(attempt_id)
            .fetch_optional(ex)
            .await?;
    match row {
        None => Ok(None),
        Some((r, f)) => Ok(Some((
            serde_json::from_value(r)?,
            serde_json::from_value(f)?,
        ))),
    }
}

/// Whether a learning session exists and belongs to `user_id`.
pub async fn session_owned(
    ex: impl PgExecutor<'_>,
    session_id: Uuid,
    user_id: Uuid,
) -> StoreResult<bool> {
    let row: Option<(i32,)> =
        sqlx::query_as("SELECT 1 FROM sessions WHERE id = $1 AND user_id = $2")
            .bind(session_id)
            .bind(user_id)
            .fetch_optional(ex)
            .await?;
    Ok(row.is_some())
}

/// Whether `session_id` is a placement (placement items do not spend the daily quota).
pub async fn session_is_placement(ex: impl PgExecutor<'_>, session_id: Uuid) -> StoreResult<bool> {
    let row: Option<(i32,)> =
        sqlx::query_as("SELECT 1 FROM sessions WHERE id = $1 AND kind = 'placement'")
            .bind(session_id)
            .fetch_optional(ex)
            .await?;
    Ok(row.is_some())
}

/// `(all attempts, attempts in the last 7 days)` for a user.
pub async fn counts_for_user(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE created_at > now() - interval '7 days')
         FROM attempts WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(ex)
    .await?)
}

/// Recording quality of the learner's last `n` scored takes, newest first:
/// `(estimated SNR in dB, unjudged phones, all phones)`. Read from the stored
/// result, so it reflects the engine's own estimate and the quality gate's
/// `unjudged` phones (dashboard plan P1-7).
pub async fn recent_quality(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    n: i64,
) -> StoreResult<Vec<(Option<f64>, i32, i32)>> {
    Ok(sqlx::query_as(
        "SELECT (r.result -> 'audio_quality' ->> 'snr_db')::float8,
                jsonb_array_length(jsonb_path_query_array(r.result, '$.words[*].phones[*] ? (@.level == \"unjudged\")')),
                jsonb_array_length(jsonb_path_query_array(r.result, '$.words[*].phones[*]'))
         FROM attempts a JOIN attempt_results r ON r.attempt_id = a.id
         WHERE a.user_id = $1 AND a.status = 'scored'
         ORDER BY a.scored_at DESC
         LIMIT $2",
    )
    .bind(user_id)
    .bind(n)
    .fetch_all(ex)
    .await?)
}

/// One of the learner's recent read-aloud takes (`GET /v1/me/recent-attempts`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RecentAttemptRow {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Item read.
    pub item_id: Uuid,
    /// Item text.
    pub text: String,
    /// When it was scored.
    pub scored_at: OffsetDateTime,
    /// Overall score.
    pub overall_score: i16,
    /// Phones judged wrong.
    pub wrong: i32,
    /// Phones judged accented.
    pub accented: i32,
    /// Phones judged at all (not `unjudged`).
    pub judged: i32,
}

/// The learner's last `n` scored read-aloud takes (not open prompts), newest first,
/// with phone verdict counts from the stored result. One query.
pub async fn recent_read_aloud(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    n: i64,
) -> StoreResult<Vec<RecentAttemptRow>> {
    Ok(sqlx::query_as(
        "SELECT a.id AS attempt_id, a.item_id, i.text, a.scored_at, r.overall_score,
                jsonb_array_length(jsonb_path_query_array(r.result, '$.words[*].phones[*] ? (@.level == \"wrong\")')) AS wrong,
                jsonb_array_length(jsonb_path_query_array(r.result, '$.words[*].phones[*] ? (@.level == \"accented\")')) AS accented,
                jsonb_array_length(jsonb_path_query_array(r.result, '$.words[*].phones[*] ? (@.level != \"unjudged\")')) AS judged
         FROM attempts a
         JOIN attempt_results r ON r.attempt_id = a.id
         JOIN items i ON i.id = a.item_id
         WHERE a.user_id = $1 AND a.status = 'scored' AND i.kind NOT IN ('prompt', 'perception')
         ORDER BY a.scored_at DESC
         LIMIT $2",
    )
    .bind(user_id)
    .bind(n)
    .fetch_all(ex)
    .await?)
}
