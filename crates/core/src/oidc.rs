//! OIDC authorization-code + PKCE login (Google first; generic so Apple can follow).
//!
//! Flow: `oidc_start` stores `{state hash, PKCE verifier, nonce, return_to}` for
//! ten minutes and returns the provider's authorization URL; the gateway also
//! sets the `state` in a short-lived cookie so the callback is bound to the
//! browser that started it. `oidc_finish` consumes the state (single use),
//! exchanges the code with the verifier, validates the ID token (signature via
//! JWKS, `iss`, `aud`, `exp`, `nonce`), then signs in the linked user, links a
//! verified email to an existing verified account, or creates a new account.
//! Unverified local accounts are never auto-linked (pre-account-takeover guard).

use std::time::{Duration, Instant};

use clearspeak_store::{StoreError, repo};
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use time::OffsetDateTime;
use tokio::sync::{OnceCell, RwLock};

use crate::Core;
use crate::auth::Issued;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::security::{b64url, ct_eq, random_token, sha256};
use crate::validate;

const STATE_TTL: Duration = Duration::from_secs(600);
const JWKS_MAX_AGE: Duration = Duration::from_secs(3600);

/// One provider's settings (from `OAUTH_<NAME>_*` env vars).
#[derive(Debug, Clone)]
pub struct OidcConfig {
    /// Provider name used in URLs and `oauth_identities.provider` (`google`).
    pub provider: String,
    /// Issuer URL; discovery is read from `{issuer}/.well-known/openid-configuration`.
    pub issuer: String,
    /// OAuth client ID.
    pub client_id: String,
    /// OAuth client secret (`client_secret_post`).
    pub client_secret: Option<String>,
    /// Registered redirect URI (the gateway's callback URL).
    pub redirect_url: String,
    /// Space-separated scopes.
    pub scopes: String,
    /// Apple: sign the client secret as an ES256 JWT instead of sending `client_secret`.
    pub apple: Option<AppleSecret>,
    /// Ask the provider to POST the callback (`response_mode=form_post`; Apple requires it
    /// when the `email` scope is requested).
    pub form_post: bool,
    /// Extra token audiences accepted from native sign-in sheets (the iOS bundle ID, whose
    /// identity tokens carry it instead of the web Services ID).
    pub native_audiences: Vec<String>,
}

/// Apple's client-secret signing material (`OAUTH_APPLE_TEAM_ID`, `_KEY_ID`, `_PRIVATE_KEY`).
#[derive(Clone)]
pub struct AppleSecret {
    /// Apple Developer team ID (the JWT `iss`).
    pub team_id: String,
    /// Key ID of the Sign in with Apple key (the JWT `kid`).
    pub key_id: String,
    /// The `.p8` private key: PEM (`BEGIN PRIVATE KEY`, `\n` escapes allowed) or bare base64 PKCS#8.
    pub private_key: String,
}

impl std::fmt::Debug for AppleSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppleSecret")
            .field("team_id", &self.team_id)
            .field("key_id", &self.key_id)
            .field("private_key", &"<redacted>")
            .finish()
    }
}

/// Parse a `.p8` into a signing key.
fn parse_apple_key(pem: &str) -> CoreResult<aws_lc_rs::signature::EcdsaKeyPair> {
    use base64::Engine as _;
    let body: String = pem
        .replace("\\n", "\n")
        .lines()
        .filter(|l| !l.trim_start().starts_with("-----"))
        .flat_map(str::split_whitespace)
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(body.as_bytes())
        .map_err(|_| CoreError::internal("OAUTH_APPLE_PRIVATE_KEY is not valid PEM/base64"))?;
    aws_lc_rs::signature::EcdsaKeyPair::from_pkcs8(
        &aws_lc_rs::signature::ECDSA_P256_SHA256_FIXED_SIGNING,
        &der,
    )
    .map_err(|e| CoreError::internal(format!("OAUTH_APPLE_PRIVATE_KEY: {e}")))
}

#[derive(Debug, Clone, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    id_token: String,
}

#[derive(Debug, Deserialize)]
struct RawClaims {
    sub: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: Option<serde_json::Value>,
    #[serde(default)]
    nonce: Option<String>,
}

/// Validated identity from an ID token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdClaims {
    /// `sub`.
    pub subject: String,
    /// `email`.
    pub email: Option<String>,
    /// `email_verified` (bool, or the string `"true"` as Apple sends it).
    pub email_verified: bool,
}

/// An OIDC relying-party client for one provider.
pub struct OidcClient {
    cfg: OidcConfig,
    http: reqwest::Client,
    discovery: OnceCell<Discovery>,
    jwks: RwLock<Option<(JwkSet, Instant)>>,
    apple_key: Option<aws_lc_rs::signature::EcdsaKeyPair>,
}

