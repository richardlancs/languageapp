//! Billing service: checkout, portal, webhook-driven subscription state machine,
//! entitlements and usage limits.

use crate::repo::{self, SubscriptionRow};
use crate::{
    BillingError, CheckoutRequest, CheckoutSession, PaymentProvider, WEBHOOK_TOLERANCE_S,
    effective_plan, verify_webhook,
};
use clearspeak_domain::{
    BillingInterval, EntitlementState, Entitlements, Plan, PlanId, Subscription,
    SubscriptionStatus, UsageCounter, UsageKind,
};
use serde_json::Value;
use sqlx::PgPool;
use std::sync::Arc;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const KINDS: [UsageKind; 3] = [
    UsageKind::Attempts,
    UsageKind::FreeSpeechSeconds,
    UsageKind::ConversationTurns,
];

/// What a webhook delivery did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookOutcome {
    /// Event already processed (replayed delivery): nothing changed.
    Duplicate,
    /// Valid event that needs no change (unhandled type, stale, superseded...).
    Ignored(String),
    /// The subscription state changed. The gateway publishes `subscription.updated`
    /// with dedupe key `subscription.updated:<event_id>`.
    Applied {
        /// Provider event ID.
        event_id: String,
        /// Learner.
        user_id: Uuid,
        /// New effective plan.
        plan_id: PlanId,
        /// New subscription status.
        status: SubscriptionStatus,
    },
    /// The event refers to something not known yet (for example a subscription
    /// event before its checkout). Nothing was recorded: answer non-2xx so the
    /// provider retries.
    Deferred(String),
}

/// A successful usage check/consume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageDecision {
    /// Effective plan.
    pub plan_id: PlanId,
    /// Used today including this request.
    pub used: u32,
    /// Daily limit (`None` = unlimited).
    pub limit: Option<u32>,
    /// Next learner-local midnight.
    pub resets_at: OffsetDateTime,
}

/// A refused usage check. Map to HTTP 402 with the `code()` error code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QuotaError {
    /// Daily limit reached.
    #[error("daily {kind:?} limit reached ({used}/{limit})")]
    QuotaExceeded {
        /// Kind.
        kind: UsageKind,
        /// Used today.
        used: u32,
        /// Limit.
        limit: u32,
        /// Next learner-local midnight.
        resets_at: OffsetDateTime,
    },
    /// The plan does not include this feature at all.
    #[error("plan does not include {kind:?}")]
    PlanRequired {
        /// Kind.
        kind: UsageKind,
    },
    /// Billing storage failed (answer 5xx, not 402).
    #[error(transparent)]
    Billing(#[from] BillingError),
}

impl QuotaError {
    /// API error code (`quota_exceeded`, `plan_required`, `internal`).
    pub fn code(&self) -> &'static str {
        match self {
            QuotaError::QuotaExceeded { .. } => "quota_exceeded",
            QuotaError::PlanRequired { .. } => "plan_required",
            QuotaError::Billing(_) => "internal",
        }
    }
    /// HTTP status: 402 for quota and plan errors, 500 otherwise.
    pub fn http_status(&self) -> u16 {
        match self {
            QuotaError::Billing(_) => 500,
            _ => 402,
        }
    }
}

/// Billing service over Postgres and a [`PaymentProvider`].
#[derive(Clone)]
pub struct BillingService {
    pool: PgPool,
    provider: Arc<dyn PaymentProvider>,
    webhook_secret: String,
    plans: Vec<Plan>,
}

impl std::fmt::Debug for BillingService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BillingService")
            .field("provider", &self.provider.name())
            .finish_non_exhaustive()
    }
}

impl BillingService {
    /// Create the service. `webhook_secret` is `STRIPE_WEBHOOK_SECRET`.
    pub fn new(
        pool: PgPool,
        provider: Arc<dyn PaymentProvider>,
        webhook_secret: impl Into<String>,
        plans: Vec<Plan>,
    ) -> Self {
        Self {
            pool,
            provider,
            webhook_secret: webhook_secret.into(),
            plans,
        }
    }

