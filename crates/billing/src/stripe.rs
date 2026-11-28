//! Stripe REST client (test mode only), form-encoded as Stripe expects.

use crate::{
    BillingError, CheckoutRequest, CheckoutSession, PaymentProvider, ensure_test_key, resolve_price,
};
use clearspeak_domain::{BillingInterval, Plan, PlanId};
use std::time::Duration;

/// Stripe provider. Construction refuses non-test keys.
#[derive(Clone)]
pub struct StripeProvider {
    http: reqwest::Client,
    base: String,
    key: String,
    plans: Vec<Plan>,
}

impl std::fmt::Debug for StripeProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripeProvider")
            .field("base", &self.base)
            .field("key", &"<redacted>")
            .finish()
    }
}

impl StripeProvider {
    /// `base` is `STRIPE_API_BASE` (stripe-mock by default); `plans` is the
    /// catalogue used to resolve prices.
    pub fn new(base: &str, key: &str, plans: Vec<Plan>) -> Result<Self, BillingError> {
        ensure_test_key(key)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| BillingError::Provider(format!("http client: {e}")))?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            key: key.to_string(),
            plans,
        })
    }

    /// Build from `STRIPE_SECRET_KEY` and `STRIPE_API_BASE`.
    pub fn from_env(plans: Vec<Plan>) -> Result<Self, BillingError> {
        let key = std::env::var(crate::ENV_STRIPE_SECRET_KEY)
            .map_err(|_| BillingError::NotConfigured("STRIPE_SECRET_KEY not set".into()))?;
        let base = std::env::var(crate::ENV_STRIPE_API_BASE)
            .unwrap_or_else(|_| crate::DEFAULT_STRIPE_API_BASE.to_string());
        Self::new(&base, &key, plans)
    }

    async fn post(
        &self,
        path: &str,
        form: &[(String, String)],
    ) -> Result<serde_json::Value, BillingError> {
        let encoded = {
            let mut ser = form_urlencoded::Serializer::new(String::new());
            for (k, v) in form {
                ser.append_pair(k, v);
            }
            ser.finish()
        };
        let resp = self
            .http
            .post(format!("{}{path}", self.base))
            .bearer_auth(&self.key)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(encoded)
            .send()
            .await
            .map_err(|e| BillingError::Provider(format!("request failed: {}", e.without_url())))?;
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|_| BillingError::Provider(format!("non-JSON response ({status})")))?;
        if !status.is_success() {
            let msg = body["error"]["message"].as_str().unwrap_or("unknown error");
            return Err(BillingError::Provider(format!("stripe {status}: {msg}")));
        }
        Ok(body)
    }
}

fn interval_str(i: BillingInterval) -> &'static str {
    match i {
        BillingInterval::Month => "month",
        BillingInterval::Year => "year",
    }
}

#[async_trait::async_trait]
impl PaymentProvider for StripeProvider {
    fn name(&self) -> &'static str {
        "stripe"
    }

    async fn create_checkout(
        &self,
        req: &CheckoutRequest,
    ) -> Result<CheckoutSession, BillingError> {
        for u in [&req.success_url, &req.cancel_url] {
            if !(u.starts_with("http://") || u.starts_with("https://")) {
                return Err(BillingError::UnknownPlan(
                    "redirect URL must be http(s)".into(),
                ));
            }
        }
        if req.plan_id == PlanId::Free {
            return Err(BillingError::UnknownPlan(
                "free plan has no checkout".into(),
            ));
        }
        let price = resolve_price(&self.plans, req.plan_id, req.interval, &req.region)?;
        let interval = interval_str(req.interval);
        let p = |k: &str, v: &str| (k.to_string(), v.to_string());
        let mut f = vec![
            p("mode", "subscription"),
            // Only the opaque user ID goes to Stripe: no email, no name.
            p("client_reference_id", &req.user_id.to_string()),
            p("success_url", &req.success_url),
            p("cancel_url", &req.cancel_url),
            p("line_items[0][quantity]", "1"),
            p("metadata[plan_id]", req.plan_id.as_str()),
            p("metadata[interval]", interval),
            p("subscription_data[metadata][plan_id]", req.plan_id.as_str()),
            p("subscription_data[metadata][interval]", interval),
        ];
        match &price.provider_price_id {
            Some(id) => f.push(p("line_items[0][price]", id)),
            None => {
                f.push(p("line_items[0][price_data][currency]", &price.currency));
                f.push(p(
                    "line_items[0][price_data][unit_amount]",
                    &price.amount_minor.to_string(),
                ));
                f.push(p(
                    "line_items[0][price_data][recurring][interval]",
                    interval,
                ));
                f.push(p(
                    "line_items[0][price_data][product_data][name]",
                    "Clearspeak Plus",
                ));
            }
        }
        if let Some(c) = &req.customer_id {
            f.push(p("customer", c));
        }
        let body = self.post("/v1/checkout/sessions", &f).await?;
        let id = body["id"].as_str().filter(|s| s.starts_with("cs_"));
        let url = body["url"].as_str();
        match (id, url) {
            (Some(id), Some(url)) => Ok(CheckoutSession {
                id: id.to_string(),
                url: url.to_string(),
            }),
            _ => Err(BillingError::Provider(
                "checkout session missing id or url".into(),
            )),
        }
    }

    async fn create_portal(
        &self,
        provider_customer_id: &str,
        return_url: &str,
    ) -> Result<String, BillingError> {
        let f = vec![
            ("customer".to_string(), provider_customer_id.to_string()),
            ("return_url".to_string(), return_url.to_string()),
        ];
        let body = self.post("/v1/billing_portal/sessions", &f).await?;
        body["url"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| BillingError::Provider("portal session missing url".into()))
    }
}
