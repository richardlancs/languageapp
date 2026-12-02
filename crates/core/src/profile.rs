//! `GET/PATCH /v1/me`: profile, consents (append-only records) and age confirmation.

use clearspeak_domain::ConsentType;
use clearspeak_events::{ConsentRevoked, Event};
use clearspeak_store::repo;
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::auth::{ConsentDecision, validate_consents};
use crate::error::{CoreError, CoreResult, ErrorCode, Validator};
use crate::validate;
use crate::views::{ConsentView, MeView};

const PATCH_FIELDS: [&str; 12] = [
    "display_name",
    "l1",
    "target_accent",
    "level",
    "goals",
    "country_code",
    "consents",
    "age_confirmed",
    "ui_locale",
    "time_zone",
    "notifications",
    "scoring_strictness",
];

/// Parse a stored or submitted strictness (`intelligible`, `clear`, `near_native`).
pub fn parse_strictness(s: &str) -> Option<clearspeak_domain::Strictness> {
    serde_json::from_value(Value::String(s.to_owned())).ok()
}

/// What attempt creation needs to know about the learner.
#[derive(Debug, Clone)]
pub struct RecordingGate {
    /// L1.
    pub l1: Option<String>,
    /// Accent.
    pub target_accent: String,
    /// Phase 5A scoring strictness; `None` = the scorer default.
    pub strictness: Option<clearspeak_domain::Strictness>,
    /// Whether `audio_storage` is active (longer retention, keep after scoring).
    pub keep_audio: bool,
    /// The learner's saved UI language; empty when unset (use the server default).
    pub ui_locale: String,
}

impl RecordingGate {
    /// The language feedback is composed in: the learner's UI language, else `default`.
    pub fn ui_lang<'a>(&'a self, default: &'a str) -> &'a str {
        if self.ui_locale.trim().is_empty() {
            default
        } else {
            &self.ui_locale
        }
    }
}

impl Core {
    /// The `Me` view of a user.
    pub async fn me(&self, user_id: Uuid) -> CoreResult<MeView> {
        // An account in its deletion grace period is still served, flagged with the date, so
        // the app can show the cancel screen. Handlers other than `GET /v1/me` never reach
        // it with such an account (they authenticate strictly).
        let user = repo::users::find_by_id(&self.pool, user_id)
            .await?
            .ok_or_else(|| CoreError::new(ErrorCode::Unauthenticated))?;
        let deletion_scheduled_for = if user.deleted_at.is_some() {
            repo::users::pending_deletion_date(&self.pool, user_id).await?
        } else {
            None
        };
        let profile = repo::users::get_profile(&self.pool, user_id)
            .await?
            .ok_or_else(|| CoreError::internal("user without profile"))?;
        let rows = repo::consents::list_for_user(&self.pool, user_id).await?;
        let consents = ConsentType::ALL
            .into_iter()
            .map(|t| {
                let of_type: Vec<_> = rows
                    .iter()
                    .filter(|r| r.consent_type == t.as_str())
                    .collect();
                let shown = of_type
                    .iter()
                    .find(|r| r.revoked_at.is_none())
                    .or(of_type.last());
                ConsentView {
                    consent_type: t,
                    granted: of_type.iter().any(|r| r.revoked_at.is_none()),
                    policy_version: shown.map(|r| r.policy_version.clone()),
                    granted_at: shown.map(|r| r.granted_at),
                    revoked_at: shown.and_then(|r| r.revoked_at),
                }
            })
            .collect();
        Ok(MeView {
            id: user.id,
            email: user.email,
            email_verified: user.email_verified_at.is_some(),
            display_name: profile.display_name,
            l1: profile.l1,
            target_accent: profile.target_accent,
            level: profile.level,
            goals: profile.goals,
            country_code: user.country_code,
            age_confirmed: user.age_confirmed_at.is_some(),
            consents,
            created_at: user.created_at,
            ui_locale: profile.ui_locale,
            time_zone: profile.time_zone,
            notifications: crate::views::NotificationPrefs {
                weekly_report_email: profile.notify_weekly_report_email,
            },
            scoring_strictness: profile.scoring_strictness,
            plan_id: self.plan_of(user_id).await?.0,
            deletion_scheduled_for,
        })
    }