fn provider_error(detail: impl std::fmt::Display) -> CoreError {
    tracing::warn!(error = %detail, "oidc provider error");
    CoreError::with_detail(
        ErrorCode::InvalidCredentials,
        "Sign-in with the provider failed. Please try again.",
    )
}

fn check_url(u: &str) -> CoreResult<url::Url> {
    let parsed = url::Url::parse(u).map_err(|e| provider_error(format!("bad url {u}: {e}")))?;
    let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if parsed.scheme() == "https" || (parsed.scheme() == "http" && local) {
        Ok(parsed)
    } else {
        Err(provider_error(format!("insecure url {u}")))
    }
}

impl OidcClient {
    /// Build a client.
    pub fn new(cfg: OidcConfig) -> CoreResult<Self> {
        check_url(&cfg.issuer)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(CoreError::internal)?;
        let apple_key = cfg
            .apple
            .as_ref()
            .map(|a| parse_apple_key(&a.private_key))
            .transpose()?;
        Ok(OidcClient {
            cfg,
            http,
            discovery: OnceCell::new(),
            jwks: RwLock::new(None),
            apple_key,
        })
    }

    /// Provider name.
    pub fn provider(&self) -> &str {
        &self.cfg.provider
    }

    /// The `client_secret` for the token endpoint: Apple's signed JWT (valid 10 minutes, with
    /// the issuer as `aud`, which is `https://appleid.apple.com` for Apple), else the static one.
    fn client_secret(&self) -> CoreResult<Option<String>> {
        let (Some(a), Some(key)) = (&self.cfg.apple, &self.apple_key) else {
            return Ok(self.cfg.client_secret.clone());
        };
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let header = serde_json::json!({ "alg": "ES256", "kid": a.key_id }).to_string();
        let claims = serde_json::json!({
            "iss": a.team_id,
            "iat": now,
            "exp": now + 600,
            "aud": self.cfg.issuer.trim_end_matches('/'),
            "sub": self.cfg.client_id,
        })
        .to_string();
        crate::push::es256_jws(&header, &claims, key).map(Some)
    }

    /// Whether the provider posts its callback.
    pub fn form_post(&self) -> bool {
        self.cfg.form_post
    }

    async fn discovery(&self) -> CoreResult<&Discovery> {
        self.discovery
            .get_or_try_init(|| async {
                let url = format!(
                    "{}/.well-known/openid-configuration",
                    self.cfg.issuer.trim_end_matches('/')
                );
                let d: Discovery = self
                    .http
                    .get(check_url(&url)?)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(provider_error)?
                    .json()
                    .await
                    .map_err(provider_error)?;
                if d.issuer.trim_end_matches('/') != self.cfg.issuer.trim_end_matches('/') {
                    return Err(provider_error("discovery issuer mismatch"));
                }
                for u in [&d.authorization_endpoint, &d.token_endpoint, &d.jwks_uri] {
                    check_url(u)?;
                }
                Ok(d)
            })
            .await
    }

    async fn jwks(&self, force: bool) -> CoreResult<JwkSet> {
        if !force
            && let Some((set, at)) = self.jwks.read().await.as_ref()
            && at.elapsed() < JWKS_MAX_AGE
        {
            return Ok(set.clone());
        }
        let d = self.discovery().await?;
        let set: JwkSet = self
            .http
            .get(check_url(&d.jwks_uri)?)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(provider_error)?
            .json()
            .await
            .map_err(provider_error)?;
        *self.jwks.write().await = Some((set.clone(), Instant::now()));
        Ok(set)
    }

