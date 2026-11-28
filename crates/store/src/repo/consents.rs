//! Append-only `consents` records.

use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// A `consents` row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ConsentRow {
    /// Row ID.
    pub id: Uuid,
    /// Consent type string.
    pub consent_type: String,
    /// Policy version the learner saw.
    pub policy_version: String,
    /// Grant time.
    pub granted_at: OffsetDateTime,
    /// Revocation time.
    pub revoked_at: Option<OffsetDateTime>,
}

const COLS: &str = "id, consent_type, policy_version, granted_at, revoked_at";

/// Every consent record of a user, oldest first.
pub async fn list_for_user(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<Vec<ConsentRow>> {
    let sql = format!("SELECT {COLS} FROM consents WHERE user_id = $1 ORDER BY granted_at, id");
    Ok(sqlx::query_as(&sql).bind(user_id).fetch_all(ex).await?)
}

/// The active grant of one type, if any.
pub async fn active(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    consent_type: &str,
) -> StoreResult<Option<ConsentRow>> {
    let sql = format!(
        "SELECT {COLS} FROM consents WHERE user_id = $1 AND consent_type = $2 AND revoked_at IS NULL"
    );
    Ok(sqlx::query_as(&sql)
        .bind(user_id)
        .bind(consent_type)
        .fetch_optional(ex)
        .await?)
}

/// Insert a new grant. The caller revokes any active grant of the same type first.
pub async fn insert_grant(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    consent_type: &str,
    policy_version: &str,
    source: &str,
) -> StoreResult<ConsentRow> {
    let sql = format!(
        "INSERT INTO consents (user_id, consent_type, policy_version, source)
         VALUES ($1, $2, $3, $4) RETURNING {COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(user_id)
        .bind(consent_type)
        .bind(policy_version)
        .bind(source)
        .fetch_one(ex)
        .await?)
}

/// Revoke the active grant of one type. Returns the revoked row, if there was one.
pub async fn revoke_active(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    consent_type: &str,
) -> StoreResult<Option<ConsentRow>> {
    let sql = format!(
        "UPDATE consents SET revoked_at = greatest(now(), granted_at)
         WHERE user_id = $1 AND consent_type = $2 AND revoked_at IS NULL
         RETURNING {COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(user_id)
        .bind(consent_type)
        .fetch_optional(ex)
        .await?)
}
