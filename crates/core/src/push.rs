//! Push delivery for review reminders (Phase 4, interface 3).
//!
//! [`PushSender`] is the port. Web Push is implemented here ([`WebPush`]: RFC 8291 message
//! encryption with `aes128gcm` content coding, RFC 8292 VAPID, own code over `aws-lc-rs`);
//! APNs and FCM are ports whose real senders need Apple and Google accounts, so the defaults
//! are [`UnconfiguredPush`] and the recording [`FakePush`].

use std::sync::Mutex;
use std::time::Duration;

use aws_lc_rs::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey};
use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
use aws_lc_rs::hkdf::{self, HKDF_SHA256};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde::Serialize;
use time::OffsetDateTime;

use crate::error::{CoreError, CoreResult};
use crate::security::{b64url, b64url_decode, random_bytes};

/// A notification to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushMessage {
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// In-app path to open on tap.
    pub url: String,
    /// Collapse key: a newer notification with the same tag replaces the older.
    pub tag: String,
    /// Number of skills due.
    pub due_count: u32,
}

/// Where to deliver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushTarget {
    /// A browser push subscription.
    Web {
        /// Push-service endpoint URL.
        endpoint: String,
        /// Subscription public key (`p256dh`, base64url, 65 bytes decoded).
        p256dh: String,
        /// Authentication secret (`auth`, base64url, 16 bytes decoded).
        auth: String,
    },
    /// An APNs device token.
    Ios {
        /// Token.
        token: String,
    },
    /// An FCM registration token.
    Android {
        /// Token.
        token: String,
    },
}

/// Why a send failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PushError {
    /// The subscription or token no longer exists: delete the device.
    #[error("subscription gone")]
    Gone,
    /// The push service refused the message (credentials, size, ...).
    #[error("push rejected: {0}")]
    Rejected(String),
    /// Network failure or push-service outage; may work later.
    #[error("push transport: {0}")]
    Transport(String),
    /// No sender is configured for this platform.
    #[error("push sender not configured")]
    NotConfigured,
}

/// One delivery channel.
#[async_trait::async_trait]
pub trait PushSender: Send + Sync + 'static {
    /// Deliver one message.
    async fn send(&self, target: &PushTarget, msg: &PushMessage) -> Result<(), PushError>;
}

/// Senders per platform.
#[derive(Clone)]
pub struct PushHub {
    /// Web Push.
    pub web: std::sync::Arc<dyn PushSender>,
    /// APNs (port).
    pub apns: std::sync::Arc<dyn PushSender>,
    /// FCM (port).
    pub fcm: std::sync::Arc<dyn PushSender>,
}

impl PushHub {
    /// Nothing configured: every send answers [`PushError::NotConfigured`].
    pub fn unconfigured() -> Self {
        let u: std::sync::Arc<dyn PushSender> = std::sync::Arc::new(UnconfiguredPush);
        PushHub {
            web: u.clone(),
            apns: u.clone(),
            fcm: u,
        }
    }

    /// Every platform delivers to one recording fake.
    pub fn fake(f: std::sync::Arc<FakePush>) -> Self {
        PushHub {
            web: f.clone(),
            apns: f.clone(),
            fcm: f,
        }
    }

    pub(crate) fn for_target(&self, t: &PushTarget) -> &dyn PushSender {
        match t {
            PushTarget::Web { .. } => self.web.as_ref(),
            PushTarget::Ios { .. } => self.apns.as_ref(),
            PushTarget::Android { .. } => self.fcm.as_ref(),
        }
    }
}

/// A sender that is not set up.
#[derive(Debug, Default)]
pub struct UnconfiguredPush;

#[async_trait::async_trait]
impl PushSender for UnconfiguredPush {
    async fn send(&self, _: &PushTarget, _: &PushMessage) -> Result<(), PushError> {
        Err(PushError::NotConfigured)
    }
}

/// A recording sender for tests and local dev; can be told to fail.
#[derive(Debug, Default)]
pub struct FakePush {
    sent: Mutex<Vec<(PushTarget, PushMessage)>>,
    fail_with: Mutex<Option<PushError>>,
}

