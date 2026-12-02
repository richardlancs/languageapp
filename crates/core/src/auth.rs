//! Email + password accounts and opaque sessions (P1-BE-1).
//!
//! Sessions: 256-bit random tokens, stored only as SHA-256 hashes in
//! `auth_sessions`, sent as the `cs_session` cookie (web) or a Bearer token
//! (native). Each session also gets a CSRF token (`cs_csrf` cookie, echoed in
//! `X-CSRF-Token`); its hash is bound to the session so a cookie planted by a
//! sibling subdomain cannot pass the double-submit check.

use clearspeak_domain::ConsentType;
use clearspeak_store::{StoreError, repo};
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode, Validator};
use crate::security::{self, ct_eq, sha256};
use crate::validate;
use crate::views::AuthSessionView;

/// One consent decision (`ConsentDecision`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConsentDecision {
    /// Type.
    #[serde(rename = "type")]
    pub consent_type: ConsentType,
    /// Policy version shown.
    pub policy_version: String,
    /// Grant or revoke.
    pub granted: bool,
}

/// `RegisterRequest`.
#[derive(Debug, Clone, Deserialize)]
pub struct RegisterRequest {
    /// Email.
    pub email: String,
    /// Password (12 to 256 characters).
    pub password: String,
    /// Display name.
    #[serde(default)]
    pub display_name: Option<String>,
    /// L1.
    pub l1: String,
    /// Accent (default `us`).
    #[serde(default)]
    pub target_accent: Option<String>,
    /// Country.
    #[serde(default)]
    pub country_code: Option<String>,
    /// Must be `true`.
    pub age_confirmed: bool,
    /// Consent decisions; the three required types must be granted.
    pub consents: Vec<ConsentDecision>,
}

/// `LoginRequest`.
#[derive(Debug, Clone, Deserialize)]
pub struct LoginRequest {
    /// Email.
    pub email: String,
    /// Password.
    pub password: String,
}

/// Who is calling, for rate limits (client IP; never stored).
#[derive(Debug, Clone, Default)]
pub struct ClientCtx {
    /// Rate-limit key for the client (IP address).
    pub client_key: String,
    /// Where the request came from (`web`, `ios`, `android`), recorded on consents.
    pub source: &'static str,
}

/// A freshly issued session.
#[derive(Debug, Clone)]
pub struct Issued {
    /// Response body.
    pub session: AuthSessionView,
    /// Session token (also in the body).
    pub token: String,
    /// CSRF token for the `cs_csrf` cookie.
    pub csrf_token: String,
    /// Cookie lifetime.
    pub max_age_secs: u64,
}

/// An authenticated caller.
#[derive(Debug, Clone)]
pub struct Principal {
    /// User.
    pub user_id: Uuid,
    /// Session.
    pub session_id: Uuid,
    /// The account's deletion is scheduled (grace period): only cancel/log out/status apply.
    pub deletion_pending: bool,
    csrf_hash: Vec<u8>,
}

impl Principal {
    /// Whether `token` is this session's CSRF token.
    pub fn csrf_matches(&self, token: &str) -> bool {
        ct_eq(&sha256(token.as_bytes()), &self.csrf_hash)
    }
}

pub(crate) fn validate_consents(v: &mut Validator, consents: &[ConsentDecision], pointer: &str) {
    let mut seen = Vec::new();
    for (i, c) in consents.iter().enumerate() {
        let len = c.policy_version.chars().count();
        if !(1..=64).contains(&len) {
            v.push(
                format!("{pointer}/{i}/policy_version"),
                "invalid_length",
                "Must be 1 to 64 characters.",
            );
        }
        if seen.contains(&c.consent_type) {
            v.push(
                format!("{pointer}/{i}/type"),
                "duplicate",
                "Each consent type may appear once.",
            );
        }
        seen.push(c.consent_type);
    }
}

