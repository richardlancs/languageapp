//! Conversations with the AI partner (`conversations`, `conversation_turns`, migration 09).

use serde_json::Value;
use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// A conversation row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ConversationRow {
    /// ID.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Scenario.
    pub scenario_id: String,
    /// Status wire string.
    pub status: String,
    /// `ConversationSummary` once ended.
    pub summary: Option<Value>,
    /// Started.
    pub started_at: OffsetDateTime,
    /// Ended or abandoned.
    pub ended_at: Option<OffsetDateTime>,
}

const CONV_COLS: &str = "id, user_id, scenario_id, status, summary, started_at, ended_at";

/// A turn row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TurnRow {
    /// Conversation.
    pub conversation_id: Uuid,
    /// Index (0 = partner opening line).
    pub turn_index: i16,
    /// `partner` or `learner`.
    pub role: String,
    /// Text (transcript for learner turns once scored).
    pub text: String,
    /// Learner turn attempt.
    pub attempt_id: Option<Uuid>,
    /// Partner TTS audio key.
    pub audio_key: Option<String>,
    /// `Recast[]` JSON.
    pub recasts: Value,
    /// Partner latency.
    pub latency_ms: Option<i32>,
    /// Created.
    pub created_at: OffsetDateTime,
}

const TURN_COLS: &str = "conversation_id, turn_index, role, text, attempt_id, audio_key, recasts, latency_ms, created_at";

