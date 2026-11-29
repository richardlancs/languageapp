//! Phase 4 persistence: drill packs, offline attempt links, devices and review reminders.

use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::StoreResult;

// --- reference audio digests -------------------------------------------------------------

/// Cached `(sha256 hex, bytes)` of a reference-audio object.
pub async fn digest_get(
    ex: impl PgExecutor<'_>,
    storage_key: &str,
) -> StoreResult<Option<(String, i64)>> {
    Ok(
        sqlx::query_as("SELECT sha256, bytes FROM item_audio_digests WHERE storage_key = $1")
            .bind(storage_key)
            .fetch_optional(ex)
            .await?,
    )
}

/// Store (or replace) a digest.
pub async fn digest_put(
    ex: impl PgExecutor<'_>,
    storage_key: &str,
    sha256: &str,
    bytes: i64,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO item_audio_digests (storage_key, sha256, bytes) VALUES ($1, $2, $3)
         ON CONFLICT (storage_key) DO UPDATE SET sha256 = EXCLUDED.sha256, bytes = EXCLUDED.bytes,
                                                 computed_at = now()",
    )
    .bind(storage_key)
    .bind(sha256)
    .bind(bytes)
    .execute(ex)
    .await?;
    Ok(())
}

// --- drill packs -----------------------------------------------------------------------

/// Store a pack once; returns its stored manifest and creation time (the first writer wins,
/// so a pack never changes).
pub async fn pack_put(
    ex: impl PgExecutor<'_> + Copy,
    pack_id: Uuid,
    version: &str,
    user_id: Uuid,
    manifest: &serde_json::Value,
) -> StoreResult<(serde_json::Value, OffsetDateTime)> {
    sqlx::query(
        "INSERT INTO drill_packs (pack_id, version, user_id, manifest) VALUES ($1, $2, $3, $4)
         ON CONFLICT (pack_id, version) DO NOTHING",
    )
    .bind(pack_id)
    .bind(version)
    .bind(user_id)
    .bind(manifest)
    .execute(ex)
    .await?;
    Ok(sqlx::query_as(
        "SELECT manifest, created_at FROM drill_packs WHERE pack_id = $1 AND version = $2",
    )
    .bind(pack_id)
    .bind(version)
    .fetch_one(ex)
    .await?)
}

// --- offline attempts ------------------------------------------------------------------

/// The server attempt for a client attempt ID, if already uploaded.
pub async fn offline_get(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    client_attempt_id: Uuid,
) -> StoreResult<Option<Uuid>> {
    let row: Option<(Uuid,)> = sqlx::query_as(
        "SELECT attempt_id FROM offline_attempts WHERE user_id = $1 AND client_attempt_id = $2",
    )
    .bind(user_id)
    .bind(client_attempt_id)
    .fetch_optional(ex)
    .await?;
    Ok(row.map(|r| r.0))
}

/// Link a client attempt to its server attempt (no-op when already linked).
pub async fn offline_insert(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    client_attempt_id: Uuid,
    attempt_id: Uuid,
    recorded_at: OffsetDateTime,
    local_result: Option<&serde_json::Value>,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO offline_attempts (user_id, client_attempt_id, attempt_id, recorded_at, local_result)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(client_attempt_id)
    .bind(attempt_id)
    .bind(recorded_at)
    .bind(local_result)
    .execute(ex)
    .await?;
    Ok(())
}

// --- devices -----------------------------------------------------------------------------

/// A `devices` row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DeviceRow {
    /// ID.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// `web`, `ios` or `android`.
    pub platform: String,
    /// Token, or the Web Push endpoint.
    pub token_key: String,
    /// Web Push `{p256dh, auth}`.
    pub web_keys: Option<serde_json::Value>,
    /// UI locale.
    pub locale: String,
    /// IANA zone.
    pub time_zone: Option<String>,
    /// Registered.
    pub created_at: OffsetDateTime,
}

const DEVICE_COLS: &str =
    "id, user_id, platform, token_key, web_keys, locale, time_zone, created_at";

