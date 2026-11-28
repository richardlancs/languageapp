//! Billing (P3-BE-1): plan catalogue, effective entitlements, and the payment
//! provider port.
//!
//! **Test mode only.** The Stripe implementation (added by `phase3/billing`)
//! talks to `STRIPE_API_BASE`, default [`DEFAULT_STRIPE_API_BASE`]
//! (`stripe/stripe-mock` in Docker). [`ensure_test_key`] refuses live keys, so
//! this code can never charge a real card. Real Stripe test-mode keys and the
//! Stripe CLI webhook forwarder are a person's job.
//!
//! Webhooks: `POST /v1/billing/webhooks/stripe`, signature in the
//! `Stripe-Signature` header (`t=<unix>,v1=<hex HMAC-SHA256 of "t.payload">`),
//! verified against `STRIPE_WEBHOOK_SECRET` with a 300 s tolerance, idempotent
//! on the event ID. Handled: `checkout.session.completed`,
//! `customer.subscription.created|updated|deleted`, `invoice.paid`,
//! `invoice.payment_failed`.

#![forbid(unsafe_code)]

use clearspeak_domain::{
    BillingInterval, Entitlements, Plan, PlanId, PlanPrice, Subscription, UsageKind,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Env var with the Stripe secret key (must be `sk_test_...` or `rk_test_...`).
pub const ENV_STRIPE_SECRET_KEY: &str = "STRIPE_SECRET_KEY";
/// Env var with the webhook signing secret (`whsec_...`).
pub const ENV_STRIPE_WEBHOOK_SECRET: &str = "STRIPE_WEBHOOK_SECRET";
/// Env var with the Stripe API base URL.
pub const ENV_STRIPE_API_BASE: &str = "STRIPE_API_BASE";
/// Default API base: local stripe-mock.
pub const DEFAULT_STRIPE_API_BASE: &str = "http://127.0.0.1:12111";
/// Webhook timestamp tolerance, seconds.
pub const WEBHOOK_TOLERANCE_S: i64 = 300;

/// Billing failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BillingError {
    /// Missing or refused configuration (including any live key).
    #[error("billing not configured: {0}")]
    NotConfigured(String),
    /// Webhook signature missing, malformed, wrong or too old.
    #[error("webhook signature invalid: {0}")]
    BadSignature(String),
    /// The provider failed or is unreachable.
    #[error("payment provider error: {0}")]
    Provider(String),
    /// Unknown plan, price or region.
    #[error("unknown plan or price: {0}")]
    UnknownPlan(String),
}

/// Refuse anything but a test-mode key.
pub fn ensure_test_key(key: &str) -> Result<(), BillingError> {
    if key.starts_with("sk_test_") || key.starts_with("rk_test_") {
        Ok(())
    } else {
        Err(BillingError::NotConfigured(
            "only Stripe test-mode keys (sk_test_/rk_test_) are accepted".into(),
        ))
    }
}

/// The plan catalogue. Prices are placeholders until a person sets them.
pub fn catalogue() -> Vec<Plan> {
    let price = |region: &str, currency: &str, amount_minor: u64, interval| PlanPrice {
        region: region.into(),
        currency: currency.into(),
        amount_minor,
        interval,
        provider_price_id: None,
    };
    vec![
        Plan {
            id: PlanId::Free,
            name: "Free".into(),
            entitlements: Entitlements::FREE,
            prices: vec![],
        },
        Plan {
            id: PlanId::Plus,
            name: "Plus".into(),
            entitlements: Entitlements::PLUS,
            prices: vec![
                price("default", "usd", 999, BillingInterval::Month),
                price("default", "usd", 7_999, BillingInterval::Year),
                price("JP", "jpy", 1_200, BillingInterval::Month),
                price("IN", "inr", 39_900, BillingInterval::Month),
            ],
        },
    ]
}

/// Effective plan for a subscription (free unless it grants paid access).
pub fn effective_plan(subscription: Option<&Subscription>) -> (PlanId, Entitlements) {
    match subscription {
        Some(s) if s.status.grants_paid_access() => (
            s.plan_id,
            match s.plan_id {
                PlanId::Free => Entitlements::FREE,
                PlanId::Plus => Entitlements::PLUS,
            },
        ),
        _ => (PlanId::Free, Entitlements::FREE),
    }
}

/// Start a hosted checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutRequest {
    /// Learner (sent to the provider as `client_reference_id` only; no email or name).
    pub user_id: Uuid,
    /// Plan.
    pub plan_id: PlanId,
    /// Period.
    pub interval: BillingInterval,
    /// Pricing region.
    pub region: String,
    /// Redirect after success.
    pub success_url: String,
    /// Redirect after cancel.
    pub cancel_url: String,
}

/// A hosted checkout session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutSession {
    /// Provider session ID (`cs_test_...`).
    pub id: String,
    /// URL to redirect the learner to.
    pub url: String,
}

/// The payment provider port (Stripe in test mode; fake in tests).
#[async_trait::async_trait]
pub trait PaymentProvider: Send + Sync + 'static {
    /// `stripe` or `fake`.
    fn name(&self) -> &'static str;
    /// Create a hosted checkout session.
    async fn create_checkout(&self, req: &CheckoutRequest)
    -> Result<CheckoutSession, BillingError>;
    /// Create a customer-portal session (manage card, cancel); returns its URL.
    async fn create_portal(
        &self,
        provider_customer_id: &str,
        return_url: &str,
    ) -> Result<String, BillingError>;
}

/// Deterministic provider for tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakePaymentProvider;

#[async_trait::async_trait]
impl PaymentProvider for FakePaymentProvider {
    fn name(&self) -> &'static str {
        "fake"
    }

    async fn create_checkout(
        &self,
        req: &CheckoutRequest,
    ) -> Result<CheckoutSession, BillingError> {
        Ok(CheckoutSession {
            id: format!("cs_test_{}", req.user_id.simple()),
            url: format!("http://127.0.0.1:12111/checkout/{}", req.user_id.simple()),
        })
    }

    async fn create_portal(
        &self,
        provider_customer_id: &str,
        _return_url: &str,
    ) -> Result<String, BillingError> {
        Ok(format!(
            "http://127.0.0.1:12111/portal/{provider_customer_id}"
        ))
    }
}

/// Whether one more unit of `kind` fits today's usage (the middleware's check).
pub fn allows(ent: &Entitlements, kind: UsageKind, used_today: u32, amount: u32) -> bool {
    ent.allows(kind, used_today, amount)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::SubscriptionStatus;
    use time::OffsetDateTime;

    #[test]
    fn live_keys_are_refused() {
        assert!(ensure_test_key("sk_test_123").is_ok());
        assert!(ensure_test_key("sk_live_123").is_err());
        assert!(ensure_test_key("").is_err());
    }

    #[test]
    fn past_due_keeps_paid_access_and_unpaid_drops_it() {
        let mut s = Subscription {
            plan_id: PlanId::Plus,
            status: SubscriptionStatus::PastDue,
            interval: BillingInterval::Month,
            current_period_end: OffsetDateTime::UNIX_EPOCH,
            cancel_at_period_end: false,
        };
        assert_eq!(effective_plan(Some(&s)).0, PlanId::Plus);
        s.status = SubscriptionStatus::Unpaid;
        assert_eq!(effective_plan(Some(&s)).0, PlanId::Free);
        assert!(!allows(&Entitlements::FREE, UsageKind::Attempts, 30, 1));
        assert!(allows(&Entitlements::PLUS, UsageKind::Attempts, 10_000, 1));
        assert_eq!(catalogue().len(), 2);
    }
}