impl FakePush {
    /// Every message delivered so far.
    pub fn sent(&self) -> Vec<(PushTarget, PushMessage)> {
        self.sent.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Make later sends fail with `e` (`None` = succeed again).
    pub fn fail_with(&self, e: Option<PushError>) {
        if let Ok(mut f) = self.fail_with.lock() {
            *f = e;
        }
    }
}

#[async_trait::async_trait]
impl PushSender for FakePush {
    async fn send(&self, t: &PushTarget, m: &PushMessage) -> Result<(), PushError> {
        if let Some(e) = self.fail_with.lock().ok().and_then(|f| f.clone()) {
            return Err(e);
        }
        if let Ok(mut s) = self.sent.lock() {
            s.push((t.clone(), m.clone()));
        }
        Ok(())
    }
}

/// Which Web Push endpoints may be registered and called (SSRF guard: the server POSTs to
/// whatever URL a client registers, so only known push services are accepted).
#[derive(Debug, Clone)]
pub struct PushPolicy {
    /// Host suffixes (`push.apple.com` matches `web.push.apple.com`).
    pub allowed_host_suffixes: Vec<String>,
    /// Also allow `http(s)://localhost|127.0.0.1` (local dev and tests with a fake push service).
    pub allow_local: bool,
}

impl Default for PushPolicy {
    fn default() -> Self {
        PushPolicy {
            allowed_host_suffixes: [
                "googleapis.com",
                "push.services.mozilla.com",
                "push.apple.com",
                "notify.windows.com",
            ]
            .map(str::to_owned)
            .to_vec(),
            allow_local: false,
        }
    }
}

impl PushPolicy {
    /// Parse and check an endpoint URL.
    pub fn check_endpoint(&self, endpoint: &str) -> Result<url::Url, &'static str> {
        if endpoint.len() > 2048 {
            return Err("Endpoint is too long.");
        }
        let u = url::Url::parse(endpoint).map_err(|_| "Endpoint is not a URL.")?;
        if !u.username().is_empty() || u.password().is_some() {
            return Err("Endpoint must not carry credentials.");
        }
        let host = u
            .host_str()
            .ok_or("Endpoint has no host.")?
            .to_ascii_lowercase();
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
        if local {
            return if self.allow_local && matches!(u.scheme(), "http" | "https") {
                Ok(u)
            } else {
                Err("Endpoint host is not a known push service.")
            };
        }
        if u.scheme() != "https" {
            return Err("Endpoint must use https.");
        }
        if self
            .allowed_host_suffixes
            .iter()
            .any(|s| host == *s || host.ends_with(&format!(".{s}")))
        {
            Ok(u)
        } else {
            Err("Endpoint host is not a known push service.")
        }
    }
}

// --- RFC 8291 / 8188 message encryption ------------------------------------------------------

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8], out: &mut [u8]) -> Result<(), PushError> {
    let prk = hkdf::Salt::new(HKDF_SHA256, salt).extract(ikm);
    prk.expand(&[info], Len(out.len()))
        .and_then(|okm| okm.fill(out))
        .map_err(|_| PushError::Rejected("hkdf failed".into()))
}

/// Largest plaintext that fits one 4096-byte record with the 86-byte header and 16-byte tag.
pub const MAX_PLAINTEXT: usize = 4096 - 86 - 16 - 1;

fn bad_sub(what: &str) -> PushError {
    PushError::Rejected(format!("bad subscription {what}"))
}

/// Encrypt `plaintext` for a subscription (`aes128gcm`, one record). `as_private` and `salt`
/// are the application-server ephemeral key and the 16-byte salt; use [`encrypt`] outside tests.
pub fn encrypt_with(
    plaintext: &[u8],
    ua_public: &[u8],
    auth_secret: &[u8],
    as_private: &PrivateKey,
    salt: &[u8; 16],
) -> Result<Vec<u8>, PushError> {
    if plaintext.len() > MAX_PLAINTEXT {
        return Err(PushError::Rejected("payload too large".into()));
    }
    if ua_public.len() != 65 || ua_public[0] != 4 {
        return Err(bad_sub("p256dh"));
    }
    if auth_secret.len() != 16 {
        return Err(bad_sub("auth"));
    }
    let as_public = as_private
        .compute_public_key()
        .map_err(|_| PushError::Rejected("public key".into()))?;
    let as_public = as_public.as_ref();
    let ecdh: Vec<u8> = agreement::agree(
        as_private,
        UnparsedPublicKey::new(&ECDH_P256, ua_public),
        PushError::Rejected("ecdh failed".into()),
        |s| Ok(s.to_vec()),
    )?;
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(as_public);
    let mut ikm = [0u8; 32];
    hkdf_sha256(auth_secret, &ecdh, &key_info, &mut ikm)?;
    let mut cek = [0u8; 16];
    let mut nonce = [0u8; 12];
    hkdf_sha256(salt, &ikm, b"Content-Encoding: aes128gcm\0", &mut cek)?;
    hkdf_sha256(salt, &ikm, b"Content-Encoding: nonce\0", &mut nonce)?;
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_128_GCM, &cek).map_err(|_| PushError::Rejected("cek".into()))?,
    );
    let mut buf = plaintext.to_vec();
    buf.push(2); // last-record delimiter, no padding
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf)
        .map_err(|_| PushError::Rejected("seal".into()))?;
    let mut body = Vec::with_capacity(86 + buf.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(65);
    body.extend_from_slice(as_public);
    body.extend_from_slice(&buf);
    Ok(body)
}

