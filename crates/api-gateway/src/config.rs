//! Configuration from environment variables (names from `.env.example`, plus
//! the new ones listed in the PR change requests).

use std::time::Duration;

use clearspeak_core::oidc::{AppleSecret, OidcConfig};
use clearspeak_core::push::{PushPolicy, VapidKeys};

/// Gateway settings.
#[derive(Debug, Clone)]
pub struct GatewayConfig {
    /// `DATABASE_URL`.
    pub database_url: String,
    /// `API_BIND_ADDR` (default `127.0.0.1:8080`).
    pub bind_addr: String,
    /// `CONTENT_DIR` (default `./content`): feedback templates and L1 profiles for the engine.
    pub content_dir: String,
    /// `S3_BUCKET_AUDIO`: learner recordings. With `S3_ENDPOINT` unset the gateway
    /// falls back to an in-memory store (no presigned uploads possible).
    pub audio_bucket: Option<String>,
    /// `S3_BUCKET_REFERENCE`: reference audio written by clearspeak-seed.
    pub reference_bucket: Option<String>,
    /// `WEB_BASE_URL`: the web app origin, for OAuth redirects (default `http://localhost:5173`).
    pub web_base_url: String,
    /// `CORS_ALLOWED_ORIGINS` (comma separated): origins allowed for CORS and WebSocket upgrades.
    pub allowed_origins: Vec<String>,
    /// `SESSION_COOKIE_SECURE` (default true). Browsers accept Secure cookies on http://localhost.
    pub cookie_secure: bool,
    /// `SCORING_GRPC_ADDR` (default `127.0.0.1:50051`).
    pub scoring_addr: String,
    /// `SCORING_TIMEOUT_MS` (default 1500, the hard limit).
    pub scoring_timeout: Duration,
    /// `SCORING_SHARED_SECRET`: sent as `authorization: Bearer ...` to the scoring service.
    pub scoring_secret: Option<String>,
    /// `RETENTION_SWEEP_SECS` (default 300; 0 disables): how often expired audio is deleted.
    pub retention_sweep: Duration,
    /// Configured OIDC providers (`OAUTH_GOOGLE_*`).
    pub oidc: Vec<OidcConfig>,
    /// Web Push (VAPID) settings; `None` = Web Push is off.
    pub web_push: Option<WebPushEnv>,
    /// `REMINDER_SCAN_SECS` (default 60; 0 disables): how often review reminders are checked.
    pub reminder_scan: Duration,
    /// `TRUSTED_PROXY_CIDRS` (comma-separated, e.g. `172.31.250.0/24`): peers allowed to set
    /// `X-Forwarded-For` / `X-Real-IP`. Empty = forwarding headers are ignored.
    pub trusted_proxies: Vec<crate::auth::Cidr>,
}

/// Web Push settings from the environment.
#[derive(Clone)]
pub struct WebPushEnv {
    /// `WEB_PUSH_VAPID_PUBLIC_KEY` and `WEB_PUSH_VAPID_PRIVATE_KEY` (base64url).
    pub keys: VapidKeys,
    /// `WEB_PUSH_VAPID_SUBJECT` (default `mailto:admin@localhost`): contact for push services.
    pub subject: String,
    /// Which endpoints may be registered. `WEB_PUSH_ALLOW_LOCAL=true` adds localhost.
    pub policy: PushPolicy,
}

impl std::fmt::Debug for WebPushEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebPushEnv")
            .field("public", &self.keys.public)
            .field("private", &"<redacted>")
            .field("subject", &self.subject)
            .finish()
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