/// A device to register.
#[derive(Debug, Clone)]
pub struct NewDevice<'a> {
    /// Owner.
    pub user_id: Uuid,
    /// Platform.
    pub platform: &'a str,
    /// Token or endpoint.
    pub token_key: &'a str,
    /// Web Push keys.
    pub web_keys: Option<&'a serde_json::Value>,
    /// Locale.
    pub locale: &'a str,
    /// Zone.
    pub time_zone: Option<&'a str>,
}

/// Register a device, or refresh it when `(platform, token)` is known (re-pointing it to this
/// user). Returns the row and whether it was newly created.
pub async fn device_upsert(
    ex: impl PgExecutor<'_>,
    d: &NewDevice<'_>,
) -> StoreResult<(DeviceRow, bool)> {
    let sql = format!(
        "INSERT INTO devices (user_id, platform, token_key, web_keys, locale, time_zone)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (platform, token_key) DO UPDATE SET
            user_id = EXCLUDED.user_id, web_keys = EXCLUDED.web_keys, locale = EXCLUDED.locale,
            time_zone = EXCLUDED.time_zone, last_seen_at = now()
         RETURNING {DEVICE_COLS}, (xmax = 0) AS inserted"
    );
    let row: DeviceWithFlag = sqlx::query_as(&sql)
        .bind(d.user_id)
        .bind(d.platform)
        .bind(d.token_key)
        .bind(d.web_keys)
        .bind(d.locale)
        .bind(d.time_zone)
        .fetch_one(ex)
        .await?;
    Ok((row.device, row.inserted))
}

#[derive(sqlx::FromRow)]
struct DeviceWithFlag {
    #[sqlx(flatten)]
    device: DeviceRow,
    inserted: bool,
}

/// The user's devices, newest first.
pub async fn devices_for(ex: impl PgExecutor<'_>, user_id: Uuid) -> StoreResult<Vec<DeviceRow>> {
    let sql = format!(
        "SELECT {DEVICE_COLS} FROM devices WHERE user_id = $1 ORDER BY created_at DESC, id"
    );
    Ok(sqlx::query_as(&sql).bind(user_id).fetch_all(ex).await?)
}

/// Delete one of the user's devices. False when it is not theirs or does not exist.
pub async fn device_delete(ex: impl PgExecutor<'_>, user_id: Uuid, id: Uuid) -> StoreResult<bool> {
    Ok(
        sqlx::query("DELETE FROM devices WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user_id)
            .execute(ex)
            .await?
            .rows_affected()
            > 0,
    )
}

/// Delete a device by ID (the push service said it is gone).
pub async fn device_remove(ex: impl PgExecutor<'_>, id: Uuid) -> StoreResult<()> {
    sqlx::query("DELETE FROM devices WHERE id = $1")
        .bind(id)
        .execute(ex)
        .await?;
    Ok(())
}

/// Keep at most `keep` devices for the user: delete the oldest beyond that.
pub async fn devices_trim(ex: impl PgExecutor<'_>, user_id: Uuid, keep: i64) -> StoreResult<()> {
    sqlx::query(
        "DELETE FROM devices WHERE id IN (
            SELECT id FROM devices WHERE user_id = $1 ORDER BY last_seen_at DESC, id OFFSET $2)",
    )
    .bind(user_id)
    .bind(keep)
    .execute(ex)
    .await?;
    Ok(())
}

// --- reminders ---------------------------------------------------------------------------

/// A learner's reminder preferences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderPrefs {
    /// Opted in.
    pub enabled: bool,
    /// Local time of day, minutes after midnight.
    pub local_minutes: i32,
}

