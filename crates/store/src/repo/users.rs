//! `users` and `user_profiles`.

use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

/// A `users` row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserRow {
    /// User ID.
    pub id: Uuid,
    /// Email as entered.
    pub email: String,
    /// When the email was verified (OAuth with a verified email sets it).
    pub email_verified_at: Option<OffsetDateTime>,
    /// argon2id PHC string; `None` for OAuth-only accounts.
    pub password_hash: Option<String>,
    /// ISO 3166-1 alpha-2.
    pub country_code: Option<String>,
    /// 18+ self-attestation time.
    pub age_confirmed_at: Option<OffsetDateTime>,
    /// Creation time.
    pub created_at: OffsetDateTime,
    /// Erasure requested.
    pub deleted_at: Option<OffsetDateTime>,
}

/// A `user_profiles` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ProfileRow {
    /// Display name.
    pub display_name: Option<String>,
    /// L1 code; `None` until an OAuth sign-up finishes onboarding.
    pub l1: Option<String>,
    /// `us` or `uk`.
    pub target_accent: String,
    /// CEFR level.
    pub level: Option<String>,
    /// Goal slugs.
    pub goals: Vec<String>,
    /// UI locale (BCP 47, Phase 3).
    pub ui_locale: String,
    /// IANA time zone; `None` = UTC (Phase 3).
    pub time_zone: Option<String>,
    /// Weekly report email opt-in (Phase 3, off by default).
    pub notify_weekly_report_email: bool,
    /// Phase 5A scoring strictness: `intelligible`, `clear` or `near_native`.
    pub scoring_strictness: String,
}

/// Fields for a new user.
#[derive(Debug, Clone)]
pub struct NewUser<'a> {
    /// Email.
    pub email: &'a str,
    /// argon2id hash, if a password account.
    pub password_hash: Option<&'a str>,
    /// Country.
    pub country_code: Option<&'a str>,
    /// Whether the 18+ attestation was given now.
    pub age_confirmed: bool,
    /// Whether the email is already verified (by the OIDC provider).
    pub email_verified: bool,
}

const USER_COLS: &str = "id, email, email_verified_at, password_hash, country_code::text AS country_code, \
     age_confirmed_at, created_at, deleted_at";

/// Insert a user. Fails with `UniqueViolation("users_email_live_key")` if the
/// email is taken.
pub async fn insert(ex: impl PgExecutor<'_>, u: &NewUser<'_>) -> StoreResult<UserRow> {
    let sql = format!(
        "INSERT INTO users (email, password_hash, country_code, age_confirmed_at, email_verified_at)
         VALUES ($1, $2, $3, CASE WHEN $4 THEN now() END, CASE WHEN $5 THEN now() END)
         RETURNING {USER_COLS}"
    );
    Ok(sqlx::query_as(&sql)
        .bind(u.email)
        .bind(u.password_hash)
        .bind(u.country_code)
        .bind(u.age_confirmed)
        .bind(u.email_verified)
        .fetch_one(ex)
        .await?)
}

/// Live (not deleted) user by email, case-insensitive.
pub async fn find_live_by_email(
    ex: impl PgExecutor<'_>,
    email: &str,
) -> StoreResult<Option<UserRow>> {
    let sql = format!(
        "SELECT {USER_COLS} FROM users WHERE lower(email) = lower($1) AND deleted_at IS NULL"
    );
    Ok(sqlx::query_as(&sql).bind(email).fetch_optional(ex).await?)
}

/// The account a sign-in may use: the live account for this email, else (so a learner can
/// cancel it) the one whose deletion is still in its grace period. Case-insensitive.
pub async fn find_for_login_by_email(
    ex: impl PgExecutor<'_>,
    email: &str,
) -> StoreResult<Option<UserRow>> {
    let sql = format!(
        "SELECT {USER_COLS} FROM users WHERE lower(email) = lower($1)
         ORDER BY (deleted_at IS NOT NULL), deleted_at DESC LIMIT 1"
    );
    Ok(sqlx::query_as(&sql).bind(email).fetch_optional(ex).await?)
}

