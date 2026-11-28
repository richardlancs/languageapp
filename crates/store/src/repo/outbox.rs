//! Transactional outbox (`event_outbox`), consumer dedupe (`processed_events`) and
//! the analytics stand-in (`analytics_events`).

use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::StoreResult;

/// A pending outbox row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OutboxRow {
    /// Sequence.
    pub id: i64,
    /// `Event::dedupe_key`.
    pub dedupe_key: String,
    /// Subject.
    pub subject: String,
    /// The `Event` JSON (`{"subject": ..., "data": ...}`).
    pub payload: serde_json::Value,
    /// Publish attempts so far.
    pub attempts: i32,
}

/// Enqueue an event. False if an event with this key is already queued or sent.
pub async fn enqueue(
    ex: impl PgExecutor<'_>,
    dedupe_key: &str,
    subject: &str,
    payload: &serde_json::Value,
) -> StoreResult<bool> {
    let r = sqlx::query(
        "INSERT INTO event_outbox (dedupe_key, subject, payload) VALUES ($1, $2, $3)
         ON CONFLICT (dedupe_key) DO NOTHING",
    )
    .bind(dedupe_key)
    .bind(subject)
    .bind(payload)
    .execute(ex)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// Lock up to `limit` unpublished rows, oldest first, skipping rows another relay holds.
pub async fn claim(conn: &mut PgConnection, limit: i64) -> StoreResult<Vec<OutboxRow>> {
    Ok(sqlx::query_as(
        "SELECT id, dedupe_key, subject, payload, attempts FROM event_outbox
         WHERE published_at IS NULL ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED",
    )
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

/// Mark rows published.
pub async fn mark_published(ex: impl PgExecutor<'_>, ids: &[i64]) -> StoreResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "UPDATE event_outbox SET published_at = now(), attempts = attempts + 1, last_error = NULL
         WHERE id = ANY ($1)",
    )
    .bind(ids)
    .execute(ex)
    .await?;
    Ok(())
}

/// Record a failed publish (the row stays pending).
pub async fn mark_failed(ex: impl PgExecutor<'_>, id: i64, error: &str) -> StoreResult<()> {
    sqlx::query(
        "UPDATE event_outbox SET attempts = attempts + 1, last_error = left($2, 500) WHERE id = $1",
    )
    .bind(id)
    .bind(error)
    .execute(ex)
    .await?;
    Ok(())
}

/// Rows not yet published.
pub async fn pending(ex: impl PgExecutor<'_>) -> StoreResult<i64> {
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM event_outbox WHERE published_at IS NULL")
            .fetch_one(ex)
            .await?;
    Ok(n)
}

/// Record that `consumer` processed `dedupe_key`. False if it already had (skip the event).
pub async fn mark_processed(
    ex: impl PgExecutor<'_>,
    consumer: &str,
    dedupe_key: &str,
) -> StoreResult<bool> {
    let r = sqlx::query(
        "INSERT INTO processed_events (consumer, dedupe_key) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(consumer)
    .bind(dedupe_key)
    .execute(ex)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// Store an analytics event if the user has an active `analytics` consent.
/// False if skipped (no consent) or already stored.
pub async fn insert_analytics(
    ex: impl PgExecutor<'_>,
    dedupe_key: &str,
    subject: &str,
    user_id: Uuid,
    payload: &serde_json::Value,
) -> StoreResult<bool> {
    let r = sqlx::query(
        "INSERT INTO analytics_events (dedupe_key, subject, user_id, payload)
         SELECT $1, $2, $3, $4
         WHERE EXISTS (SELECT 1 FROM consents WHERE user_id = $3 AND consent_type = 'analytics'
                       AND revoked_at IS NULL)
         ON CONFLICT (dedupe_key) DO NOTHING",
    )
    .bind(dedupe_key)
    .bind(subject)
    .bind(user_id)
    .bind(payload)
    .execute(ex)
    .await?;
    Ok(r.rows_affected() == 1)
}
