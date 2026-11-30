//! Learner model: `mastery_states`, `skill_evidence`, `mastery_daily`, placement flag.

use clearspeak_domain::{MasteryState, SkillEvidence};
use sqlx::PgExecutor;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::StoreResult;

/// Serialise learner-model writes for one user (transaction-scoped advisory lock).
pub async fn lock_user(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 8211))")
        .bind(user_id)
        .execute(ex)
        .await?;
    Ok(())
}

/// Phase 5A: per skill, the number of different items with confident native-level
/// phone evidence. `None` when the user has no phone rows with a level (all stored
/// before 5A), so the caller keeps the pre-5A mastery rule.
pub async fn native_item_counts(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    min_confidence: f32,
) -> StoreResult<Option<Vec<(String, i64)>>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT p.skill_id::text,
                count(DISTINCT a.item_id) FILTER (WHERE p.level = 'native' AND p.confidence >= $2)::int8
         FROM phone_results p JOIN attempts a ON a.id = p.attempt_id
         WHERE p.user_id = $1 AND p.level IS NOT NULL
         GROUP BY p.skill_id",
    )
    .bind(user_id)
    .bind(min_confidence)
    .fetch_all(ex)
    .await?;
    Ok((!rows.is_empty()).then_some(rows))
}

/// Every skill state of a user, ordered by skill.
pub async fn states(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<Vec<MasteryState>> {
    let rows: Vec<(serde_json::Value,)> =
        sqlx::query_as("SELECT state FROM mastery_states WHERE user_id = $1 ORDER BY skill_id")
            .bind(user_id)
            .fetch_all(ex)
            .await?;
    rows.into_iter()
        .map(|(v,)| Ok(serde_json::from_value(v)?))
        .collect()
}

/// Insert or replace one skill state.
pub async fn upsert_state(ex: impl PgExecutor<'_>, s: &MasteryState) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO mastery_states (user_id, skill_id, state, p_mastery, due_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, now())
         ON CONFLICT (user_id, skill_id) DO UPDATE
           SET state = EXCLUDED.state, p_mastery = EXCLUDED.p_mastery,
               due_at = EXCLUDED.due_at, updated_at = now()",
    )
    .bind(s.user_id)
    .bind(s.skill_id.to_string())
    .bind(serde_json::to_value(s)?)
    .bind(s.p_mastery.clamp(0.0, 1.0))
    .bind(s.due_at)
    .execute(ex)
    .await?;
    Ok(())
}

/// Record one piece of evidence. False if `(attempt_id, skill_id)` was already recorded.
pub async fn insert_evidence(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    ev: &SkillEvidence,
    p_after: f32,
) -> StoreResult<bool> {
    let r = sqlx::query(
        "INSERT INTO skill_evidence (attempt_id, skill_id, user_id, evidence, p_after, observed_at)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
    )
    .bind(ev.attempt_id)
    .bind(ev.skill_id.to_string())
    .bind(user_id)
    .bind(serde_json::to_value(ev)?)
    .bind(p_after.clamp(0.0, 1.0))
    .bind(ev.observed_at)
    .execute(ex)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// Fold a new `p_mastery` into the UTC day of `at` (last value wins, count += `add`).
pub async fn upsert_daily(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    skill_id: &str,
    at: OffsetDateTime,
    p_mastery: f32,
    add: i32,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO mastery_daily (user_id, skill_id, day, p_mastery, attempts)
         VALUES ($1, $2, ($3 AT TIME ZONE 'UTC')::date, $4, $5)
         ON CONFLICT (user_id, skill_id, day) DO UPDATE
           SET p_mastery = EXCLUDED.p_mastery, attempts = mastery_daily.attempts + EXCLUDED.attempts",
    )
    .bind(user_id)
    .bind(skill_id)
    .bind(at)
    .bind(p_mastery.clamp(0.0, 1.0))
    .bind(add)
    .execute(ex)
    .await?;
    Ok(())
}

/// Daily `(day, p_mastery)` points of every skill since `since` (UTC days), for trends.
pub async fn daily_since(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    since: Date,
) -> StoreResult<Vec<(String, Date, f32)>> {
    Ok(sqlx::query_as(
        "SELECT skill_id::text, day, p_mastery FROM mastery_daily
         WHERE user_id = $1 AND day >= $2 ORDER BY skill_id, day",
    )
    .bind(user_id)
    .bind(since)
    .fetch_all(ex)
    .await?)
}

/// One point per local day (in `tz`) with evidence for a skill over the last `days`
/// days including today: `(date, last p_mastery that day, evidence count)`, oldest first.
pub async fn history(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    skill_id: &str,
    days: i32,
    tz: &str,
) -> StoreResult<Vec<(Date, f32, i64)>> {
    Ok(sqlx::query_as(
        "WITH ev AS (
           SELECT (observed_at AT TIME ZONE $4)::date AS d, p_after, observed_at, attempt_id
           FROM skill_evidence WHERE user_id = $1 AND skill_id = $2
         )
         SELECT d,
                (array_agg(p_after ORDER BY observed_at DESC, attempt_id DESC))[1],
                count(*)
         FROM ev
         WHERE d > (now() AT TIME ZONE $4)::date - $3
         GROUP BY d ORDER BY d",
    )
    .bind(user_id)
    .bind(skill_id)
    .bind(days)
    .bind(tz)
    .fetch_all(ex)
    .await?)
}

/// Profile fields the engine needs: `(l1, level, placement_completed_at)`.
pub async fn profile(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
) -> StoreResult<(Option<String>, Option<String>, Option<OffsetDateTime>)> {
    let row: Option<(Option<String>, Option<String>, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT l1::text, level::text, placement_completed_at FROM user_profiles WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(ex)
    .await?;
    Ok(row.unwrap_or((None, None, None)))
}

/// Mark the placement diagnostic done (first completion wins).
pub async fn set_placement_completed(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    at: OffsetDateTime,
) -> StoreResult<()> {
    sqlx::query(
        "UPDATE user_profiles SET placement_completed_at = COALESCE(placement_completed_at, $2)
         WHERE user_id = $1",
    )
    .bind(user_id)
    .bind(at)
    .execute(ex)
    .await?;
    Ok(())
}
