//! Configuration from environment variables (names from `.env.example`, plus
//! the new ones listed in the PR change requests).

use std::time::Duration;

use clearspeak_core::oidc::OidcConfig;

/// Gateway settings.
#[derive(Debug, Clone)]
pub struct GatewayConfig {
    /// `DATABASE_URL`.
    pub database_url: String,
    /// `API_BIND_ADDR` (default `127.0.0.1:8080`).
    pub bind_addr: String,
    /// `API_PUBLIC_BASE_URL`: how browsers reach this gateway (dev blob URLs).
    pub public_base_url: String,
    /// `WEB_BASE_URL`: the web app origin, for OAuth redirects (default `http://localhost:5173`).
    pub web_base_url: String,
    /// `CORS_ALLOWED_ORIGINS` (comma separated): origins allowed for CORS and WebSocket upgrades.
    pub allowed_origins: Vec<String>,
    /// `COOKIE_SECURE` (default true). Browsers accept Secure cookies on http://localhost.
    pub cookie_secure: bool,
    /// `SCORING_GRPC_ADDR` (default `127.0.0.1:50051`).
    pub scoring_addr: String,
    /// `SCORING_TIMEOUT_MS` (default 1500, the hard limit).
    pub scoring_timeout: Duration,
    /// Configured OIDC providers (`OAUTH_GOOGLE_*`).
    pub oidc: Vec<OidcConfig>,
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
        let public_base_url =
            var("API_PUBLIC_BASE_URL").unwrap_or_else(|| format!("http://{bind_addr}"));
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
        let cookie_secure = var("COOKIE_SECURE").is_none_or(|v| v != "false" && v != "0");
        let scoring_addr = var("SCORING_GRPC_ADDR").unwrap_or_else(|| "127.0.0.1:50051".to_owned());
        let scoring_timeout = Duration::from_millis(
            var("SCORING_TIMEOUT_MS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1500u64)
                .clamp(100, 1500),
        );
        let mut oidc = Vec::new();
        // Generic: add `apple` here once its client-secret JWT is implemented.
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
            });
        }
        Ok(GatewayConfig {
            database_url,
            bind_addr,
            public_base_url,
            web_base_url,
            allowed_origins,
            cookie_secure,
            scoring_addr,
            scoring_timeout,
            oidc,
        })
    }

    /// Settings for tests: no OIDC, insecure cookies off, local origins.
    pub fn for_tests(database_url: &str) -> Self {
        GatewayConfig {
            database_url: database_url.to_owned(),
            bind_addr: "127.0.0.1:0".to_owned(),
            public_base_url: "http://127.0.0.1:8080".to_owned(),
            web_base_url: "http://localhost:5173".to_owned(),
            allowed_origins: vec!["http://localhost:5173".to_owned()],
            cookie_secure: true,
            scoring_addr: "127.0.0.1:50051".to_owned(),
            scoring_timeout: Duration::from_millis(1500),
            oidc: Vec::new(),
        }
    }
}