/// Preferences (`None` = never set, so off).
pub async fn prefs_get(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
) -> StoreResult<Option<ReminderPrefs>> {
    let row: Option<(bool, i32)> = sqlx::query_as(
        "SELECT enabled, (extract(hour FROM local_time) * 60 + extract(minute FROM local_time))::int
         FROM reminder_prefs WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(ex)
    .await?;
    Ok(row.map(|(enabled, local_minutes)| ReminderPrefs {
        enabled,
        local_minutes,
    }))
}

/// Set preferences.
pub async fn prefs_put(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    p: &ReminderPrefs,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO reminder_prefs (user_id, enabled, local_time)
         VALUES ($1, $2, make_time($3 / 60, $3 % 60, 0))
         ON CONFLICT (user_id) DO UPDATE SET enabled = EXCLUDED.enabled,
            local_time = EXCLUDED.local_time, updated_at = now()",
    )
    .bind(user_id)
    .bind(p.enabled)
    .bind(p.local_minutes)
    .execute(ex)
    .await?;
    Ok(())
}

/// A learner to consider for a reminder right now.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ReminderCandidate {
    /// Learner.
    pub user_id: Uuid,
    /// The learner's local date.
    pub local_date: time::Date,
    /// The zone the local date was cut in (IANA).
    pub tz: String,
}

/// Opted-in learners with a device whose local time is within `window_minutes` after their
/// chosen time and who have no reminder yet for their local date. The learner's zone is the
/// profile zone, else the newest device's zone, else UTC.
pub async fn reminder_candidates(
    ex: impl PgExecutor<'_>,
    now: OffsetDateTime,
    window_minutes: i32,
) -> StoreResult<Vec<ReminderCandidate>> {
    Ok(sqlx::query_as(
        "WITH z AS (
            SELECT p.user_id, p.local_time,
                   COALESCE(up.time_zone,
                            (SELECT d.time_zone FROM devices d
                              WHERE d.user_id = p.user_id AND d.time_zone IS NOT NULL
                              ORDER BY d.last_seen_at DESC LIMIT 1),
                            'UTC') AS tz
              FROM reminder_prefs p
              JOIN users u ON u.id = p.user_id AND u.deleted_at IS NULL
              LEFT JOIN user_profiles up ON up.user_id = p.user_id
             WHERE p.enabled AND EXISTS (SELECT 1 FROM devices d WHERE d.user_id = p.user_id)
         ),
         -- Seconds since the chosen local time, wrapped past midnight, so a 22:00 reminder can
         -- still go out at 00:30. The reminder belongs to the local date it was scheduled for.
         w AS (
            SELECT user_id, tz, ($1 AT TIME ZONE tz) AS local_ts,
                   (extract(epoch FROM (($1 AT TIME ZONE tz))::time - local_time)::bigint
                      + 86400) % 86400 AS elapsed
              FROM z
         ),
         d AS (
            SELECT user_id, tz, elapsed,
                   (local_ts - make_interval(secs => elapsed))::date AS local_date
              FROM w
         )
         SELECT user_id, local_date, tz
           FROM d
          WHERE elapsed <= ($2::int * 60)
            AND NOT EXISTS (SELECT 1 FROM reminder_log l
                             WHERE l.user_id = d.user_id AND l.local_date = d.local_date)
          ORDER BY user_id",
    )
    .bind(now)
    .bind(window_minutes)
    .fetch_all(ex)
    .await?)
}

/// Claim the day's reminder. True for the one caller that wins (at most once per local date).
pub async fn reminder_claim(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    local_date: time::Date,
    due_count: i32,
) -> StoreResult<bool> {
    Ok(sqlx::query(
        "INSERT INTO reminder_log (user_id, local_date, due_count) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(local_date)
    .bind(due_count)
    .execute(ex)
    .await?
    .rows_affected()
        > 0)
}

/// Record how many devices accepted the reminder.
pub async fn reminder_delivered(
    ex: impl PgExecutor<'_>,
    user_id: Uuid,
    local_date: time::Date,
    delivered: i32,
) -> StoreResult<()> {
    sqlx::query("UPDATE reminder_log SET delivered = $3 WHERE user_id = $1 AND local_date = $2")
        .bind(user_id)
        .bind(local_date)
        .bind(delivered)
        .execute(ex)
        .await?;
    Ok(())
}