    /// The plan catalogue (`GET /v1/plans`).
    pub fn plans(&self) -> &[Plan] {
        &self.plans
    }

    /// Create a hosted checkout for `plan_id` (reuses the learner's customer if any).
    pub async fn create_checkout(
        &self,
        user_id: Uuid,
        plan_id: PlanId,
        interval: BillingInterval,
        region: &str,
        success_url: &str,
        cancel_url: &str,
    ) -> Result<CheckoutSession, BillingError> {
        let customer_id = repo::customer_for_user(&self.pool, user_id).await?;
        self.provider
            .create_checkout(&CheckoutRequest {
                user_id,
                plan_id,
                interval,
                region: region.to_string(),
                success_url: success_url.to_string(),
                cancel_url: cancel_url.to_string(),
                customer_id,
            })
            .await
    }

    /// Customer-portal URL (manage card, cancel).
    pub async fn create_portal(
        &self,
        user_id: Uuid,
        return_url: &str,
    ) -> Result<String, BillingError> {
        let customer = repo::customer_for_user(&self.pool, user_id)
            .await?
            .ok_or(BillingError::NoCustomer)?;
        self.provider.create_portal(&customer, return_url).await
    }

    async fn zone(&self, tz: Option<&str>) -> Result<String, BillingError> {
        match tz {
            Some(z) if repo::zone_known(&self.pool, z).await? => Ok(z.to_string()),
            _ => Ok("UTC".to_string()),
        }
    }

    async fn effective(
        &self,
        user_id: Uuid,
    ) -> Result<(PlanId, Entitlements, Option<Subscription>), BillingError> {
        let row = repo::get_subscription(&self.pool, user_id, false).await?;
        let sub = row.map(|r| r.subscription);
        let (plan, ent) = effective_plan(sub.as_ref());
        Ok((plan, ent, sub))
    }

    /// Effective plan, subscription and today's usage (`GET /v1/billing/entitlements`).
    /// `tz` is `Me.time_zone`; unknown or absent means UTC.
    pub async fn entitlement_state(
        &self,
        user_id: Uuid,
        tz: Option<&str>,
        now: OffsetDateTime,
    ) -> Result<EntitlementState, BillingError> {
        let (plan_id, entitlements, subscription) = self.effective(user_id).await?;
        let zone = self.zone(tz).await?;
        let (used, resets_at) = repo::usage_today(&self.pool, user_id, now, &zone).await?;
        let usage = KINDS
            .iter()
            .map(|&kind| UsageCounter {
                kind,
                used: used
                    .iter()
                    .find(|(k, _)| k == repo::kind_str(kind))
                    .map_or(0, |(_, u)| *u),
                limit: entitlements.limit(kind),
                resets_at,
            })
            .collect();
        Ok(EntitlementState {
            plan_id,
            entitlements,
            subscription,
            usage,
        })
    }

    /// The gateway's check: atomically consume `amount` of `kind` for today, or
    /// refuse with a 402-mapped [`QuotaError`]. Call before creating an attempt,
    /// stream or conversation turn (for free-speech seconds, the expected duration;
    /// use [`Self::refund`] when a charged unit never reached scoring).
    pub async fn check_and_consume(
        &self,
        user_id: Uuid,
        tz: Option<&str>,
        kind: UsageKind,
        amount: u32,
        now: OffsetDateTime,
    ) -> Result<UsageDecision, QuotaError> {
        let (plan_id, ent, _) = self.effective(user_id).await?;
        let limit = ent.limit(kind);
        if limit == Some(0) {
            return Err(QuotaError::PlanRequired { kind });
        }
        let zone = self.zone(tz).await?;
        let (_, resets_at) = repo::usage_today(&self.pool, user_id, now, &zone).await?;
        match repo::consume_usage(&self.pool, user_id, kind, amount, limit, now, &zone).await? {
            Some(used) => Ok(UsageDecision {
                plan_id,
                used,
                limit,
                resets_at,
            }),
            None => {
                let (used, _) = repo::usage_today(&self.pool, user_id, now, &zone).await?;
                let used = used
                    .iter()
                    .find(|(k, _)| k == repo::kind_str(kind))
                    .map_or(0, |(_, u)| *u);
                Err(QuotaError::QuotaExceeded {
                    kind,
                    used,
                    limit: limit.unwrap_or(0),
                    resets_at,
                })
            }
        }
    }