    /// `PATCH /v1/me`: JSON Merge Patch of the profile; `consents` applied in order.
    pub async fn patch_me(
        &self,
        user_id: Uuid,
        body: Value,
        source: &'static str,
    ) -> CoreResult<MeView> {
        let Value::Object(obj) = body else {
            return Err(CoreError::with_detail(
                ErrorCode::BadRequest,
                "Body must be a JSON object.",
            ));
        };
        let mut v = Validator::default();
        if obj.is_empty() {
            v.push("", "min_properties", "Patch at least one field.");
        }
        for k in obj.keys() {
            if !PATCH_FIELDS.contains(&k.as_str()) {
                v.push(
                    format!("/{k}"),
                    "unknown_field",
                    "This field cannot be changed.",
                );
            }
        }
        let mut profile = repo::users::get_profile(&self.pool, user_id)
            .await?
            .ok_or_else(|| CoreError::internal("user without profile"))?;
        let mut country: Option<Option<String>> = None;
        let mut confirm_age = false;
        let mut decisions: Vec<ConsentDecision> = Vec::new();

        for (k, val) in &obj {
            match (k.as_str(), val) {
                ("display_name", Value::Null) => profile.display_name = None,
                ("display_name", Value::String(s)) if validate::is_display_name(s) => {
                    profile.display_name = Some(s.clone())
                }
                ("display_name", _) => v.push(
                    "/display_name",
                    "invalid_length",
                    "Must be 1 to 80 characters or null.",
                ),
                ("l1", Value::String(s)) if validate::is_l1(s) => profile.l1 = Some(s.clone()),
                ("l1", _) => v.push("/l1", "invalid_format", "Must be a lowercase ISO 639 code."),
                ("target_accent", Value::String(s)) if validate::is_accent(s) => {
                    profile.target_accent = s.clone()
                }
                ("target_accent", _) => {
                    v.push("/target_accent", "invalid_value", "Must be us or uk.")
                }
                ("level", Value::Null) => profile.level = None,
                ("level", Value::String(s)) if validate::is_cefr(s) => {
                    profile.level = Some(s.clone())
                }
                ("level", _) => v.push("/level", "invalid_value", "Must be a CEFR level or null."),
                ("goals", Value::Array(items)) => {
                    if items.len() > 10 {
                        v.push("/goals", "too_many", "At most 10 goals.");
                    }
                    let mut goals = Vec::new();
                    for (i, g) in items.iter().enumerate() {
                        match g.as_str() {
                            Some(s) if validate::is_goal(s) => goals.push(s.to_owned()),
                            _ => v.push(
                                format!("/goals/{i}"),
                                "invalid_format",
                                "Must match ^[a-z0-9_]{1,40}$.",
                            ),
                        }
                    }
                    goals.dedup();
                    profile.goals = goals;
                }
                ("goals", _) => v.push("/goals", "invalid_type", "Must be an array of goal slugs."),
                ("country_code", Value::Null) => country = Some(None),
                ("country_code", Value::String(s)) if validate::is_country(s) => {
                    country = Some(Some(s.clone()))
                }
                ("country_code", _) => v.push(
                    "/country_code",
                    "invalid_format",
                    "Must be ISO 3166-1 alpha-2 or null.",
                ),
                ("age_confirmed", Value::Bool(true)) => confirm_age = true,
                ("age_confirmed", _) => v.push(
                    "/age_confirmed",
                    "invalid_value",
                    "Can only be set to true.",
                ),
                ("consents", Value::Array(_)) => {
                    match serde_json::from_value::<Vec<ConsentDecision>>(val.clone()) {
                        Ok(d) if d.len() <= 6 => decisions = d,
                        Ok(_) => v.push("/consents", "too_many", "At most 6 decisions."),
                        Err(e) => v.push("/consents", "invalid_format", e.to_string()),
                    }
                }
                ("consents", _) => v.push("/consents", "invalid_type", "Must be an array."),
                ("ui_locale", Value::String(s))
                    if clearspeak_domain::UiLocale::ALL
                        .iter()
                        .any(|l| l.as_str() == s) =>
                {
                    profile.ui_locale = s.clone()
                }
                ("ui_locale", _) => v.push(
                    "/ui_locale",
                    "invalid_value",
                    "Must be one of en, zh-Hans, zh-Hant, ja, ko, vi, hi.",
                ),
                ("time_zone", Value::Null) => profile.time_zone = None,
                ("time_zone", Value::String(s))
                    if crate::progress::tz_shape_ok(s)
                        && repo::activity::tz_known(&self.pool, s).await? =>
                {
                    profile.time_zone = Some(s.clone())
                }
                ("time_zone", _) => v.push(
                    "/time_zone",
                    "invalid_value",
                    "Must be an IANA time zone such as Asia/Tokyo, or null.",
                ),
                ("scoring_strictness", Value::String(s)) if parse_strictness(s).is_some() => {
                    profile.scoring_strictness = s.clone()
                }
                ("scoring_strictness", _) => v.push(
                    "/scoring_strictness",
                    "invalid_value",
                    "Must be intelligible, clear or near_native.",
                ),
                ("notifications", Value::Object(n)) => {
                    for (nk, nv) in n {
                        match (nk.as_str(), nv) {
                            ("weekly_report_email", Value::Bool(b)) => {
                                profile.notify_weekly_report_email = *b
                            }
                            ("weekly_report_email", _) => v.push(
                                "/notifications/weekly_report_email",
                                "invalid_type",
                                "Must be a boolean.",
                            ),
                            _ => v.push(
                                format!("/notifications/{nk}"),
                                "unknown_field",
                                "Unknown notification preference.",
                            ),
                        }
                    }
                    if !n.contains_key("weekly_report_email") {
                        v.push(
                            "/notifications/weekly_report_email",
                            "required",
                            "weekly_report_email is required.",
                        );
                    }
                }
                ("notifications", _) => {
                    v.push("/notifications", "invalid_type", "Must be an object.")
                }
                _ => {}
            }
        }
        validate_consents(&mut v, &decisions, "/consents");
        v.finish()?;

        let mut revoked = Vec::new();
        let mut storage_changed = false;
        let mut tx = self.pool.begin().await?;
        repo::users::update_profile(&mut *tx, user_id, &profile).await?;
        if let Some(c) = &country {
            repo::users::set_country(&mut *tx, user_id, c.as_deref()).await?;
        }
        if confirm_age {
            repo::users::confirm_age(&mut *tx, user_id).await?;
        }
        for d in &decisions {
            let t = d.consent_type.as_str();
            let active = repo::consents::active(&mut *tx, user_id, t).await?;
            if d.granted {
                if active
                    .as_ref()
                    .is_some_and(|a| a.policy_version == d.policy_version)
                {
                    continue;
                }
                if let Some(old) = repo::consents::revoke_active(&mut *tx, user_id, t).await? {
                    revoked.push(old);
                }
                repo::consents::insert_grant(&mut *tx, user_id, t, &d.policy_version, source)
                    .await?;
                storage_changed |= d.consent_type == ConsentType::AudioStorage && active.is_none();
            } else if let Some(old) = repo::consents::revoke_active(&mut *tx, user_id, t).await? {
                storage_changed |= d.consent_type == ConsentType::AudioStorage;
                revoked.push(old);
            }
        }
        if storage_changed {
            let keep =
                repo::consents::active(&mut *tx, user_id, ConsentType::AudioStorage.as_str())
                    .await?
                    .is_some();
            let days = if keep {
                self.cfg.audio_storage_retention_days
            } else {
                self.cfg.audio_retention_days
            };
            repo::attempts::recompute_retention(&mut *tx, user_id, days).await?;
        }
        // Revoking audio_processing or audio_storage: stored recordings are due now, so
        // the retention sweeper retries anything the immediate purge below cannot delete.
        let purge_audio = decisions.iter().any(|d| {
            !d.granted
                && matches!(
                    d.consent_type,
                    ConsentType::AudioStorage | ConsentType::AudioProcessing
                )
                && revoked
                    .iter()
                    .any(|r| r.consent_type == d.consent_type.as_str())
        });
        if purge_audio {
            repo::attempts::expire_user_audio(&mut *tx, user_id).await?;
        }
        tx.commit().await?;
        if purge_audio && let Err(e) = self.purge_user_audio(user_id).await {
            tracing::warn!(error = %e, "immediate audio purge failed; the sweeper will retry");
        }

        for r in revoked {
            self.publish(Event::ConsentRevoked(ConsentRevoked {
                user_id,
                consent_type: r.consent_type,
                consent_id: r.id,
                ts: OffsetDateTime::now_utc(),
            }))
            .await;
        }
        self.me(user_id).await
    }