/// When this user's `scheduled` deletion will run, if one is waiting out its grace period.
pub async fn pending_deletion_date(
    ex: impl PgExecutor<'_>,
    id: Uuid,
) -> StoreResult<Option<OffsetDateTime>> {
    let row: Option<(Option<OffsetDateTime>,)> = sqlx::query_as(
        "SELECT scheduled_for FROM dsar_jobs
         WHERE user_id = $1 AND kind = 'delete' AND status = 'scheduled'
         ORDER BY requested_at DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(ex)
    .await?;
    Ok(row.and_then(|r| r.0))
}

/// User by ID (including deleted ones; callers check `deleted_at`).
pub async fn find_by_id(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<Option<UserRow>> {
    let sql = format!("SELECT {USER_COLS} FROM users WHERE id = $1");
    Ok(sqlx::query_as(&sql).bind(id).fetch_optional(ex).await?)
}

/// Set (or clear) the country code.
pub async fn set_country(
    ex: impl PgExecutor<'_>,
    id: Uuid,
    country: Option<&str>,
) -> StoreResult<()> {
    sqlx::query("UPDATE users SET country_code = $2 WHERE id = $1")
        .bind(id)
        .bind(country)
        .execute(ex)
        .await?;
    Ok(())
}

/// Record the 18+ attestation if not already recorded.
pub async fn confirm_age(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<()> {
    sqlx::query(
        "UPDATE users SET age_confirmed_at = now() WHERE id = $1 AND age_confirmed_at IS NULL",
    )
    .bind(id)
    .execute(ex)
    .await?;
    Ok(())
}

/// Insert a profile.
pub async fn insert_profile(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    p: &ProfileRow,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO user_profiles (user_id, display_name, l1, target_accent, level, goals,
                                    ui_locale, time_zone, notify_weekly_report_email, scoring_strictness)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(user_id)
    .bind(&p.display_name)
    .bind(&p.l1)
    .bind(&p.target_accent)
    .bind(&p.level)
    .bind(&p.goals)
    .bind(&p.ui_locale)
    .bind(&p.time_zone)
    .bind(p.notify_weekly_report_email)
    .bind(&p.scoring_strictness)
    .execute(ex)
    .await?;
    Ok(())
}

/// Replace every editable profile field.
pub async fn update_profile(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    p: &ProfileRow,
) -> StoreResult<()> {
    sqlx::query(
        "UPDATE user_profiles SET display_name = $2, l1 = $3, target_accent = $4, level = $5, goals = $6,
                ui_locale = $7, time_zone = $8, notify_weekly_report_email = $9,
                scoring_strictness = $10
         WHERE user_id = $1",
    )
    .bind(user_id)
    .bind(&p.display_name)
    .bind(&p.l1)
    .bind(&p.target_accent)
    .bind(&p.level)
    .bind(&p.goals)
    .bind(&p.ui_locale)
    .bind(&p.time_zone)
    .bind(p.notify_weekly_report_email)
    .bind(&p.scoring_strictness)
    .execute(ex)
    .await?;
    Ok(())
}

/// The user's profile.
pub async fn get_profile(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
) -> StoreResult<Option<ProfileRow>> {
    Ok(sqlx::query_as(
        "SELECT display_name, l1::text AS l1, target_accent::text AS target_accent,
                level::text AS level, goals, ui_locale, time_zone, notify_weekly_report_email,
                scoring_strictness
         FROM user_profiles WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(ex)
    .await?)
}

/// Whether `email` belongs to an account pending deletion (blocked, with an open
/// delete job). Such an address stays reserved until the erasure completes.
pub async fn email_pending_deletion(ex: impl PgExecutor<'_>, email: &str) -> StoreResult<bool> {
    let (b,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM users u WHERE lower(u.email) = lower($1) AND u.deleted_at IS NOT NULL
           AND EXISTS (SELECT 1 FROM dsar_jobs j WHERE j.user_id = u.id AND j.kind = 'delete'
                       AND j.status IN ('scheduled', 'queued', 'running')))",
    )
    .bind(email)
    .fetch_one(ex)
    .await?;
    Ok(b)
}