/// Abandon the learner's live conversations.
pub async fn abandon_live(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<u64> {
    let r = sqlx::query(
        "UPDATE conversations SET status = 'abandoned', ended_at = now()
         WHERE user_id = $1 AND status IN ('active', 'partner_turn')",
    )
    .bind(user_id)
    .execute(ex)
    .await?;
    Ok(r.rows_affected())
}

/// Insert a conversation in `active`.
pub async fn insert(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    user_id: Uuid,
    scenario_id: &str,
) -> StoreResult<ConversationRow> {
    let sql = format!(
        "INSERT INTO conversations (id, user_id, scenario_id) VALUES ($1, $2, $3) RETURNING {CONV_COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(id)
        .bind(user_id)
        .bind(scenario_id)
        .fetch_one(ex)
        .await?)
}

/// A conversation, only if owned by `user_id`.
pub async fn get_owned(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    user_id: Uuid,
) -> StoreResult<Option<ConversationRow>> {
    let sql = format!("SELECT {CONV_COLS} FROM conversations WHERE id = $1 AND user_id = $2");
    Ok(sqlx::query_as(&sql)
        .bind(id)
        .bind(user_id)
        .fetch_optional(ex)
        .await?)
}

/// Lock a conversation row for the rest of the transaction.
pub async fn lock(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<Option<ConversationRow>> {
    let sql = format!("SELECT {CONV_COLS} FROM conversations WHERE id = $1 FOR UPDATE");
    Ok(sqlx::query_as(&sql).bind(id).fetch_optional(ex).await?)
}

/// Compare-and-set the status. `ended`/`abandoned` set `ended_at`.
pub async fn set_status(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    from: &[&str],
    to: &str,
) -> StoreResult<Option<ConversationRow>> {
    let from: Vec<String> = from.iter().map(|s| (*s).to_owned()).collect();
    let sql = format!(
        "UPDATE conversations SET status = $3,
             ended_at = CASE WHEN $3 IN ('ended', 'abandoned') THEN coalesce(ended_at, now()) ELSE NULL END
         WHERE id = $1 AND status = ANY($2) RETURNING {CONV_COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(id)
        .bind(&from)
        .bind(to)
        .fetch_optional(ex)
        .await?)
}

/// Store the summary.
pub async fn set_summary(ex: impl PgExecutor<'_>, id: Uuid, summary: &Value) -> StoreResult<()> {
    sqlx::query("UPDATE conversations SET summary = $2 WHERE id = $1")
        .bind(id)
        .bind(summary)
        .execute(ex)
        .await?;
    Ok(())
}

/// Fields for a new turn.
#[derive(Debug, Clone)]
pub struct NewTurn<'a> {
    /// Conversation.
    pub conversation_id: Uuid,
    /// Index.
    pub turn_index: i16,
    /// Owner.
    pub user_id: Uuid,
    /// `partner` or `learner`.
    pub role: &'a str,
    /// Text.
    pub text: &'a str,
    /// Learner turn attempt.
    pub attempt_id: Option<Uuid>,
    /// `Recast[]` JSON.
    pub recasts: &'a Value,
    /// Partner latency.
    pub latency_ms: Option<i32>,
}

/// Insert a turn.
pub async fn insert_turn(ex: impl PgExecutor<'_>, t: &NewTurn<'_>) -> StoreResult<TurnRow> {
    let sql = format!(
        "INSERT INTO conversation_turns
             (conversation_id, turn_index, user_id, role, text, attempt_id, recasts, latency_ms)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING {TURN_COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(t.conversation_id)
        .bind(t.turn_index)
        .bind(t.user_id)
        .bind(t.role)
        .bind(t.text)
        .bind(t.attempt_id)
        .bind(t.recasts)
        .bind(t.latency_ms)
        .fetch_one(ex)
        .await?)
}

/// Every turn of a conversation, in order.
pub async fn turns(ex: impl PgExecutor<'_>, conversation_id: Uuid) -> StoreResult<Vec<TurnRow>> {
    let sql = format!(
        "SELECT {TURN_COLS} FROM conversation_turns WHERE conversation_id = $1 ORDER BY turn_index"
    );
    Ok(sqlx::query_as(&sql)
        .bind(conversation_id)
        .fetch_all(ex)
        .await?)
}

/// One turn.
pub async fn turn(
    ex: impl PgExecutor<'_>,
    conversation_id: Uuid,
    index: i16,
) -> StoreResult<Option<TurnRow>> {
    let sql = format!(
        "SELECT {TURN_COLS} FROM conversation_turns WHERE conversation_id = $1 AND turn_index = $2"
    );
    Ok(sqlx::query_as(&sql)
        .bind(conversation_id)
        .bind(index)
        .fetch_optional(ex)
        .await?)
}

/// The learner turn of an attempt.
pub async fn turn_by_attempt(
    ex: impl PgExecutor<'_>,
    attempt_id: Uuid,
) -> StoreResult<Option<TurnRow>> {
    let sql = format!("SELECT {TURN_COLS} FROM conversation_turns WHERE attempt_id = $1");
    Ok(sqlx::query_as(&sql)
        .bind(attempt_id)
        .fetch_optional(ex)
        .await?)
}

/// Set a learner turn's transcript.
pub async fn set_turn_text(
    ex: impl PgExecutor<'_>,
    conversation_id: Uuid,
    index: i16,
    text: &str,
) -> StoreResult<()> {
    sqlx::query(
        "UPDATE conversation_turns SET text = $3 WHERE conversation_id = $1 AND turn_index = $2",
    )
    .bind(conversation_id)
    .bind(index)
    .bind(text)
    .execute(ex)
    .await?;
    Ok(())
}

/// Set a partner turn's audio key and latency.
pub async fn set_turn_audio(
    ex: impl PgExecutor<'_>,
    conversation_id: Uuid,
    index: i16,
    audio_key: &str,
    latency_ms: Option<i32>,
) -> StoreResult<Option<TurnRow>> {
    let sql = format!(
        "UPDATE conversation_turns SET audio_key = $3, latency_ms = coalesce($4, latency_ms)
         WHERE conversation_id = $1 AND turn_index = $2 AND role = 'partner' RETURNING {TURN_COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(conversation_id)
        .bind(index)
        .bind(audio_key)
        .bind(latency_ms)
        .fetch_optional(ex)
        .await?)
}

/// Delete a turn (a learner turn whose attempt failed, superseded by a retry).
pub async fn delete_turn(
    ex: impl PgExecutor<'_>,
    conversation_id: Uuid,
    index: i16,
) -> StoreResult<()> {
    sqlx::query("DELETE FROM conversation_turns WHERE conversation_id = $1 AND turn_index = $2")
        .bind(conversation_id)
        .bind(index)
        .execute(ex)
        .await?;
    Ok(())
}

/// Conversations a learner started in `[from, to)`.
pub async fn count_started(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> StoreResult<i64> {
    let (n,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM conversations WHERE user_id = $1 AND started_at >= $2 AND started_at < $3",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_one(ex)
    .await?;
    Ok(n)
}
