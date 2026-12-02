//! sqlx repository for billing tables. Runtime-checked queries; enums travel as text.

use crate::BillingError;
use clearspeak_domain::{BillingInterval, PlanId, Subscription, SubscriptionStatus, UsageKind};
use sqlx::{PgExecutor, Row};
use time::OffsetDateTime;
use uuid::Uuid;

pub(crate) fn db(e: sqlx::Error) -> BillingError {
    tracing::error!(error = %e, "billing db error");
    BillingError::Storage("database error".into())
}

fn status_str(s: SubscriptionStatus) -> &'static str {
    match s {
        SubscriptionStatus::Incomplete => "incomplete",
        SubscriptionStatus::Trialing => "trialing",
        SubscriptionStatus::Active => "active",
        SubscriptionStatus::PastDue => "past_due",
        SubscriptionStatus::Canceled => "canceled",
        SubscriptionStatus::Unpaid => "unpaid",
    }
}

fn parse_status(s: &str) -> SubscriptionStatus {
    match s {
        "trialing" => SubscriptionStatus::Trialing,
        "active" => SubscriptionStatus::Active,
        "past_due" => SubscriptionStatus::PastDue,
        "canceled" => SubscriptionStatus::Canceled,
        "unpaid" => SubscriptionStatus::Unpaid,
        _ => SubscriptionStatus::Incomplete,
    }
}

pub(crate) fn interval_str(i: BillingInterval) -> &'static str {
    match i {
        BillingInterval::Month => "month",
        BillingInterval::Year => "year",
    }
}

/// Wire string of a usage kind.
pub const fn kind_str(k: UsageKind) -> &'static str {
    match k {
        UsageKind::Attempts => "attempts",
        UsageKind::FreeSpeechSeconds => "free_speech_seconds",
        UsageKind::ConversationTurns => "conversation_turns",
    }
}

/// A stored subscription plus provider bookkeeping.
#[derive(Debug, Clone)]
pub struct SubscriptionRow {
    /// Domain view.
    pub subscription: Subscription,
    /// Provider subscription ID (`sub_...`), if known.
    pub provider_subscription_id: Option<String>,
    /// Provider `created` time of the newest event applied.
    pub last_event_at: OffsetDateTime,
}

/// Whether the user exists.
pub async fn user_exists<'e>(ex: impl PgExecutor<'e>, user_id: Uuid) -> Result<bool, BillingError> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)")
        .bind(user_id)
        .fetch_one(ex)
        .await
        .map_err(db)
}

/// Record the user <-> provider customer mapping (idempotent).
pub async fn upsert_customer<'e>(
    ex: impl PgExecutor<'e>,
    user_id: Uuid,
    customer_id: &str,
) -> Result<(), BillingError> {
    sqlx::query(
        "INSERT INTO billing_customers (user_id, provider_customer_id) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET provider_customer_id = EXCLUDED.provider_customer_id",
    )
    .bind(user_id)
    .bind(customer_id)
    .execute(ex)
    .await
    .map_err(db)?;
    Ok(())
}

/// The user's provider customer ID.
pub async fn customer_for_user<'e>(
    ex: impl PgExecutor<'e>,
    user_id: Uuid,
) -> Result<Option<String>, BillingError> {
    sqlx::query_scalar("SELECT provider_customer_id FROM billing_customers WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(ex)
        .await
        .map_err(db)
}

/// Which user owns a provider customer.
pub async fn user_for_customer<'e>(
    ex: impl PgExecutor<'e>,
    customer_id: &str,
) -> Result<Option<Uuid>, BillingError> {
    sqlx::query_scalar("SELECT user_id FROM billing_customers WHERE provider_customer_id = $1")
        .bind(customer_id)
        .fetch_optional(ex)
        .await
        .map_err(db)
}

/// Load a subscription; `lock` takes a row lock for read-modify-write inside a transaction.
pub async fn get_subscription<'e>(
    ex: impl PgExecutor<'e>,
    user_id: Uuid,
    lock: bool,
) -> Result<Option<SubscriptionRow>, BillingError> {
    let sql = if lock {
        "SELECT provider_subscription_id, plan_id, status, interval, current_period_end,
                cancel_at_period_end, last_event_at FROM subscriptions WHERE user_id = $1 FOR UPDATE"
    } else {
        "SELECT provider_subscription_id, plan_id, status, interval, current_period_end,
                cancel_at_period_end, last_event_at FROM subscriptions WHERE user_id = $1"
    };
    let row = sqlx::query(sql)
        .bind(user_id)
        .fetch_optional(ex)
        .await
        .map_err(db)?;
    let Some(r) = row else { return Ok(None) };
    let plan: String = r.get("plan_id");
    let interval: String = r.get("interval");
    let status: String = r.get("status");
    Ok(Some(SubscriptionRow {
        provider_subscription_id: r.get("provider_subscription_id"),
        last_event_at: r.get("last_event_at"),
        subscription: Subscription {
            plan_id: if plan == "plus" {
                PlanId::Plus
            } else {
                PlanId::Free
            },
            status: parse_status(&status),
            interval: if interval == "year" {
                BillingInterval::Year
            } else {
                BillingInterval::Month
            },
            current_period_end: r.get("current_period_end"),
            cancel_at_period_end: r.get("cancel_at_period_end"),
        },
    }))
}

