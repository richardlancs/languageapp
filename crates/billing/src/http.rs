//! The signature-authenticated webhook endpoint
//! (`POST /v1/billing/webhooks/stripe`). The authenticated billing routes
//! (`/v1/plans`, entitlements, checkout, portal) live in the api-gateway and
//! call [`BillingService`](crate::BillingService).

use crate::{BillingError, BillingService, WebhookOutcome};
use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::post,
};
use std::sync::Arc;
use time::OffsetDateTime;

/// Router with the webhook route only; merge it into the gateway.
pub fn webhook_router(service: Arc<BillingService>) -> Router {
    Router::new()
        .route("/v1/billing/webhooks/stripe", post(stripe_webhook))
        .with_state(service)
}

fn err(status: StatusCode, code: &str) -> axum::response::Response {
    (
        status,
        [("content-type", "application/json")],
        format!(r#"{{"code":"{code}"}}"#),
    )
        .into_response()
}

async fn stripe_webhook(
    State(svc): State<Arc<BillingService>>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    let Some(sig) = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
    else {
        return err(StatusCode::BAD_REQUEST, "bad_signature");
    };
    match svc
        .handle_webhook(&body, sig, OffsetDateTime::now_utc())
        .await
    {
        Ok(WebhookOutcome::Deferred(_)) => err(StatusCode::CONFLICT, "retry_later"),
        Ok(_) => (
            StatusCode::OK,
            [("content-type", "application/json")],
            r#"{"received":true}"#,
        )
            .into_response(),
        Err(BillingError::BadSignature(_)) => err(StatusCode::BAD_REQUEST, "bad_signature"),
        Err(BillingError::BadEvent(_)) => err(StatusCode::BAD_REQUEST, "bad_event"),
        Err(e) => {
            tracing::error!(error = %e, "webhook processing failed");
            err(StatusCode::INTERNAL_SERVER_ERROR, "internal")
        }
    }
}
