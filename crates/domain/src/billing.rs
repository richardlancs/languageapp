//! Plans, subscriptions, entitlements and usage (P3-BE-1). Stripe is the only
//! payment provider and runs in test mode only (see `docs/phase3-plan.md`).

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// A plan. Matches OpenAPI `PlanId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanId {
    /// Free tier with daily limits.
    Free,
    /// Paid tier.
    Plus,
}

impl PlanId {
    /// Wire / database string.
    pub const fn as_str(self) -> &'static str {
        match self {
            PlanId::Free => "free",
            PlanId::Plus => "plus",
        }
    }
}

/// Billing period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingInterval {
    /// Monthly.
    Month,
    /// Yearly.
    Year,
}

/// One regional price of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPrice {
    /// Pricing region: ISO 3166 alpha-2 country, or `default`.
    pub region: String,
    /// ISO 4217 currency, lowercase (`jpy`, `usd`).
    pub currency: String,
    /// Amount in the currency's minor unit (zero-decimal currencies: whole units).
    pub amount_minor: u64,
    /// Period.
    pub interval: BillingInterval,
    /// Provider price ID (`price_...`); never shown to learners.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub provider_price_id: Option<String>,
}

/// What a plan allows. `None` limits mean unlimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entitlements {
    /// Scored read-speech attempts per day.
    pub daily_attempts: Option<u32>,
    /// Free-speech audio per day, seconds.
    pub daily_free_speech_s: Option<u32>,
    /// Learner conversation turns per day.
    pub daily_conversation_turns: Option<u32>,
    /// LLM coach text (templates are always available).
    pub llm_coach: bool,
    /// Weekly report.
    pub weekly_report: bool,
}

impl Entitlements {
    /// The free tier (numbers are a product decision; these are placeholders).
    pub const FREE: Entitlements = Entitlements {
        daily_attempts: Some(30),
        daily_free_speech_s: Some(180),
        daily_conversation_turns: Some(10),
        llm_coach: true,
        weekly_report: true,
    };
    /// The paid tier.
    pub const PLUS: Entitlements = Entitlements {
        daily_attempts: None,
        daily_free_speech_s: Some(3_600),
        daily_conversation_turns: Some(200),
        llm_coach: true,
        weekly_report: true,
    };

    /// The limit for one usage kind.
    pub const fn limit(&self, kind: UsageKind) -> Option<u32> {
        match kind {
            UsageKind::Attempts => self.daily_attempts,
            UsageKind::FreeSpeechSeconds => self.daily_free_speech_s,
            UsageKind::ConversationTurns => self.daily_conversation_turns,
        }
    }

    /// True if `used + amount` stays within the limit.
    pub fn allows(&self, kind: UsageKind, used: u32, amount: u32) -> bool {
        self.limit(kind)
            .is_none_or(|limit| used.saturating_add(amount) <= limit)
    }
}

/// A plan with its entitlements and prices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// ID.
    pub id: PlanId,
    /// Display name.
    pub name: String,
    /// Entitlements.
    pub entitlements: Entitlements,
    /// Prices (empty for `free`).
    pub prices: Vec<PlanPrice>,
}

/// Subscription state, mirrored from provider webhooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    /// Checkout started, first payment not confirmed.
    Incomplete,
    /// In a trial.
    Trialing,
    /// Paid and current.
    Active,
    /// A renewal payment failed; access continues during the dunning window.
    PastDue,
    /// Ended (immediately or at period end).
    Canceled,
    /// Dunning exhausted; access reverts to free.
    Unpaid,
}

impl SubscriptionStatus {
    /// Whether the paid entitlements apply.
    pub const fn grants_paid_access(self) -> bool {
        matches!(
            self,
            SubscriptionStatus::Trialing | SubscriptionStatus::Active | SubscriptionStatus::PastDue
        )
    }
}

/// A learner's subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    /// Plan.
    pub plan_id: PlanId,
    /// Status.
    pub status: SubscriptionStatus,
    /// Period.
    pub interval: BillingInterval,
    /// End of the current period.
    #[serde(with = "time::serde::rfc3339")]
    pub current_period_end: OffsetDateTime,
    /// True if it ends at `current_period_end`.
    pub cancel_at_period_end: bool,
}

/// What a usage counter counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageKind {
    /// Read-speech attempts.
    Attempts,
    /// Free-speech seconds.
    FreeSpeechSeconds,
    /// Conversation learner turns.
    ConversationTurns,
}

/// Today's usage of one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageCounter {
    /// Kind.
    pub kind: UsageKind,
    /// Used today.
    pub used: u32,
    /// Limit (`None` = unlimited).
    pub limit: Option<u32>,
    /// When the counter resets (learner's midnight, UTC if unknown).
    #[serde(with = "time::serde::rfc3339")]
    pub resets_at: OffsetDateTime,
}

/// Effective plan, subscription and usage (`GET /v1/billing/entitlements`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitlementState {
    /// Effective plan (free unless the subscription grants paid access).
    pub plan_id: PlanId,
    /// Effective entitlements.
    pub entitlements: Entitlements,
    /// Subscription, if the learner ever had one.
    pub subscription: Option<Subscription>,
    /// Usage counters, one per kind.
    pub usage: Vec<UsageCounter>,
}
