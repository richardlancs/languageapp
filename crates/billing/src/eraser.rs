//! Erase a learner at the payment provider (security review F-07).

/// `clearspeak_dsar::ProviderEraser` over the Stripe API (test mode only, or
/// stripe-mock): cancel every subscription of each customer, then delete the customer.
/// A customer or subscription that is already gone (404) counts as erased.
#[derive(Clone)]
pub struct StripeEraser {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl std::fmt::Debug for StripeEraser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripeEraser")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl StripeEraser {
    /// Refuses anything but a test-mode key (`clearspeak_billing::ensure_test_key`).
    pub fn new(base: &str, key: &str) -> Result<Self, crate::BillingError> {
        crate::ensure_test_key(key)?;
        Ok(StripeEraser {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .map_err(|e| crate::BillingError::Provider(e.to_string()))?,
            base: base.trim_end_matches('/').to_owned(),
            key: key.to_owned(),
        })
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<Option<serde_json::Value>, String> {
        let r = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.key)
            .send()
            .await
            .map_err(|e| format!("stripe unreachable: {e}"))?;
        match r.status().as_u16() {
            404 => Ok(None),
            s if (200..300).contains(&s) => r.json().await.map(Some).map_err(|e| e.to_string()),
            s => Err(format!("stripe answered {s}")),
        }
    }
}

#[async_trait::async_trait]
impl clearspeak_dsar::ProviderEraser for StripeEraser {
    async fn erase(
        &self,
        _user_id: uuid::Uuid,
        provider_customer_ids: &[String],
    ) -> Result<(), clearspeak_dsar::DsarError> {
        let err = clearspeak_dsar::DsarError::Storage;
        for cus in provider_customer_ids {
            if !cus.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err(err("unexpected customer id".into()));
            }
            let subs = self
                .call(
                    reqwest::Method::GET,
                    &format!("/v1/subscriptions?customer={cus}&status=all&limit=100"),
                )
                .await
                .map_err(err)?;
            let ids: Vec<String> = subs
                .as_ref()
                .and_then(|v| v["data"].as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s["id"].as_str().map(str::to_owned))
                        .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                        .collect()
                })
                .unwrap_or_default();
            for sub in ids {
                self.call(reqwest::Method::DELETE, &format!("/v1/subscriptions/{sub}"))
                    .await
                    .map_err(err)?;
            }
            self.call(reqwest::Method::DELETE, &format!("/v1/customers/{cus}"))
                .await
                .map_err(err)?;
        }
        Ok(())
    }
}