    /// The authorization URL to redirect the browser to.
    pub async fn authorization_url(
        &self,
        state: &str,
        code_challenge: &str,
        nonce: &str,
    ) -> CoreResult<String> {
        let d = self.discovery().await?;
        let mut u = check_url(&d.authorization_endpoint)?;
        u.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.cfg.client_id)
            .append_pair("redirect_uri", &self.cfg.redirect_url)
            .append_pair("scope", &self.cfg.scopes)
            .append_pair("state", state)
            .append_pair("nonce", nonce)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256");
        if self.cfg.form_post {
            u.query_pairs_mut()
                .append_pair("response_mode", "form_post");
        }
        Ok(u.into())
    }

    /// Exchange the code and validate the ID token.
    pub async fn exchange(&self, code: &str, verifier: &str, nonce: &str) -> CoreResult<IdClaims> {
        let d = self.discovery().await?;
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", self.cfg.redirect_url.as_str()),
            ("client_id", self.cfg.client_id.as_str()),
            ("code_verifier", verifier),
        ];
        let secret = self.client_secret()?;
        if let Some(s) = &secret {
            form.push(("client_secret", s.as_str()));
        }
        let tok: TokenResponse = self
            .http
            .post(check_url(&d.token_endpoint)?)
            .form(&form)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(provider_error)?
            .json()
            .await
            .map_err(provider_error)?;
        self.validate_id_token(&tok.id_token, &[nonce], &[self.cfg.client_id.as_str()])
            .await
    }

    /// Validate an identity token from a native sign-in sheet: signature (provider JWKS),
    /// issuer, audience (the client ID or a configured native audience) and a nonce that is
    /// `nonce` or its lowercase-hex SHA-256 (iOS sends the hash to Apple).
    pub async fn verify_native(&self, id_token: &str, nonce: &str) -> CoreResult<IdClaims> {
        let hashed: String = sha256(nonce.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut aud = vec![self.cfg.client_id.as_str()];
        aud.extend(self.cfg.native_audiences.iter().map(String::as_str));
        self.validate_id_token(id_token, &[nonce, hashed.as_str()], &aud)
            .await
    }

    async fn validate_id_token(
        &self,
        id_token: &str,
        nonces: &[&str],
        audiences: &[&str],
    ) -> CoreResult<IdClaims> {
        let header = jsonwebtoken::decode_header(id_token).map_err(provider_error)?;
        if !matches!(header.alg, Algorithm::RS256 | Algorithm::ES256) {
            return Err(provider_error(format!("unsupported alg {:?}", header.alg)));
        }
        let pick = |set: &JwkSet| match &header.kid {
            Some(kid) => set.find(kid).cloned(),
            None if set.keys.len() == 1 => set.keys.first().cloned(),
            None => None,
        };
        let jwk = match pick(&self.jwks(false).await?) {
            Some(k) => k,
            // Unknown kid: the provider may have rotated keys.
            None => {
                pick(&self.jwks(true).await?).ok_or_else(|| provider_error("no matching jwk"))?
            }
        };
        let key = DecodingKey::from_jwk(&jwk).map_err(provider_error)?;
        let issuer = self.discovery().await?.issuer.clone();
        let mut v = Validation::new(header.alg);
        v.set_issuer(&[issuer]);
        v.set_audience(audiences);
        v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        v.leeway = 60;
        let data = jsonwebtoken::decode::<RawClaims>(id_token, &key, &v).map_err(provider_error)?;
        let c = data.claims;
        if !c
            .nonce
            .as_deref()
            .is_some_and(|n| nonces.iter().any(|x| ct_eq(n.as_bytes(), x.as_bytes())))
        {
            return Err(provider_error("nonce mismatch"));
        }
        let email_verified = match c.email_verified {
            Some(serde_json::Value::Bool(b)) => b,
            Some(serde_json::Value::String(s)) => s == "true",
            _ => false,
        };
        Ok(IdClaims {
            subject: c.sub,
            email: c.email,
            email_verified,
        })
    }
}

/// Result of [`Core::oidc_start`].
#[derive(Debug, Clone)]
pub struct OidcStart {
    /// Where to redirect the browser.
    pub authorization_url: String,
    /// The `state`, to set in the binding cookie.
    pub state: String,
}

impl Core {
    /// Whether this provider is configured.
    pub fn oidc_enabled(&self, provider: &str) -> bool {
        self.oidc.contains_key(provider)
    }

    /// Whether the provider answers with a cross-site `form_post` (its state cookie must then
    /// be `SameSite=None`).
    pub fn oidc_form_post(&self, provider: &str) -> bool {
        self.oidc.get(provider).is_some_and(OidcClient::form_post)
    }

    fn oidc_client(&self, provider: &str) -> CoreResult<&OidcClient> {
        self.oidc.get(provider).ok_or_else(|| {
            CoreError::with_detail(ErrorCode::NotFound, "This sign-in provider is not enabled.")
        })
    }

    /// Begin a login.
    pub async fn oidc_start(
        &self,
        provider: &str,
        return_to: Option<String>,
    ) -> CoreResult<OidcStart> {
        let client = self.oidc_client(provider)?;
        let return_to = return_to.unwrap_or_else(|| "/".to_owned());
        if !validate::is_return_path(&return_to) {
            return Err(CoreError::with_detail(
                ErrorCode::BadRequest,
                "return_to must be a path in this app.",
            ));
        }
        let state = random_token()?;
        let verifier = random_token()?;
        let nonce = random_token()?;
        let challenge = b64url(&sha256(verifier.as_bytes()));
        let url = client.authorization_url(&state, &challenge, &nonce).await?;
        repo::oauth::insert_state(
            &self.pool,
            &sha256(state.as_bytes()),
            &repo::oauth::LoginStateRow {
                provider: provider.to_owned(),
                pkce_verifier: verifier,
                nonce,
                return_to,
            },
            OffsetDateTime::now_utc() + STATE_TTL,
        )
        .await?;
        Ok(OidcStart {
            authorization_url: url,
            state,
        })
    }

