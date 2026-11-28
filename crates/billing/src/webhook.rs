//! Stripe webhook signature verification.

use crate::BillingError;
use hmac::{Hmac, Mac};
use sha2::Sha256;

/// Verify a `Stripe-Signature` header (`t=<unix>,v1=<hex>[,v1=<hex>...]`) over
/// `payload` with the endpoint secret. `now` is unix seconds. Rejects missing or
/// malformed headers, timestamps further than `tolerance_s` from `now` (replay),
/// and signature mismatches (constant-time comparison).
pub fn verify_webhook(
    payload: &[u8],
    header: &str,
    secret: &str,
    now: i64,
    tolerance_s: i64,
) -> Result<(), BillingError> {
    let bad = |m: &str| BillingError::BadSignature(m.to_string());
    let mut timestamp: Option<i64> = None;
    let mut candidates: Vec<Vec<u8>> = Vec::new();
    for part in header.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else {
            continue;
        };
        match k {
            "t" => timestamp = v.parse().ok(),
            "v1" => {
                if let Ok(b) = hex::decode(v) {
                    candidates.push(b);
                }
            }
            _ => {}
        }
    }
    let t = timestamp.ok_or_else(|| bad("missing timestamp"))?;
    if candidates.is_empty() {
        return Err(bad("missing v1 signature"));
    }
    if (now - t).abs() > tolerance_s {
        return Err(bad("timestamp outside tolerance"));
    }
    if secret.is_empty() {
        return Err(BillingError::NotConfigured("webhook secret empty".into()));
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| BillingError::NotConfigured("bad webhook secret".into()))?;
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(payload);
    let expected = mac.finalize().into_bytes();
    // `verify_slice` is constant-time; recompute per candidate because it consumes the MAC.
    for cand in &candidates {
        let mut m = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
            .map_err(|_| BillingError::NotConfigured("bad webhook secret".into()))?;
        m.update(t.to_string().as_bytes());
        m.update(b".");
        m.update(payload);
        if cand.len() == expected.len() && m.verify_slice(cand).is_ok() {
            return Ok(());
        }
    }
    Err(bad("no matching signature"))
}

/// Build a valid `Stripe-Signature` header (tests and fixtures).
pub fn sign_webhook(payload: &[u8], secret: &str, timestamp: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("hmac accepts any key");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(payload);
    format!(
        "t={timestamp},v1={}",
        hex::encode(mac.finalize().into_bytes())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "whsec_test";

    #[test]
    fn accepts_valid_and_rejects_tamper_replay_and_garbage() {
        let body = br#"{"id":"evt_1"}"#;
        let h = sign_webhook(body, S, 1_000);
        assert!(verify_webhook(body, &h, S, 1_100, 300).is_ok());
        assert!(verify_webhook(body, &h, S, 1_000 - 299, 300).is_ok());
        assert!(verify_webhook(b"{}", &h, S, 1_100, 300).is_err());
        assert!(verify_webhook(body, &h, "whsec_other", 1_100, 300).is_err());
        assert!(verify_webhook(body, &h, S, 1_301, 300).is_err(), "too old");
        assert!(
            verify_webhook(body, &h, S, 600, 300).is_err(),
            "from the future"
        );
        assert!(verify_webhook(body, "", S, 1_100, 300).is_err());
        assert!(verify_webhook(body, "t=1000", S, 1_100, 300).is_err());
        assert!(verify_webhook(body, "t=x,v1=zz", S, 1_100, 300).is_err());
        assert!(verify_webhook(body, &h, "", 1_100, 300).is_err());
    }

    #[test]
    fn any_matching_v1_among_several_passes() {
        let body = b"x";
        let good = sign_webhook(body, S, 50);
        let h = format!("{good},v1=deadbeef");
        assert!(verify_webhook(body, &h, S, 50, 300).is_ok());
        let h = format!("v1=deadbeef,{good}");
        assert!(verify_webhook(body, &h, S, 50, 300).is_ok());
    }
}