    /// Consent gating for recording: active `audio_processing` and a confirmed age,
    /// otherwise `403 consent_required` / `age_not_confirmed`.
    pub async fn recording_gate(&self, user_id: Uuid) -> CoreResult<RecordingGate> {
        let user = repo::users::find_by_id(&self.pool, user_id)
            .await?
            .filter(|u| u.deleted_at.is_none())
            .ok_or_else(|| CoreError::new(ErrorCode::Unauthenticated))?;
        if repo::consents::active(&self.pool, user_id, ConsentType::AudioProcessing.as_str())
            .await?
            .is_none()
        {
            return Err(CoreError::with_detail(
                ErrorCode::ConsentRequired,
                "Recording needs the audio_processing consent.",
            ));
        }
        if user.age_confirmed_at.is_none() {
            return Err(CoreError::with_detail(
                ErrorCode::AgeNotConfirmed,
                "Please confirm you are 18 or older before recording.",
            ));
        }
        let keep_audio =
            repo::consents::active(&self.pool, user_id, ConsentType::AudioStorage.as_str())
                .await?
                .is_some();
        let profile = repo::users::get_profile(&self.pool, user_id)
            .await?
            .ok_or_else(|| CoreError::internal("user without profile"))?;
        Ok(RecordingGate {
            l1: profile.l1,
            target_accent: profile.target_accent,
            strictness: parse_strictness(&profile.scoring_strictness),
            keep_audio,
            ui_locale: profile.ui_locale,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::RecordingGate;

    fn gate(ui_locale: &str) -> RecordingGate {
        RecordingGate {
            l1: Some("vi".into()),
            target_accent: "us".into(),
            strictness: None,
            keep_audio: false,
            ui_locale: ui_locale.into(),
        }
    }

    #[test]
    fn feedback_uses_the_learners_ui_language_else_the_server_default() {
        assert_eq!(gate("vi").ui_lang("en"), "vi");
        assert_eq!(gate("zh-Hans").ui_lang("en"), "zh-Hans");
        assert_eq!(gate("").ui_lang("en"), "en");
        assert_eq!(gate("  ").ui_lang("en"), "en");
    }
}