    /// Finish a login. Returns the new session and the in-app path to land on.
    pub async fn oidc_finish(
        &self,
        provider: &str,
        code: &str,
        state: &str,
        state_cookie: Option<&str>,
    ) -> CoreResult<(Issued, String)> {
        let client = self.oidc_client(provider)?;
        let bad = |d: &str| CoreError::with_detail(ErrorCode::BadRequest, d.to_owned());
        if code.is_empty() || code.len() > 2048 || state.is_empty() || state.len() > 128 {
            return Err(bad("Missing or malformed code/state."));
        }
        if !state_cookie.is_some_and(|c| ct_eq(c.as_bytes(), state.as_bytes())) {
            return Err(bad(
                "This sign-in was started in another browser. Please try again.",
            ));
        }
        let st = repo::oauth::take_state(&self.pool, &sha256(state.as_bytes()))
            .await?
            .filter(|s| s.provider == provider)
            .ok_or_else(|| bad("This sign-in link has expired. Please try again."))?;
        let claims = client.exchange(code, &st.pkce_verifier, &st.nonce).await?;
        let user_id = self.oidc_user(provider, &claims).await?;
        Ok((self.issue_session(user_id).await?, st.return_to))
    }

    /// `POST /v1/auth/apple/native`: sign in with the identity token from the native Sign in
    /// with Apple sheet. `404` when Apple sign-in is not configured.
    pub async fn apple_native_sign_in(
        &self,
        identity_token: &str,
        nonce: &str,
        client_key: &str,
    ) -> CoreResult<Issued> {
        let client = self.oidc_client("apple")?;
        self.limits
            .login_client
            .allow(client_key)
            .map_err(CoreError::rate_limited)?;
        if identity_token.is_empty() || identity_token.len() > 8192 {
            return Err(CoreError::field(
                "/identity_token",
                "invalid_length",
                "Must be 1 to 8192 characters.",
            ));
        }
        if !(8..=256).contains(&nonce.len()) {
            return Err(CoreError::field(
                "/nonce",
                "invalid_length",
                "Must be 8 to 256 characters.",
            ));
        }
        let claims = client.verify_native(identity_token, nonce).await?;
        let user_id = self.oidc_user("apple", &claims).await?;
        self.issue_session(user_id).await
    }

    async fn oidc_user(&self, provider: &str, c: &IdClaims) -> CoreResult<uuid::Uuid> {
        if let Some(id) = repo::oauth::find_identity(&self.pool, provider, &c.subject).await? {
            // An account pending deletion is blocked: say so instead of failing on the
            // identity row (security review F-17).
            if repo::users::find_by_id(&self.pool, id)
                .await?
                .is_some_and(|u| u.deleted_at.is_some())
            {
                return Err(CoreError::with_detail(
                    ErrorCode::Forbidden,
                    "This account is scheduled for deletion and is locked until then.",
                ));
            }
            return Ok(id);
        }
        let email = c
            .email
            .as_deref()
            .filter(|e| validate::is_email(e))
            .ok_or_else(|| {
                CoreError::with_detail(
                    ErrorCode::BadRequest,
                    "The provider did not share an email address.",
                )
            })?;
        let mut tx = self.pool.begin().await?;
        let user_id = match repo::users::find_live_by_email(&mut *tx, email).await? {
            Some(u) if c.email_verified && u.email_verified_at.is_some() => u.id,
            Some(_) => {
                return Err(CoreError::with_detail(
                    ErrorCode::EmailTaken,
                    "An account with this email exists. Sign in with your password.",
                ));
            }
            None if repo::users::email_pending_deletion(&mut *tx, email).await? => {
                return Err(CoreError::with_detail(
                    ErrorCode::EmailTaken,
                    "This email belongs to an account scheduled for deletion.",
                ));
            }
            None => {
                let u = repo::users::insert(
                    &mut *tx,
                    &repo::users::NewUser {
                        email,
                        password_hash: None,
                        country_code: None,
                        age_confirmed: false,
                        email_verified: c.email_verified,
                    },
                )
                .await
                .map_err(|e| match e {
                    StoreError::UniqueViolation(_) => CoreError::new(ErrorCode::EmailTaken),
                    e => e.into(),
                })?;
                repo::users::insert_profile(
                    &mut *tx,
                    u.id,
                    &repo::users::ProfileRow {
                        display_name: None,
                        l1: None,
                        target_accent: "us".to_owned(),
                        level: None,
                        goals: Vec::new(),
                        ui_locale: "en".to_owned(),
                        time_zone: None,
                        notify_weekly_report_email: false,
                        scoring_strictness: "clear".to_owned(),
                    },
                )
                .await?;
                u.id
            }
        };
        repo::oauth::insert_identity(&mut *tx, user_id, provider, &c.subject).await?;
        tx.commit().await?;
        tracing::info!(%user_id, provider, "oidc identity linked");
        Ok(user_id)
    }
}
