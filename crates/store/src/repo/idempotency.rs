//! `Idempotency-Key` reservations for attempt creation.

use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// A stored key.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct IdempotencyRow {
    /// Request fingerprint.
    pub request_hash: Vec<u8>,
    /// Reserved attempt.
    pub attempt_id: Uuid,
    /// Stored response status, `None` while in progress.
    pub response_status: Option<i16>,
    /// Stored response body.
    pub response_body: Option<serde_json::Value>,
    /// First use.
    pub created_at: OffsetDateTime,
}

/// Try to reserve `(user_id, key)`. Keys older than `window_hours`, and
/// reservations abandoned in progress for over a minute, are replaced. Returns `true` if this call made the reservation; otherwise read
/// the existing row with [`get`].
pub async fn reserve(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    key: &str,
    request_hash: &[u8],
    attempt_id: Uuid,
    window_hours: i32,
) -> StoreResult<bool> {
    // One statement: insert, or take over an expired key; otherwise return the live row.
    let inserted: Option<(Uuid,)> = sqlx::query_as(
        "INSERT INTO idempotency_keys (user_id, key, request_hash, attempt_id)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id, key) DO UPDATE
             SET request_hash = EXCLUDED.request_hash, attempt_id = EXCLUDED.attempt_id,
                 response_status = NULL, response_body = NULL, created_at = now()
             WHERE idempotency_keys.created_at < now() - make_interval(hours => $5)
                OR (idempotency_keys.response_status IS NULL
                    AND idempotency_keys.created_at < now() - interval '60 seconds')
         RETURNING attempt_id",
    )
    .bind(user_id)
    .bind(key)
    .bind(request_hash)
    .bind(attempt_id)
    .bind(window_hours)
    .fetch_optional(ex)
    .await?;
    Ok(inserted.is_some())
}

/// Read a key.
pub async fn get(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    key: &str,
) -> StoreResult<Option<IdempotencyRow>> {
    Ok(sqlx::query_as(
        "SELECT request_hash, attempt_id, response_status, response_body, created_at
         FROM idempotency_keys WHERE user_id = $1 AND key = $2",
    )
    .bind(user_id)
    .bind(key)
    .fetch_optional(ex)
    .await?)
}

/// Store the response for a reserved key.
pub async fn complete(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    key: &str,
    status: i16,
    body: &serde_json::Value,
) -> StoreResult<()> {
    sqlx::query(
        "UPDATE idempotency_keys SET response_status = $3, response_body = $4 WHERE user_id = $1 AND key = $2",
    )
    .bind(user_id)
    .bind(key)
    .bind(status)
    .bind(body)
    .execute(ex)
    .await?;
    Ok(())
}

/// Drop a reservation whose request failed, so the client can retry with the same key.
pub async fn release(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    key: &str,
    attempt_id: Uuid,
) -> StoreResult<()> {
    sqlx::query("DELETE FROM idempotency_keys WHERE user_id = $1 AND key = $2 AND attempt_id = $3 AND response_status IS NULL")
        .bind(user_id)
        .bind(key)
        .bind(attempt_id)
        .execute(ex)
        .await?;
    Ok(())
}
