//! Learning sessions (`sessions`), including placement sessions.

use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// A `sessions` row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SessionRow {
    /// ID (= placement ID for kind `placement`).
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// `practice`, `review`, `placement`, ...
    pub kind: String,
    /// `active`, `completed`, `abandoned`.
    pub status: String,
    /// `SessionPlan` or `PlacementState` JSON.
    pub plan: Option<serde_json::Value>,
    /// The pending `ItemChoice` (re-served by `next`).
    pub current_choice: Option<serde_json::Value>,
    /// `LearnerState` JSON at session start.
    pub learner_before: Option<serde_json::Value>,
    /// `SessionSummary` / `PlacementResult` JSON once ended.
    pub summary: Option<serde_json::Value>,
    /// Start.
    pub started_at: OffsetDateTime,
    /// End.
    pub ended_at: Option<OffsetDateTime>,
}

const COLS: &str = "id, user_id, kind, status, plan, current_choice, learner_before, summary, started_at, ended_at";

/// A new session.
#[derive(Debug, Clone)]
pub struct NewSession<'a> {
    /// ID.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Kind.
    pub kind: &'a str,
    /// Plan JSON.
    pub plan: &'a serde_json::Value,
    /// Pending choice.
    pub current_choice: Option<&'a serde_json::Value>,
    /// Learner snapshot.
    pub learner_before: Option<&'a serde_json::Value>,
    /// Start time.
    pub started_at: OffsetDateTime,
}

/// Insert an `active` session.
pub async fn insert(ex: impl PgExecutor<'_>, s: &NewSession<'_>) -> StoreResult<SessionRow> {
    let sql = format!(
        "INSERT INTO sessions (id, user_id, kind, status, plan, current_choice, learner_before, started_at)
         VALUES ($1, $2, $3, 'active', $4, $5, $6, $7) RETURNING {COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(s.id)
        .bind(s.user_id)
        .bind(s.kind)
        .bind(s.plan)
        .bind(s.current_choice)
        .bind(s.learner_before)
        .bind(s.started_at)
        .fetch_one(ex)
        .await?)
}

/// A session owned by `user_id`.
pub async fn get_owned(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    user_id: Uuid,
) -> StoreResult<Option<SessionRow>> {
    let sql = format!("SELECT {COLS} FROM sessions WHERE id = $1 AND user_id = $2");
    Ok(sqlx::query_as(&sql)
        .bind(id)
        .bind(user_id)
        .fetch_optional(ex)
        .await?)
}

/// A session owned by `user_id`, locked for update (use inside a transaction).
pub async fn lock_owned(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    user_id: Uuid,
) -> StoreResult<Option<SessionRow>> {
    let sql = format!("SELECT {COLS} FROM sessions WHERE id = $1 AND user_id = $2 FOR UPDATE");
    Ok(sqlx::query_as(&sql)
        .bind(id)
        .bind(user_id)
        .fetch_optional(ex)
        .await?)
}

/// Abandon the user's active sessions: placements (`placement = true`) or the others.
/// Keeps `plan.status` / `plan.ended_at` in step for `SessionPlan` plans.
pub async fn abandon_active(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    placement: bool,
    now: OffsetDateTime,
) -> StoreResult<u64> {
    let r = sqlx::query(
        "UPDATE sessions
         SET status = 'abandoned', ended_at = GREATEST($3, started_at), current_choice = NULL,
             plan = CASE WHEN plan ? 'status'
                         THEN plan || jsonb_build_object('status', 'abandoned',
                                'ended_at', to_char(GREATEST($3, started_at) AT TIME ZONE 'UTC',
                                                    'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'))
                         ELSE plan END
         WHERE user_id = $1 AND status = 'active' AND (kind = 'placement') = $2",
    )
    .bind(user_id)
    .bind(placement)
    .bind(now)
    .execute(ex)
    .await?;
    Ok(r.rows_affected())
}

/// Fields written back after a change.
#[derive(Debug, Clone)]
pub struct SessionUpdate<'a> {
    /// New status.
    pub status: &'a str,
    /// New plan.
    pub plan: &'a serde_json::Value,
    /// Pending choice (`None` clears it).
    pub current_choice: Option<&'a serde_json::Value>,
    /// Summary (`None` keeps the stored one).
    pub summary: Option<&'a serde_json::Value>,
    /// End time (`None` keeps the stored one).
    pub ended_at: Option<OffsetDateTime>,
}

/// Write back a session.
pub async fn update(ex: impl PgExecutor<'_>, id: Uuid, u: &SessionUpdate<'_>) -> StoreResult<()> {
    sqlx::query(
        "UPDATE sessions SET status = $2, plan = $3, current_choice = $4,
                summary = COALESCE($5, summary), ended_at = COALESCE($6, ended_at)
         WHERE id = $1",
    )
    .bind(id)
    .bind(u.status)
    .bind(u.plan)
    .bind(u.current_choice)
    .bind(u.summary)
    .bind(u.ended_at)
    .execute(ex)
    .await?;
    Ok(())
}

/// The user's active non-placement session.
pub async fn active_id(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<Option<Uuid>> {
    let row: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM sessions WHERE user_id = $1 AND status = 'active' AND kind <> 'placement'
         ORDER BY started_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(ex)
    .await?;
    Ok(row.map(|r| r.0))
}