    /// Give back `amount` of today's `kind` (a charged unit that never reached
    /// scoring). Never goes below zero; callers must refund each charge at most once.
    pub async fn refund(
        &self,
        user_id: Uuid,
        tz: Option<&str>,
        kind: UsageKind,
        amount: u32,
        now: OffsetDateTime,
    ) -> Result<(), QuotaError> {
        let zone = self.zone(tz).await?;
        repo::refund_usage(&self.pool, user_id, kind, amount, now, &zone).await?;
        Ok(())
    }

    /// Verify and process one webhook delivery (`now` is the server clock).
    pub async fn handle_webhook(
        &self,
        payload: &[u8],
        signature_header: &str,
        now: OffsetDateTime,
    ) -> Result<WebhookOutcome, BillingError> {
        verify_webhook(
            payload,
            signature_header,
            &self.webhook_secret,
            now.unix_timestamp(),
            WEBHOOK_TOLERANCE_S,
        )?;
        let ev: Value = serde_json::from_slice(payload)
            .map_err(|_| BillingError::BadEvent("not JSON".into()))?;
        let id = ev["id"]
            .as_str()
            .filter(|s| s.starts_with("evt_"))
            .ok_or_else(|| BillingError::BadEvent("missing id".into()))?;
        let kind = ev["type"]
            .as_str()
            .ok_or_else(|| BillingError::BadEvent("missing type".into()))?;
        let created = ev["created"]
            .as_i64()
            .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok())
            .ok_or_else(|| BillingError::BadEvent("missing created".into()))?;
        let obj = &ev["data"]["object"];

