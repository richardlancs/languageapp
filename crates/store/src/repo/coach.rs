//! Coach text (`coach_messages`) and prosody detail (`attempt_prosody`) per attempt.

use sqlx::PgExecutor;
use uuid::Uuid;

use crate::StoreResult;

/// A stored coach message.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CoachRow {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Text.
    pub text: String,
    /// `llm`, `cache` or `template`.
    pub source: String,
}

/// Store the coach message for an attempt (first write wins).
pub async fn insert_message(
    ex: impl PgExecutor<'_>,
    attempt_id: Uuid,
    text: &str,
    source: &str,
    provider: Option<&str>,
    model: Option<&str>,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO coach_messages (attempt_id, text, source, provider, model)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (attempt_id) DO NOTHING",
    )
    .bind(attempt_id)
    .bind(text)
    .bind(source)
    .bind(provider)
    .bind(model)
    .execute(ex)
    .await?;
    Ok(())
}

/// The coach message of an attempt owned by `user_id`.
pub async fn message_owned(
    ex: impl PgExecutor<'_>,
    attempt_id: Uuid,
    user_id: Uuid,
) -> StoreResult<Option<CoachRow>> {
    Ok(sqlx::query_as(
        "SELECT c.attempt_id, c.text, c.source FROM coach_messages c
         JOIN attempts a ON a.id = c.attempt_id WHERE c.attempt_id = $1 AND a.user_id = $2",
    )
    .bind(attempt_id)
    .bind(user_id)
    .fetch_optional(ex)
    .await?)
}

/// Store prosody detail (`ProsodyDetail` JSON) for an attempt.
pub async fn insert_prosody(
    ex: impl PgExecutor<'_>,
    attempt_id: Uuid,
    detail: &serde_json::Value,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO attempt_prosody (attempt_id, detail) VALUES ($1, $2)
         ON CONFLICT (attempt_id) DO NOTHING",
    )
    .bind(attempt_id)
    .bind(detail)
    .execute(ex)
    .await?;
    Ok(())
}

/// Prosody detail of a scored attempt owned by `user_id`.
pub async fn prosody_owned(
    ex: impl PgExecutor<'_>,
    attempt_id: Uuid,
    user_id: Uuid,
) -> StoreResult<Option<serde_json::Value>> {
    let row: Option<(serde_json::Value,)> = sqlx::query_as(
        "SELECT p.detail FROM attempt_prosody p JOIN attempts a ON a.id = p.attempt_id
         WHERE p.attempt_id = $1 AND a.user_id = $2 AND a.status = 'scored'",
    )
    .bind(attempt_id)
    .bind(user_id)
    .fetch_optional(ex)
    .await?;
    Ok(row.map(|r| r.0))
}