/// Encrypt with a fresh ephemeral key and random salt.
pub fn encrypt(
    plaintext: &[u8],
    ua_public: &[u8],
    auth_secret: &[u8],
) -> Result<Vec<u8>, PushError> {
    let secret = random_bytes(32).map_err(|_| PushError::Rejected("rng".into()))?;
    // A random 32-byte string is a valid P-256 scalar except with negligible probability.
    let as_private = PrivateKey::from_private_key(&ECDH_P256, &secret)
        .map_err(|_| PushError::Rejected("ephemeral key".into()))?;
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&random_bytes(16).map_err(|_| PushError::Rejected("rng".into()))?);
    encrypt_with(plaintext, ua_public, auth_secret, &as_private, &salt)
}

/// The user-agent side of [`encrypt`] (RFC 8291 section 4): used by tests and the fake push
/// service to read what the application server sent.
pub fn decrypt(
    body: &[u8],
    ua_private: &PrivateKey,
    auth_secret: &[u8],
) -> Result<Vec<u8>, PushError> {
    let ua_public = ua_private
        .compute_public_key()
        .map_err(|_| PushError::Rejected("ua public".into()))?;
    let ua_public = ua_public.as_ref();
    if body.len() < 86 + 17 {
        return Err(PushError::Rejected("short body".into()));
    }
    let (salt, rest) = body.split_at(16);
    let idlen = usize::from(rest[4]);
    if idlen != 65 || rest.len() < 5 + idlen + 17 {
        return Err(PushError::Rejected("bad header".into()));
    }
    let as_public = &rest[5..5 + idlen];
    let ciphertext = &rest[5 + idlen..];
    let ecdh: Vec<u8> = agreement::agree(
        ua_private,
        UnparsedPublicKey::new(&ECDH_P256, as_public),
        PushError::Rejected("ecdh failed".into()),
        |s| Ok(s.to_vec()),
    )?;
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(as_public);
    let mut ikm = [0u8; 32];
    hkdf_sha256(auth_secret, &ecdh, &key_info, &mut ikm)?;
    let mut cek = [0u8; 16];
    let mut nonce = [0u8; 12];
    hkdf_sha256(salt, &ikm, b"Content-Encoding: aes128gcm\0", &mut cek)?;
    hkdf_sha256(salt, &ikm, b"Content-Encoding: nonce\0", &mut nonce)?;
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_128_GCM, &cek).map_err(|_| PushError::Rejected("cek".into()))?,
    );
    let mut buf = ciphertext.to_vec();
    let plain = key
        .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf)
        .map_err(|_| PushError::Rejected("open".into()))?;
    let end = plain
        .iter()
        .rposition(|b| *b != 0)
        .ok_or_else(|| PushError::Rejected("empty record".into()))?;
    if plain[end] != 2 {
        return Err(PushError::Rejected("bad delimiter".into()));
    }
    Ok(plain[..end].to_vec())
}

// --- RFC 8292 VAPID --------------------------------------------------------------------------

/// A VAPID key pair as it appears in the environment: both base64url, no padding.
#[derive(Debug, Clone)]
pub struct VapidKeys {
    /// `WEB_PUSH_VAPID_PUBLIC_KEY`: the 65-byte uncompressed P-256 point.
    pub public: String,
    /// `WEB_PUSH_VAPID_PRIVATE_KEY`: the 32-byte scalar.
    pub private: String,
}

/// Generate a fresh VAPID key pair (`api-gateway vapid-keygen`).
pub fn generate_vapid_keys() -> CoreResult<VapidKeys> {
    let private = PrivateKey::generate(&ECDH_P256).map_err(CoreError::internal)?;
    let scalar: EcPrivateKeyBin<'_> = private.as_be_bytes().map_err(CoreError::internal)?;
    let public = private.compute_public_key().map_err(CoreError::internal)?;
    Ok(VapidKeys {
        public: b64url(public.as_ref()),
        private: b64url(scalar.as_ref()),
    })
}