        let mut tx = self.pool.begin().await.map_err(repo::db)?;
        if !repo::record_event(&mut *tx, id, kind).await? {
            return Ok(WebhookOutcome::Duplicate);
        }
        let outcome = match kind {
            "checkout.session.completed" => self.on_checkout(&mut tx, id, obj, created).await?,
            "customer.subscription.created" | "customer.subscription.updated" => {
                self.on_subscription(&mut tx, id, obj, created, false)
                    .await?
            }
            "customer.subscription.deleted" => {
                self.on_subscription(&mut tx, id, obj, created, true)
                    .await?
            }
            "invoice.paid" => self.on_invoice(&mut tx, id, obj, created, true).await?,
            "invoice.payment_failed" => self.on_invoice(&mut tx, id, obj, created, false).await?,
            other => WebhookOutcome::Ignored(format!("unhandled event type {other}")),
        };
        if matches!(outcome, WebhookOutcome::Deferred(_)) {
            // Roll back (drops the event record) so the provider's retry is processed.
            return Ok(outcome);
        }
        tx.commit().await.map_err(repo::db)?;
        Ok(outcome)
    }

    async fn on_checkout(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        event_id: &str,
        obj: &Value,
        created: OffsetDateTime,
    ) -> Result<WebhookOutcome, BillingError> {
        if obj["mode"].as_str() != Some("subscription") {
            return Ok(WebhookOutcome::Ignored(
                "not a subscription checkout".into(),
            ));
        }
        let Some(user_id) = obj["client_reference_id"]
            .as_str()
            .and_then(|s| Uuid::parse_str(s).ok())
        else {
            return Ok(WebhookOutcome::Ignored("no client_reference_id".into()));
        };
        if !repo::user_exists(&mut **tx, user_id).await? {
            return Ok(WebhookOutcome::Ignored("unknown user".into()));
        }
        if let Some(c) = obj["customer"].as_str() {
            repo::upsert_customer(&mut **tx, user_id, c).await?;
        }
        let upd = Update {
            takeover: true,
            sub_id: obj["subscription"].as_str().map(str::to_string),
            status: Some(if obj["payment_status"].as_str() == Some("paid") {
                SubscriptionStatus::Active
            } else {
                SubscriptionStatus::Incomplete
            }),
            plan: obj["metadata"]["plan_id"].as_str().and_then(parse_plan),
            interval: obj["metadata"]["interval"]
                .as_str()
                .and_then(parse_interval),
            ..Update::default()
        };
        apply(tx, event_id, user_id, upd, created).await
    }

    async fn on_subscription(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        event_id: &str,
        obj: &Value,
        created: OffsetDateTime,
        deleted: bool,
    ) -> Result<WebhookOutcome, BillingError> {
        let Some(customer) = obj["customer"].as_str() else {
            return Ok(WebhookOutcome::Ignored("no customer".into()));
        };
        let Some(user_id) = repo::user_for_customer(&mut **tx, customer).await? else {
            return Ok(WebhookOutcome::Deferred("customer not known yet".into()));
        };
        let item = &obj["items"]["data"][0];
        let price_id = item["price"]["id"].as_str();
        let plan = price_id
            .and_then(|pid| {
                self.plans
                    .iter()
                    .find(|p| {
                        p.prices
                            .iter()
                            .any(|x| x.provider_price_id.as_deref() == Some(pid))
                    })
                    .map(|p| p.id)
            })
            .or_else(|| obj["metadata"]["plan_id"].as_str().and_then(parse_plan));
        let interval = item["price"]["recurring"]["interval"]
            .as_str()
            .or_else(|| item["plan"]["interval"].as_str())
            .or_else(|| obj["metadata"]["interval"].as_str())
            .and_then(parse_interval);
        let period_end = obj["current_period_end"]
            .as_i64()
            .or_else(|| item["current_period_end"].as_i64())
            .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok());
        let status = if deleted {
            Some(SubscriptionStatus::Canceled)
        } else {
            obj["status"].as_str().map(map_status)
        };
        let upd = Update {
            takeover: false,
            sub_id: obj["id"].as_str().map(str::to_string),
            status,
            plan,
            interval,
            period_end,
            cancel_at_period_end: if deleted {
                Some(false)
            } else {
                obj["cancel_at_period_end"].as_bool()
            },
            never_downgrade_to_incomplete: true,
            ..Update::default()
        };
        apply(tx, event_id, user_id, upd, created).await
    }

    async fn on_invoice(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        event_id: &str,
        obj: &Value,
        created: OffsetDateTime,
        paid: bool,
    ) -> Result<WebhookOutcome, BillingError> {
        let Some(sub_id) = obj["subscription"]
            .as_str()
            .or_else(|| obj["parent"]["subscription_details"]["subscription"].as_str())
        else {
            return Ok(WebhookOutcome::Ignored(
                "invoice without subscription".into(),
            ));
        };
        let Some(customer) = obj["customer"].as_str() else {
            return Ok(WebhookOutcome::Ignored("no customer".into()));
        };
        let Some(user_id) = repo::user_for_customer(&mut **tx, customer).await? else {
            return Ok(WebhookOutcome::Deferred("customer not known yet".into()));
        };
        let period_end = obj["lines"]["data"][0]["period"]["end"]
            .as_i64()
            .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok());
        let upd = Update {
            takeover: false,
            sub_id: Some(sub_id.to_string()),
            status: Some(if paid {
                SubscriptionStatus::Active
            } else {
                SubscriptionStatus::PastDue
            }),
            period_end: if paid { period_end } else { None },
            // A failed payment only degrades a subscription that was in good standing.
            only_from_good_standing: !paid,
            ..Update::default()
        };
        apply(tx, event_id, user_id, upd, created).await
    }
}

/// A partial subscription change derived from one event.
#[derive(Debug, Default)]
struct Update {
    /// Checkout completion: replaces any previous subscription.
    takeover: bool,
    sub_id: Option<String>,
    status: Option<SubscriptionStatus>,
    plan: Option<PlanId>,
    interval: Option<BillingInterval>,
    period_end: Option<OffsetDateTime>,
    cancel_at_period_end: Option<bool>,
    never_downgrade_to_incomplete: bool,
    only_from_good_standing: bool,
}