/// Insert or replace a subscription row.
pub async fn put_subscription<'e>(
    ex: impl PgExecutor<'e>,
    user_id: Uuid,
    provider_subscription_id: Option<&str>,
    s: &Subscription,
    last_event_at: OffsetDateTime,
) -> Result<(), BillingError> {
    sqlx::query(
        "INSERT INTO subscriptions (user_id, provider_subscription_id, plan_id, status, interval,
                                    current_period_end, cancel_at_period_end, last_event_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (user_id) DO UPDATE SET
            provider_subscription_id = EXCLUDED.provider_subscription_id,
            plan_id = EXCLUDED.plan_id, status = EXCLUDED.status, interval = EXCLUDED.interval,
            current_period_end = EXCLUDED.current_period_end,
            cancel_at_period_end = EXCLUDED.cancel_at_period_end,
            last_event_at = EXCLUDED.last_event_at",
    )
    .bind(user_id)
    .bind(provider_subscription_id)
    .bind(s.plan_id.as_str())
    .bind(status_str(s.status))
    .bind(interval_str(s.interval))
    .bind(s.current_period_end)
    .bind(s.cancel_at_period_end)
    .bind(last_event_at)
    .execute(ex)
    .await
    .map_err(db)?;
    Ok(())
}

/// Record a processed event; `false` if it was already recorded (duplicate delivery).
pub async fn record_event<'e>(
    ex: impl PgExecutor<'e>,
    event_id: &str,
    event_type: &str,
) -> Result<bool, BillingError> {
    let r = sqlx::query(
        "INSERT INTO billing_events (provider_event_id, event_type) VALUES ($1, $2)
         ON CONFLICT (provider_event_id) DO NOTHING",
    )
    .bind(event_id)
    .bind(event_type)
    .execute(ex)
    .await
    .map_err(db)?;
    Ok(r.rows_affected() == 1)
}

/// Attach the resolved user to a recorded event (audit).
pub async fn set_event_user<'e>(
    ex: impl PgExecutor<'e>,
    event_id: &str,
    user_id: Uuid,
) -> Result<(), BillingError> {
    sqlx::query("UPDATE billing_events SET user_id = $2 WHERE provider_event_id = $1")
        .bind(event_id)
        .bind(user_id)
        .execute(ex)
        .await
        .map_err(db)?;
    Ok(())
}

/// Whether `name` is a known IANA zone (so SQL zone conversion cannot fail).
pub async fn zone_known<'e>(ex: impl PgExecutor<'e>, name: &str) -> Result<bool, BillingError> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
        .bind(name)
        .fetch_one(ex)
        .await
        .map_err(db)
}

/// Atomically add `amount` to today's counter unless that would exceed `limit`
/// (`None` = unlimited). Returns the new total, or `None` if denied. "Today" is
/// the date of `now` in IANA zone `tz` (must be known).
pub async fn consume_usage<'e>(
    ex: impl PgExecutor<'e>,
    user_id: Uuid,
    kind: UsageKind,
    amount: u32,
    limit: Option<u32>,
    now: OffsetDateTime,
    tz: &str,
) -> Result<Option<u32>, BillingError> {
    let used: Option<i32> = sqlx::query_scalar(
        "INSERT INTO usage_daily (user_id, day, kind, used)
         SELECT $1, ($4::timestamptz AT TIME ZONE $5)::date, $2, $3
          WHERE $6::int IS NULL OR $3 <= $6
         ON CONFLICT (user_id, day, kind) DO UPDATE
            SET used = usage_daily.used + EXCLUDED.used
          WHERE $6::int IS NULL OR usage_daily.used + EXCLUDED.used <= $6
         RETURNING used",
    )
    .bind(user_id)
    .bind(kind_str(kind))
    .bind(i32::try_from(amount).unwrap_or(i32::MAX))
    .bind(now)
    .bind(tz)
    .bind(limit.map(|l| i32::try_from(l).unwrap_or(i32::MAX)))
    .fetch_optional(ex)
    .await
    .map_err(db)?;
    Ok(used.map(|u| u.max(0) as u32))
}

/// Give back `amount` of today's counter (never below zero). Used when a charged
/// unit never reached scoring. "Today" is the date of `now` in IANA zone `tz`.
pub async fn refund_usage<'e>(
    ex: impl PgExecutor<'e>,
    user_id: Uuid,
    kind: UsageKind,
    amount: u32,
    now: OffsetDateTime,
    tz: &str,
) -> Result<(), BillingError> {
    sqlx::query(
        "UPDATE usage_daily SET used = GREATEST(used - $3, 0)
          WHERE user_id = $1 AND kind = $2 AND day = ($4::timestamptz AT TIME ZONE $5)::date",
    )
    .bind(user_id)
    .bind(kind_str(kind))
    .bind(i32::try_from(amount).unwrap_or(i32::MAX))
    .bind(now)
    .bind(tz)
    .execute(ex)
    .await
    .map_err(db)?;
    Ok(())
}

/// Today's used amounts per kind (kinds with no row are absent) and the next
/// local midnight in zone `tz` (must be known).
pub async fn usage_today(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    now: OffsetDateTime,
    tz: &str,
) -> Result<(Vec<(String, u32)>, OffsetDateTime), BillingError> {
    let resets: OffsetDateTime = sqlx::query_scalar(
        "SELECT (date_trunc('day', $1::timestamptz AT TIME ZONE $2) + interval '1 day') AT TIME ZONE $2",
    )
    .bind(now)
    .bind(tz)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    let rows = sqlx::query(
        "SELECT kind, used FROM usage_daily
          WHERE user_id = $1 AND day = ($2::timestamptz AT TIME ZONE $3)::date",
    )
    .bind(user_id)
    .bind(now)
    .bind(tz)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let used = rows
        .iter()
        .map(|r| {
            (
                r.get::<String, _>("kind"),
                r.get::<i32, _>("used").max(0) as u32,
            )
        })
        .collect();
    Ok((used, resets))
}