impl Core {
    /// `POST /v1/auth/register`.
    pub async fn register(&self, req: RegisterRequest, client: &ClientCtx) -> CoreResult<Issued> {
        self.limits
            .register_client
            .allow(&client.client_key)
            .map_err(CoreError::rate_limited)?;

        let email = req.email.trim().to_owned();
        let mut v = Validator::default();
        if !validate::is_email(&email) {
            v.push("/email", "invalid_format", "Must be a valid email address.");
        }
        let pw_len = req.password.chars().count();
        if pw_len < 12 {
            v.push("/password", "too_short", "Must be at least 12 characters.");
        } else if pw_len > 256 {
            v.push("/password", "too_long", "Must be at most 256 characters.");
        }
        if let Some(d) = &req.display_name
            && !validate::is_display_name(d)
        {
            v.push(
                "/display_name",
                "invalid_length",
                "Must be 1 to 80 characters.",
            );
        }
        if !validate::is_l1(&req.l1) {
            v.push("/l1", "invalid_format", "Must be a lowercase ISO 639 code.");
        }
        let accent = req.target_accent.clone().unwrap_or_else(|| "us".to_owned());
        if !validate::is_accent(&accent) {
            v.push("/target_accent", "invalid_value", "Must be us or uk.");
        }
        if let Some(c) = &req.country_code
            && !validate::is_country(c)
        {
            v.push(
                "/country_code",
                "invalid_format",
                "Must be an ISO 3166-1 alpha-2 code.",
            );
        }
        if !req.age_confirmed {
            v.push(
                "/age_confirmed",
                "required",
                "You must be 18 or older to use Clearspeak.",
            );
        }
        if !(3..=6).contains(&req.consents.len()) {
            v.push(
                "/consents",
                "invalid_length",
                "Must list 3 to 6 consent decisions.",
            );
        }
        validate_consents(&mut v, &req.consents, "/consents");
        for t in ConsentType::ALL.into_iter().filter(|t| t.is_required()) {
            if !req
                .consents
                .iter()
                .any(|c| c.consent_type == t && c.granted)
            {
                v.push("/consents", "required", format!("{t} must be granted."));
            }
        }
        v.finish()?;

        let password = req.password.clone();
        let hash = tokio::task::spawn_blocking(move || security::hash_password(&password))
            .await
            .map_err(CoreError::internal)??;

        // An address pending deletion stays reserved until the erasure completes (F-05).
        if repo::users::email_pending_deletion(&self.pool, &email).await? {
            return Err(CoreError::new(ErrorCode::EmailTaken));
        }
        let mut tx = self.pool.begin().await?;
        let user = repo::users::insert(
            &mut *tx,
            &repo::users::NewUser {
                email: &email,
                password_hash: Some(&hash),
                country_code: req.country_code.as_deref(),
                age_confirmed: true,
                email_verified: false,
            },
        )
        .await
        .map_err(|e| match e {
            StoreError::UniqueViolation(_) => CoreError::new(ErrorCode::EmailTaken),
            e => e.into(),
        })?;
        repo::users::insert_profile(
            &mut *tx,
            user.id,
            &repo::users::ProfileRow {
                display_name: req.display_name.clone(),
                l1: Some(req.l1.clone()),
                target_accent: accent,
                level: None,
                goals: Vec::new(),
                ui_locale: clearspeak_domain::UiLocale::for_l1(&req.l1)
                    .as_str()
                    .to_owned(),
                time_zone: None,
                notify_weekly_report_email: false,
                scoring_strictness: "clear".to_owned(),
            },
        )
        .await?;
        for c in req.consents.iter().filter(|c| c.granted) {
            repo::consents::insert_grant(
                &mut *tx,
                user.id,
                c.consent_type.as_str(),
                &c.policy_version,
                client.source,
            )
            .await?;
        }
        tx.commit().await?;
        tracing::info!(user_id = %user.id, "account registered");
        self.issue_session(user.id).await
    }