/// Sign a compact ES256 JWS over `header` and `claims` (both JSON).
pub fn es256_jws(header: &str, claims: &str, key: &EcdsaKeyPair) -> CoreResult<String> {
    let signing_input = format!(
        "{}.{}",
        b64url(header.as_bytes()),
        b64url(claims.as_bytes())
    );
    let sig = key
        .sign(&SystemRandom::new(), signing_input.as_bytes())
        .map_err(CoreError::internal)?;
    Ok(format!("{signing_input}.{}", b64url(sig.as_ref())))
}

/// Web Push settings.
#[derive(Debug, Clone)]
pub struct WebPushConfig {
    /// The VAPID key pair.
    pub keys: VapidKeys,
    /// `WEB_PUSH_VAPID_SUBJECT`: a `mailto:` or `https:` contact for the push service.
    pub subject: String,
    /// Which endpoints may be called.
    pub policy: PushPolicy,
}

/// The Web Push sender.
pub struct WebPush {
    key: EcdsaKeyPair,
    public: String,
    subject: String,
    policy: PushPolicy,
    http: reqwest::Client,
}

impl WebPush {
    /// Build a sender; fails on malformed keys.
    pub fn new(cfg: WebPushConfig) -> CoreResult<Self> {
        let private = b64url_decode(cfg.keys.private.trim())
            .ok_or_else(|| CoreError::internal("WEB_PUSH_VAPID_PRIVATE_KEY is not base64url"))?;
        let public = b64url_decode(cfg.keys.public.trim())
            .ok_or_else(|| CoreError::internal("WEB_PUSH_VAPID_PUBLIC_KEY is not base64url"))?;
        let key = EcdsaKeyPair::from_private_key_and_public_key(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &private,
            &public,
        )
        .map_err(|e| CoreError::internal(format!("VAPID keys: {e}")))?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(CoreError::internal)?;
        Ok(WebPush {
            public: b64url(key.public_key().as_ref()),
            key,
            subject: cfg.subject,
            policy: cfg.policy,
            http,
        })
    }

    /// The public key browsers pass to `pushManager.subscribe({ applicationServerKey })`.
    pub fn public_key(&self) -> &str {
        &self.public
    }

    /// The endpoint policy (shared with device registration).
    pub fn policy(&self) -> &PushPolicy {
        &self.policy
    }

    /// The `Authorization` header value for `endpoint`'s origin, valid 12 hours.
    pub fn authorization(&self, endpoint: &url::Url, now: OffsetDateTime) -> CoreResult<String> {
        let origin = endpoint.origin().ascii_serialization();
        let claims = serde_json::json!({
            "aud": origin,
            "exp": now.unix_timestamp() + 12 * 3600,
            "sub": self.subject,
        });
        let jwt = es256_jws(
            r#"{"typ":"JWT","alg":"ES256"}"#,
            &claims.to_string(),
            &self.key,
        )?;
        Ok(format!("vapid t={jwt}, k={}", self.public))
    }
}

#[async_trait::async_trait]
impl PushSender for WebPush {
    async fn send(&self, target: &PushTarget, msg: &PushMessage) -> Result<(), PushError> {
        let PushTarget::Web {
            endpoint,
            p256dh,
            auth,
        } = target
        else {
            return Err(PushError::NotConfigured);
        };
        let url = self
            .policy
            .check_endpoint(endpoint)
            .map_err(|e| PushError::Rejected(e.to_owned()))?;
        let ua = b64url_decode(p256dh).ok_or_else(|| bad_sub("p256dh"))?;
        let auth = b64url_decode(auth).ok_or_else(|| bad_sub("auth"))?;
        let plain = serde_json::to_vec(msg).map_err(|e| PushError::Rejected(e.to_string()))?;
        let body = encrypt(&plain, &ua, &auth)?;
        let authz = self
            .authorization(&url, OffsetDateTime::now_utc())
            .map_err(|e| PushError::Rejected(e.to_string()))?;
        let res = self
            .http
            .post(url)
            .header("Authorization", authz)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", "43200")
            .header("Urgency", "normal")
            .header("Topic", topic(&msg.tag))
            .body(body)
            .send()
            .await
            .map_err(|e| PushError::Transport(e.without_url().to_string()))?;
        let code = res.status().as_u16();
        match code {
            200..=299 => Ok(()),
            404 | 410 => Err(PushError::Gone),
            400..=499 if code != 429 => Err(PushError::Rejected(format!("push service {code}"))),
            _ => Err(PushError::Transport(format!("push service {code}"))),
        }
    }
}

