//! OIDC identities and in-flight login state.

use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// An in-flight login.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LoginStateRow {
    /// Provider name.
    pub provider: String,
    /// PKCE code verifier.
    pub pkce_verifier: String,
    /// ID-token nonce.
    pub nonce: String,
    /// Where to land afterwards.
    pub return_to: String,
}

/// Store a new login state.
pub async fn insert_state(
    ex: impl PgExecutor<'_>,
    state_hash: &[u8],
    s: &LoginStateRow,
    expires_at: OffsetDateTime,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO oauth_login_states (state_hash, provider, pkce_verifier, nonce, return_to, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(state_hash)
    .bind(&s.provider)
    .bind(&s.pkce_verifier)
    .bind(&s.nonce)
    .bind(&s.return_to)
    .bind(expires_at)
    .execute(ex)
    .await?;
    Ok(())
}

/// Consume a login state (single use). Expired states are not returned.
pub async fn take_state(
    ex: impl PgExecutor<'_>,
    state_hash: &[u8],
) -> StoreResult<Option<LoginStateRow>> {
    Ok(sqlx::query_as(
        "DELETE FROM oauth_login_states WHERE state_hash = $1 AND expires_at > now()
         RETURNING provider, pkce_verifier, nonce, return_to",
    )
    .bind(state_hash)
    .fetch_optional(ex)
    .await?)
}

/// User linked to `(provider, subject)`, including an account whose deletion is scheduled:
/// it signs in to a restricted session where it can cancel, as with a password. Erasing the
/// account removes its identities, so none is left to match after the grace period.
pub async fn find_identity(
    ex: impl PgExecutor<'_>,
    provider: &str,
    subject: &str,
) -> StoreResult<Option<Uuid>> {
    let row: Option<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM oauth_identities WHERE provider = $1 AND subject = $2")
            .bind(provider)
            .bind(subject)
            .fetch_optional(ex)
            .await?;
    Ok(row.map(|r| r.0))
}

/// Link an identity to a user.
pub async fn insert_identity(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    provider: &str,
    subject: &str,
) -> StoreResult<()> {
    sqlx::query("INSERT INTO oauth_identities (user_id, provider, subject) VALUES ($1, $2, $3)")
        .bind(user_id)
        .bind(provider)
        .bind(subject)
        .execute(ex)
        .await?;
    Ok(())
}
