//! Plans, entitlements and usage limits (P3-BE-1 wiring): a thin layer over
//! `clearspeak_billing::BillingService` that maps its errors to the API codes.
//!
//! Usage is consumed once per accepted unit: one read attempt, one conversation turn,
//! and for free speech one second when a stream or upload is accepted (the gate) plus
//! the rest of the measured duration when it is scored.

use clearspeak_billing::{BillingError, QuotaError};
use clearspeak_domain::{
    BillingInterval, EntitlementState, Entitlements, Plan, PlanId, Subscription, UsageKind,
};
use clearspeak_events::{Event, SubscriptionUpdated};
use clearspeak_store::repo;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode, QuotaDetail};

fn quota_error(e: QuotaError) -> CoreError {
    match e {
        QuotaError::QuotaExceeded {
            kind,
            used,
            limit,
            resets_at,
        } => {
            let what = match kind {
                UsageKind::Attempts => "today's practice attempts",
                UsageKind::FreeSpeechSeconds => "today's free-speech time",
                UsageKind::ConversationTurns => "today's conversation turns",
            };
            let at = resets_at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default();
            CoreError {
                quota: Some(QuotaDetail {
                    kind: clearspeak_billing::repo::kind_str(kind).to_owned(),
                    used,
                    limit,
                    resets_at,
                }),
                ..CoreError::with_detail(
                    ErrorCode::QuotaExceeded,
                    format!("You have used {what}. They reset at {at}."),
                )
            }
        }
        QuotaError::PlanRequired { .. } => {
            CoreError::with_detail(ErrorCode::PlanRequired, "This feature is not in your plan.")
        }
        QuotaError::Billing(e) => CoreError::internal(e),
    }
}

fn billing_error(e: BillingError) -> CoreError {
    match e {
        BillingError::NoCustomer => {
            CoreError::with_detail(ErrorCode::NotFound, "You have no subscription to manage.")
        }
        BillingError::UnknownPlan(_) => CoreError::field(
            "/region",
            "invalid_value",
            "No price for this plan and region.",
        ),
        BillingError::NotConfigured(_) => {
            CoreError::with_detail(ErrorCode::Forbidden, "Billing is not available.")
        }
        e => CoreError::internal(e),
    }
}

impl Core {
    pub(crate) async fn user_tz(&self, user_id: Uuid) -> CoreResult<Option<String>> {
        Ok(repo::users::get_profile(&self.pool, user_id)
            .await?
            .and_then(|p| p.time_zone))
    }

    /// Consume `amount` of today's `kind`, or `402 quota_exceeded` / `plan_required`.
    pub async fn consume_usage(
        &self,
        user_id: Uuid,
        kind: UsageKind,
        amount: u32,
    ) -> CoreResult<()> {
        let tz = self.user_tz(user_id).await?;
        self.billing
            .check_and_consume(
                user_id,
                tz.as_deref(),
                kind,
                amount,
                OffsetDateTime::now_utc(),
            )
            .await
            .map(|_| ())
            .map_err(quota_error)
    }

    /// Give back one charged unit that never reached scoring. Failures are logged,
    /// never raised: the learner's answer to their own failure must not fail again.
    pub(crate) async fn refund_usage(&self, user_id: Uuid, kind: UsageKind, amount: u32) {
        let tz = match self.user_tz(user_id).await {
            Ok(tz) => tz,
            Err(e) => {
                tracing::warn!(%user_id, error = %e, "usage refund skipped");
                return;
            }
        };
        if let Err(e) = self
            .billing
            .refund(
                user_id,
                tz.as_deref(),
                kind,
                amount,
                OffsetDateTime::now_utc(),
            )
            .await
        {
            tracing::warn!(%user_id, ?kind, error = %e.code(), "usage refund failed");
        }
    }

    /// Record usage that already happened (free-speech seconds after scoring). Over the
    /// limit is logged, never an error: the answer was accepted at the gate.
    pub(crate) async fn record_usage(&self, user_id: Uuid, kind: UsageKind, amount: u32) {
        if amount == 0 {
            return;
        }
        if let Err(e) = self.consume_usage(user_id, kind, amount).await {
            tracing::info!(%user_id, ?kind, amount, code = %e.code, "usage over the daily limit after the gate");
        }
    }