fn parse_plan(s: &str) -> Option<PlanId> {
    match s {
        "plus" => Some(PlanId::Plus),
        "free" => Some(PlanId::Free),
        _ => None,
    }
}

fn parse_interval(s: &str) -> Option<BillingInterval> {
    match s {
        "month" => Some(BillingInterval::Month),
        "year" => Some(BillingInterval::Year),
        _ => None,
    }
}

fn map_status(s: &str) -> SubscriptionStatus {
    match s {
        "active" => SubscriptionStatus::Active,
        "trialing" => SubscriptionStatus::Trialing,
        "past_due" => SubscriptionStatus::PastDue,
        "canceled" | "incomplete_expired" => SubscriptionStatus::Canceled,
        "unpaid" | "paused" => SubscriptionStatus::Unpaid,
        _ => SubscriptionStatus::Incomplete,
    }
}

/// The state machine: merge `upd` into the stored subscription.
async fn apply(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    event_id: &str,
    user_id: Uuid,
    upd: Update,
    created: OffsetDateTime,
) -> Result<WebhookOutcome, BillingError> {
    let existing: Option<SubscriptionRow> =
        repo::get_subscription(&mut **tx, user_id, true).await?;
    repo::set_event_user(&mut **tx, event_id, user_id).await?;
    let ignore = |why: &str| Ok(WebhookOutcome::Ignored(why.into()));

    let same_sub = match (&existing, &upd.sub_id) {
        (Some(e), Some(id)) => e.provider_subscription_id.as_deref() == Some(id.as_str()),
        _ => false,
    };
    if let Some(e) = &existing {
        if e.last_event_at > created {
            return ignore("stale event");
        }
        if !upd.takeover
            && e.provider_subscription_id.is_some()
            && upd.sub_id.is_some()
            && !same_sub
        {
            return ignore("event for a superseded subscription");
        }
    }
    // Inherit from the stored row unless a new checkout replaces it.
    let base = existing.as_ref().filter(|_| !upd.takeover || same_sub);
    let prev_status = base.map(|b| b.subscription.status);
    let mut status = upd
        .status
        .or(prev_status)
        .unwrap_or(SubscriptionStatus::Incomplete);
    if upd.only_from_good_standing
        && !matches!(
            prev_status,
            Some(
                SubscriptionStatus::Active
                    | SubscriptionStatus::Trialing
                    | SubscriptionStatus::PastDue
            )
        )
    {
        return ignore("payment failure outside good standing");
    }
    if (upd.never_downgrade_to_incomplete || upd.takeover)
        && status == SubscriptionStatus::Incomplete
        && prev_status.is_some_and(|p| p != SubscriptionStatus::Incomplete)
        && same_sub
    {
        status = prev_status.unwrap_or(status);
    }
    let plan_id = upd
        .plan
        .or(base.map(|b| b.subscription.plan_id))
        .unwrap_or(PlanId::Plus);
    let interval = upd
        .interval
        .or(base.map(|b| b.subscription.interval))
        .unwrap_or(BillingInterval::Month);
    let fallback_end = created
        + match interval {
            BillingInterval::Month => Duration::days(31),
            BillingInterval::Year => Duration::days(366),
        };
    let sub = Subscription {
        plan_id,
        status,
        interval,
        current_period_end: upd
            .period_end
            .or(base.map(|b| b.subscription.current_period_end))
            .unwrap_or(fallback_end),
        cancel_at_period_end: upd
            .cancel_at_period_end
            .or(base.map(|b| b.subscription.cancel_at_period_end))
            .unwrap_or(false),
    };
    let sub_id = upd.sub_id.clone().or_else(|| {
        existing
            .as_ref()
            .and_then(|e| e.provider_subscription_id.clone())
    });
    repo::put_subscription(&mut **tx, user_id, sub_id.as_deref(), &sub, created).await?;
    Ok(WebhookOutcome::Applied {
        event_id: event_id.to_string(),
        user_id,
        plan_id: effective_plan(Some(&sub)).0,
        status,
    })
}
