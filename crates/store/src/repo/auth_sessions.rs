//! Opaque auth sessions (hashed tokens).

use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// A live session joined with its user.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SessionRow {
    /// Session ID.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// SHA-256 of the CSRF token.
    pub csrf_hash: Vec<u8>,
    /// Expiry.
    pub expires_at: OffsetDateTime,
}

/// Insert a session.
pub async fn insert(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    token_hash: &[u8],
    csrf_hash: &[u8],
    expires_at: OffsetDateTime,
) -> StoreResult<Uuid> {
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO auth_sessions (user_id, token_hash, csrf_hash, expires_at)
         VALUES ($1, $2, $3, $4) RETURNING id",
    )
    .bind(user_id)
    .bind(token_hash)
    .bind(csrf_hash)
    .bind(expires_at)
    .fetch_one(ex)
    .await?;
    Ok(id)
}

/// The live session for a token hash: not revoked, not expired, user not deleted.
pub async fn find_live(
    ex: impl PgExecutor<'_>,
    token_hash: &[u8],
) -> StoreResult<Option<SessionRow>> {
    Ok(sqlx::query_as(
        "SELECT s.id, s.user_id, s.csrf_hash, s.expires_at
         FROM auth_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now()
           AND u.deleted_at IS NULL",
    )
    .bind(token_hash)
    .fetch_optional(ex)
    .await?)
}

/// A live session whose user may be waiting out the deletion grace period.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PendingSessionRow {
    /// Session ID.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// SHA-256 of the CSRF token.
    pub csrf_hash: Vec<u8>,
    /// Expiry.
    pub expires_at: OffsetDateTime,
    /// Set when the user's deletion is scheduled (the account is blocked).
    pub user_deleted_at: Option<OffsetDateTime>,
}

/// Like [`find_live`], but also returns sessions of users whose deletion is scheduled.
/// Only for the few endpoints a pending-deletion account may use.
pub async fn find_live_or_pending(
    ex: impl PgExecutor<'_>,
    token_hash: &[u8],
) -> StoreResult<Option<PendingSessionRow>> {
    Ok(sqlx::query_as(
        "SELECT s.id, s.user_id, s.csrf_hash, s.expires_at, u.deleted_at AS user_deleted_at
         FROM auth_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now()",
    )
    .bind(token_hash)
    .fetch_optional(ex)
    .await?)
}

/// Revoke the session with this token hash. Returns whether a live row changed.
pub async fn revoke_by_token(ex: impl PgExecutor<'_>, token_hash: &[u8]) -> StoreResult<bool> {
    let r = sqlx::query(
        "UPDATE auth_sessions SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .execute(ex)
    .await?;
    Ok(r.rows_affected() > 0)
}

/// Revoke every live session of a user.
pub async fn revoke_all_for_user(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<u64> {
    let r = sqlx::query(
        "UPDATE auth_sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(ex)
    .await?;
    Ok(r.rows_affected())
}

/// Force a session's expiry (tests and admin tooling).
pub async fn set_expiry(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    expires_at: OffsetDateTime,
) -> StoreResult<()> {
    sqlx::query("UPDATE auth_sessions SET created_at = least(created_at, $2 - interval '1 second'), expires_at = $2 WHERE id = $1")
        .bind(id)
        .bind(expires_at)
        .execute(ex)
        .await?;
    Ok(())
}