    /// `POST /v1/auth/login`. Wrong email and wrong password look the same.
    pub async fn login(&self, req: LoginRequest, client: &ClientCtx) -> CoreResult<Issued> {
        self.limits
            .login_client
            .allow(&client.client_key)
            .map_err(CoreError::rate_limited)?;
        let email_key = req.email.trim().to_lowercase();
        self.limits
            .login_account
            .check(&email_key)
            .map_err(CoreError::rate_limited)?;
        if req.email.len() > 320 || req.password.is_empty() || req.password.len() > 1024 {
            return Err(CoreError::field(
                "/password",
                "invalid_length",
                "Must be 1 to 256 characters.",
            ));
        }

        // A learner whose deletion is in its 7-day grace period may sign in to cancel it
        // (the session is restricted, see `Principal::deletion_pending`). Wrong email,
        // wrong password and unknown email still look the same.
        let user = repo::users::find_for_login_by_email(&self.pool, req.email.trim()).await?;
        let (hash, user_id) = match &user {
            Some(u) if u.password_hash.is_some() => {
                (u.password_hash.clone().unwrap_or_default(), Some(u.id))
            }
            _ => (security::dummy_hash().to_owned(), None),
        };
        let password = req.password.clone();
        let ok = tokio::task::spawn_blocking(move || security::verify_password(&password, &hash))
            .await
            .map_err(CoreError::internal)?;
        match (ok, user_id) {
            (true, Some(id)) => {
                self.limits.login_account.reset(&email_key);
                self.issue_session(id).await
            }
            _ => {
                self.limits.login_account.hit(&email_key);
                Err(CoreError::new(ErrorCode::InvalidCredentials))
            }
        }
    }

    /// `POST /v1/auth/logout`: revoke this token. Idempotent.
    pub async fn logout(&self, token: &str) -> CoreResult<()> {
        repo::auth_sessions::revoke_by_token(&self.pool, &sha256(token.as_bytes())).await?;
        Ok(())
    }

    /// Resolve a session token. `None` for unknown, expired or revoked tokens.
    pub async fn authenticate(&self, token: &str) -> CoreResult<Option<Principal>> {
        if token.is_empty() || token.len() > 128 {
            return Ok(None);
        }
        let row = repo::auth_sessions::find_live(&self.pool, &sha256(token.as_bytes())).await?;
        Ok(row.map(|r| Principal {
            user_id: r.user_id,
            session_id: r.id,
            deletion_pending: false,
            csrf_hash: r.csrf_hash,
        }))
    }

    /// Like [`Core::authenticate`], but also accepts a session of an account whose deletion
    /// is scheduled (`deletion_pending`). Only for the endpoints that must work then.
    pub async fn authenticate_allow_pending(&self, token: &str) -> CoreResult<Option<Principal>> {
        if token.is_empty() || token.len() > 128 {
            return Ok(None);
        }
        let row =
            repo::auth_sessions::find_live_or_pending(&self.pool, &sha256(token.as_bytes()))
                .await?;
        Ok(row.map(|r| Principal {
            user_id: r.user_id,
            session_id: r.id,
            deletion_pending: r.user_deleted_at.is_some(),
            csrf_hash: r.csrf_hash,
        }))
    }

    /// Create a session for `user_id` and build the `AuthSession` body.
    pub async fn issue_session(&self, user_id: Uuid) -> CoreResult<Issued> {
        let token = security::random_token()?;
        let csrf = security::random_token()?;
        let ttl = self.cfg.session_ttl;
        let expires_at = OffsetDateTime::now_utc() + ttl;
        repo::auth_sessions::insert(
            &self.pool,
            user_id,
            &sha256(token.as_bytes()),
            &sha256(csrf.as_bytes()),
            expires_at,
        )
        .await?;
        let user = self.me(user_id).await?;
        Ok(Issued {
            session: AuthSessionView {
                user,
                token: token.clone(),
                expires_at,
            },
            token,
            csrf_token: csrf,
            max_age_secs: ttl.as_secs(),
        })
    }
}