/// RFC 8030 `Topic`: at most 32 characters of the URL-safe base64 alphabet.
fn topic(tag: &str) -> String {
    tag.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Vec<u8> {
        b64url_decode(&s.split_whitespace().collect::<String>()).expect("b64url")
    }

    // RFC 8291 appendix A.
    const UA_PRIVATE: &str = "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94";
    const UA_PUBLIC: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcx aOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const AS_PRIVATE: &str = "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
    const SALT: &str = "DGv6ra1nlYgDCS1FRnbzlw";
    const HEADER: &str = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z 9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml mlMoZIIgDll6e3vCYLocInmYWAmS6Tlz AC8wEqKK6PBru3jl7A8";
    const CIPHERTEXT: &str =
        "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrd irN6GcG7sFz1y1sqLgVi1VhjVkHsUoEs bI_0LpXMuGvnzQ";
    const PLAINTEXT: &[u8] = b"When I grow up, I want to be a watermelon";

    #[test]
    fn matches_rfc8291_appendix_a() {
        let as_private = PrivateKey::from_private_key(&ECDH_P256, &d(AS_PRIVATE)).unwrap();
        let salt: [u8; 16] = d(SALT).try_into().unwrap();
        let body = encrypt_with(PLAINTEXT, &d(UA_PUBLIC), &d(AUTH), &as_private, &salt).unwrap();
        let mut expected = d(HEADER);
        expected.extend(d(CIPHERTEXT));
        assert_eq!(b64url(&body), b64url(&expected));
    }

    #[test]
    fn decrypts_the_rfc_example_and_round_trips() {
        let ua_private = PrivateKey::from_private_key(&ECDH_P256, &d(UA_PRIVATE)).unwrap();
        let mut rfc = d(HEADER);
        rfc.extend(d(CIPHERTEXT));
        assert_eq!(decrypt(&rfc, &ua_private, &d(AUTH)).unwrap(), PLAINTEXT);
        let body = encrypt(b"hello", &d(UA_PUBLIC), &d(AUTH)).unwrap();
        assert_eq!(decrypt(&body, &ua_private, &d(AUTH)).unwrap(), b"hello");
        // A different auth secret cannot read it.
        assert!(decrypt(&body, &ua_private, &[0u8; 16]).is_err());
    }

    #[test]
    fn rejects_bad_subscriptions_and_oversize_payloads() {
        let ok = d(UA_PUBLIC);
        assert!(encrypt(b"x", &ok[..64], &d(AUTH)).is_err());
        assert!(encrypt(b"x", &ok, &[0u8; 15]).is_err());
        assert!(encrypt(&vec![0u8; MAX_PLAINTEXT + 1], &ok, &d(AUTH)).is_err());
        assert!(encrypt(&vec![0u8; MAX_PLAINTEXT], &ok, &d(AUTH)).is_ok());
    }

    #[test]
    fn vapid_keys_round_trip_and_sign() {
        let keys = generate_vapid_keys().unwrap();
        assert_eq!(b64url_decode(&keys.public).unwrap().len(), 65);
        assert_eq!(b64url_decode(&keys.private).unwrap().len(), 32);
        let wp = WebPush::new(WebPushConfig {
            keys: keys.clone(),
            subject: "mailto:ops@example.com".into(),
            policy: PushPolicy::default(),
        })
        .unwrap();
        assert_eq!(wp.public_key(), keys.public);
        let url = url::Url::parse("https://fcm.googleapis.com/fcm/send/abc").unwrap();
        let h = wp.authorization(&url, OffsetDateTime::now_utc()).unwrap();
        assert!(h.starts_with("vapid t="));
        assert!(h.ends_with(&format!(", k={}", keys.public)));
    }

    #[test]
    fn endpoint_policy_blocks_unknown_hosts() {
        let p = PushPolicy::default();
        assert!(
            p.check_endpoint("https://fcm.googleapis.com/fcm/send/x")
                .is_ok()
        );
        assert!(p.check_endpoint("https://web.push.apple.com/x").is_ok());
        assert!(
            p.check_endpoint("https://updates.push.services.mozilla.com/wpush/v2/x")
                .is_ok()
        );
        assert!(p.check_endpoint("http://fcm.googleapis.com/x").is_err());
        assert!(p.check_endpoint("https://evilgoogleapis.com/x").is_err());
        assert!(p.check_endpoint("https://169.254.169.254/latest").is_err());
        assert!(p.check_endpoint("http://127.0.0.1:9/x").is_err());
        assert!(
            p.check_endpoint("https://user:pw@fcm.googleapis.com/x")
                .is_err()
        );
        let local = PushPolicy {
            allow_local: true,
            ..PushPolicy::default()
        };
        assert!(local.check_endpoint("http://127.0.0.1:9/x").is_ok());
        assert!(local.check_endpoint("http://169.254.169.254/x").is_err());
    }
}