impl GatewayConfig {
    /// Read the environment. Fails only when `DATABASE_URL` is missing.
    pub fn from_env() -> anyhow::Result<Self> {
        let database_url =
            var("DATABASE_URL").ok_or_else(|| anyhow::anyhow!("DATABASE_URL is not set"))?;
        let bind_addr = var("API_BIND_ADDR").unwrap_or_else(|| "127.0.0.1:8080".to_owned());
        let web_base_url =
            var("WEB_BASE_URL").unwrap_or_else(|| "http://localhost:5173".to_owned());
        let allowed_origins = var("CORS_ALLOWED_ORIGINS")
            .map(|s| {
                s.split(',')
                    .map(|o| o.trim().trim_end_matches('/').to_owned())
                    .filter(|o| !o.is_empty())
                    .collect()
            })
            .unwrap_or_else(|| vec![web_base_url.trim_end_matches('/').to_owned()]);
        let cookie_secure = var("SESSION_COOKIE_SECURE").is_none_or(|v| v != "false" && v != "0");
        let scoring_addr = var("SCORING_GRPC_ADDR").unwrap_or_else(|| "127.0.0.1:50051".to_owned());
        let scoring_timeout = Duration::from_millis(
            var("SCORING_TIMEOUT_MS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1500u64)
                .clamp(100, 1500),
        );
        let scoring_secret = var("SCORING_SHARED_SECRET");
        let retention_sweep = Duration::from_secs(
            var("RETENTION_SWEEP_SECS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(300u64),
        );
        let mut oidc = Vec::new();
        for (name, default_issuer) in [("google", "https://accounts.google.com")] {
            let up = name.to_ascii_uppercase();
            let (Some(client_id), Some(redirect_url)) = (
                var(&format!("OAUTH_{up}_CLIENT_ID")),
                var(&format!("OAUTH_{up}_REDIRECT_URL")),
            ) else {
                continue;
            };
            oidc.push(OidcConfig {
                provider: name.to_owned(),
                issuer: var(&format!("OAUTH_{up}_ISSUER"))
                    .unwrap_or_else(|| default_issuer.to_owned()),
                client_id,
                client_secret: var(&format!("OAUTH_{up}_CLIENT_SECRET")),
                redirect_url,
                scopes: "openid email profile".to_owned(),
                apple: None,
                form_post: false,
                native_audiences: Vec::new(),
            });
        }
        // Sign in with Apple: the client secret is an ES256 JWT signed with the team's key,
        // so all of these are needed. Without them `apple` stays disabled (404).
        if let (
            Some(client_id),
            Some(redirect_url),
            Some(team_id),
            Some(key_id),
            Some(private_key),
        ) = (
            var("OAUTH_APPLE_CLIENT_ID"),
            var("OAUTH_APPLE_REDIRECT_URL"),
            var("OAUTH_APPLE_TEAM_ID"),
            var("OAUTH_APPLE_KEY_ID"),
            var("OAUTH_APPLE_PRIVATE_KEY"),
        ) {
            oidc.push(OidcConfig {
                provider: "apple".to_owned(),
                issuer: var("OAUTH_APPLE_ISSUER")
                    .unwrap_or_else(|| "https://appleid.apple.com".to_owned()),
                client_id,
                client_secret: None,
                redirect_url,
                scopes: "openid email name".to_owned(),
                apple: Some(AppleSecret {
                    team_id,
                    key_id,
                    private_key,
                }),
                form_post: true,
                native_audiences: var("OAUTH_APPLE_NATIVE_AUDIENCES")
                    .map(|s| {
                        s.split(',')
                            .map(|a| a.trim().to_owned())
                            .filter(|a| !a.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
        let web_push = match (
            var("WEB_PUSH_VAPID_PUBLIC_KEY"),
            var("WEB_PUSH_VAPID_PRIVATE_KEY"),
        ) {
            (Some(public), Some(private)) => {
                let policy = PushPolicy {
                    allow_local: var("WEB_PUSH_ALLOW_LOCAL")
                        .is_some_and(|v| v == "true" || v == "1"),
                    ..PushPolicy::default()
                };
                Some(WebPushEnv {
                    keys: VapidKeys { public, private },
                    subject: var("WEB_PUSH_VAPID_SUBJECT")
                        .unwrap_or_else(|| "mailto:admin@localhost".to_owned()),
                    policy,
                })
            }
            _ => None,
        };
        let reminder_scan = Duration::from_secs(
            var("REMINDER_SCAN_SECS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(60u64),
        );
        Ok(GatewayConfig {
            database_url,
            bind_addr,
            content_dir: var("CONTENT_DIR").unwrap_or_else(|| "content".to_owned()),
            audio_bucket: var("S3_BUCKET_AUDIO"),
            reference_bucket: var("S3_BUCKET_REFERENCE"),
            web_base_url,
            allowed_origins,
            cookie_secure,
            scoring_addr,
            scoring_timeout,
            scoring_secret,
            retention_sweep,
            oidc,
            web_push,
            reminder_scan,
            trusted_proxies: var("TRUSTED_PROXY_CIDRS")
                .map(|v| {
                    v.split(',')
                        .map(|s| s.trim().parse::<crate::auth::Cidr>())
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()
                .map_err(|e| anyhow::anyhow!("TRUSTED_PROXY_CIDRS: {e}"))?
                .unwrap_or_default(),
        })
    }

    /// Settings for tests: no OIDC, insecure cookies off, local origins.
    pub fn for_tests(database_url: &str) -> Self {
        GatewayConfig {
            database_url: database_url.to_owned(),
            bind_addr: "127.0.0.1:0".to_owned(),
            content_dir: "content".to_owned(),
            audio_bucket: None,
            reference_bucket: None,
            web_base_url: "http://localhost:5173".to_owned(),
            allowed_origins: vec!["http://localhost:5173".to_owned()],
            cookie_secure: true,
            scoring_addr: "127.0.0.1:50051".to_owned(),
            scoring_timeout: Duration::from_millis(1500),
            scoring_secret: None,
            retention_sweep: Duration::from_secs(300),
            oidc: Vec::new(),
            web_push: None,
            reminder_scan: Duration::ZERO,
            trusted_proxies: Vec::new(),
        }
    }
}