    /// Remaining units of `kind` today (`None` = unlimited).
    pub async fn remaining_usage(&self, user_id: Uuid, kind: UsageKind) -> CoreResult<Option<u32>> {
        let st = self.entitlements(user_id).await?;
        Ok(st
            .usage
            .iter()
            .find(|u| u.kind == kind)
            .and_then(|u| u.limit.map(|l| l.saturating_sub(u.used))))
    }

    /// Effective plan and entitlements.
    pub async fn plan_of(
        &self,
        user_id: Uuid,
    ) -> CoreResult<(PlanId, Entitlements, Option<Subscription>)> {
        let st = self.entitlements(user_id).await?;
        Ok((st.plan_id, st.entitlements, st.subscription))
    }

    /// `GET /v1/billing/entitlements`.
    pub async fn entitlements(&self, user_id: Uuid) -> CoreResult<EntitlementState> {
        let tz = self.user_tz(user_id).await?;
        self.billing
            .entitlement_state(user_id, tz.as_deref(), OffsetDateTime::now_utc())
            .await
            .map_err(billing_error)
    }

    /// `GET /v1/plans`: prices for `region`, falling back to `default`.
    pub fn plans(&self, region: Option<&str>) -> CoreResult<Vec<Plan>> {
        if let Some(r) = region
            && !(r == "default" || (r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase())))
        {
            return Err(CoreError::with_detail(
                ErrorCode::BadRequest,
                "region must be an ISO 3166 alpha-2 code or default.",
            ));
        }
        let region = region.unwrap_or("default");
        Ok(self
            .billing
            .plans()
            .iter()
            .cloned()
            .map(|mut p| {
                let local: Vec<_> = p
                    .prices
                    .iter()
                    .filter(|x| x.region == region)
                    .cloned()
                    .collect();
                p.prices = if local.is_empty() {
                    p.prices
                        .into_iter()
                        .filter(|x| x.region == "default")
                        .collect()
                } else {
                    local
                };
                p
            })
            .collect())
    }

    /// Whether a payment provider is configured (`PublicConfig.billing`).
    pub fn billing_configured(&self) -> bool {
        self.p3.billing_configured
    }

    /// `POST /v1/billing/checkout`. `return_base` is an allowed web origin (the gateway
    /// checks it); the provider redirects back under it.
    pub async fn checkout(
        &self,
        user_id: Uuid,
        interval: BillingInterval,
        region: Option<&str>,
        return_base: &str,
    ) -> CoreResult<String> {
        let (plan, _, _) = self.plan_of(user_id).await?;
        if plan != PlanId::Free {
            return Err(CoreError::with_detail(
                ErrorCode::InvalidState,
                "You already have a subscription; use the billing portal.",
            ));
        }
        let region = match region {
            Some(r) => r.to_owned(),
            None => repo::users::find_by_id(&self.pool, user_id)
                .await?
                .and_then(|u| u.country_code)
                .unwrap_or_else(|| "default".to_owned()),
        };
        let base = return_base.trim_end_matches('/');
        let s = self
            .billing
            .create_checkout(
                user_id,
                PlanId::Plus,
                interval,
                &region,
                &format!("{base}/pricing?checkout=success"),
                &format!("{base}/pricing?checkout=cancel"),
            )
            .await
            .map_err(billing_error)?;
        Ok(s.url)
    }

    /// `POST /v1/billing/portal`.
    pub async fn billing_portal(&self, user_id: Uuid, return_base: &str) -> CoreResult<String> {
        let base = return_base.trim_end_matches('/');
        self.billing
            .create_portal(user_id, &format!("{base}/account/billing"))
            .await
            .map_err(billing_error)
    }

    /// After a webhook changed a subscription: publish `subscription.updated`.
    pub async fn subscription_changed(
        &self,
        user_id: Uuid,
        event_id: &str,
        plan_id: PlanId,
        status: clearspeak_domain::SubscriptionStatus,
    ) {
        self.publish(Event::SubscriptionUpdated(SubscriptionUpdated {
            user_id,
            plan_id,
            status,
            provider_event_id: event_id.to_owned(),
            ts: OffsetDateTime::now_utc(),
        }))
        .await;
    }
}
