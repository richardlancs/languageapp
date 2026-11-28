//! Devices and reminder preferences (Phase 4, interface 3): `POST /v1/devices`,
//! `GET /v1/devices`, `DELETE /v1/devices/{id}`, `GET|PUT /v1/me/reminders`.

use clearspeak_store::repo;
use clearspeak_store::repo::mobile::{DeviceRow, NewDevice, ReminderPrefs};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode, Validator};
use crate::push::PushTarget;
use crate::security::b64url_decode;

/// Devices kept per learner; registering more drops the least recently seen.
pub const MAX_DEVICES: i64 = 10;

/// `WebPushSubscription` (what `PushSubscription.toJSON()` returns).
#[derive(Debug, Clone, Deserialize)]
pub struct WebPushSubscription {
    /// Push-service endpoint.
    pub endpoint: String,
    /// Keys.
    pub keys: WebPushKeys,
}

/// Subscription keys.
#[derive(Debug, Clone, Deserialize)]
pub struct WebPushKeys {
    /// Public key, base64url.
    pub p256dh: String,
    /// Auth secret, base64url.
    pub auth: String,
}

/// `RegisterDeviceRequest`.
#[derive(Debug, Clone, Deserialize)]
pub struct RegisterDeviceRequest {
    /// `web`, `ios` or `android`.
    pub platform: String,
    /// APNs or FCM token (ios, android).
    #[serde(default)]
    pub token: Option<String>,
    /// Browser subscription (web).
    #[serde(default)]
    pub web_push_subscription: Option<WebPushSubscription>,
    /// UI locale for notification text (default `en`).
    #[serde(default)]
    pub locale: Option<String>,
    /// IANA time zone of the device.
    #[serde(default)]
    pub time_zone: Option<String>,
}

/// `Device`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceView {
    /// ID.
    pub id: Uuid,
    /// Platform.
    pub platform: String,
    /// Locale.
    pub locale: String,
    /// Time zone.
    pub time_zone: Option<String>,
    /// Registered at.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

impl From<DeviceRow> for DeviceView {
    fn from(d: DeviceRow) -> Self {
        DeviceView {
            id: d.id,
            platform: d.platform,
            locale: d.locale,
            time_zone: d.time_zone,
            created_at: d.created_at,
        }
    }
}

/// `ReminderSettings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderSettings {
    /// Opt-in: reminders are sent only when true.
    pub enabled: bool,
    /// Local time of day, `HH:MM` (24 h).
    pub local_time: String,
}

/// Default reminder time.
pub const DEFAULT_REMINDER_MINUTES: i32 = 19 * 60;

fn fmt_minutes(m: i32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn parse_hhmm(s: &str) -> Option<i32> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

impl Core {
    /// `POST /v1/devices`. Returns `(201 | 200, device)`; registering a known token again
    /// refreshes it (and moves it to this learner).
    pub async fn register_device(
        &self,
        user_id: Uuid,
        req: RegisterDeviceRequest,
    ) -> CoreResult<(u16, DeviceView)> {
        let mut v = Validator::default();
        let platform = match req.platform.as_str() {
            p @ ("web" | "ios" | "android") => p,
            _ => {
                v.push("/platform", "invalid", "Use web, ios or android.");
                ""
            }
        };
        let locale = req.locale.as_deref().unwrap_or("en");
        if !clearspeak_domain::UiLocale::ALL
            .iter()
            .any(|l| l.as_str() == locale)
        {
            v.push(
                "/locale",
                "invalid_value",
                "Must be one of en, zh-Hans, zh-Hant, ja, ko, vi, hi.",
            );
        }
        let time_zone = match req.time_zone.as_deref() {
            None => None,
            Some(tz) if crate::progress::tz_shape_ok(tz) => {
                if !clearspeak_store::repo::activity::tz_known(&self.pool, tz).await? {
                    v.push("/time_zone", "invalid_value", "Unknown IANA time zone.");
                }
                Some(tz)
            }
            Some(_) => {
                v.push("/time_zone", "invalid_format", "Must be an IANA time zone.");
                None
            }
        };
        let mut token_key = String::new();
        let mut web_keys = None;
        match platform {
            "web" => {
                if req.token.is_some() {
                    v.push(
                        "/token",
                        "unexpected",
                        "Web devices send web_push_subscription.",
                    );
                }
                match &req.web_push_subscription {
                    None => v.push(
                        "/web_push_subscription",
                        "required",
                        "Send the PushSubscription JSON.",
                    ),
                    Some(sub) => {
                        if let Err(e) = self.p4.push_policy.check_endpoint(&sub.endpoint) {
                            v.push("/web_push_subscription/endpoint", "invalid_value", e);
                        }
                        let p = b64url_decode(&sub.keys.p256dh);
                        if !p.is_some_and(|p| p.len() == 65 && p[0] == 4) {
                            v.push(
                                "/web_push_subscription/keys/p256dh",
                                "invalid_format",
                                "Must be a base64url P-256 point (65 bytes).",
                            );
                        }
                        if !b64url_decode(&sub.keys.auth).is_some_and(|a| a.len() == 16) {
                            v.push(
                                "/web_push_subscription/keys/auth",
                                "invalid_format",
                                "Must be a base64url 16-byte secret.",
                            );
                        }
                        token_key = sub.endpoint.clone();
                        web_keys = Some(serde_json::json!({
                            "p256dh": sub.keys.p256dh, "auth": sub.keys.auth,
                        }));
                    }
                }
            }
            "ios" | "android" => {
                if req.web_push_subscription.is_some() {
                    v.push(
                        "/web_push_subscription",
                        "unexpected",
                        "Only web devices send a subscription.",
                    );
                }
                match req.token.as_deref() {
                    Some(t)
                        if (8..=4096).contains(&t.len())
                            && t.bytes().all(|b| b.is_ascii_graphic()) =>
                    {
                        token_key = t.to_owned();
                    }
                    _ => v.push(
                        "/token",
                        "invalid_format",
                        "Send the push token (8 to 4096 printable characters).",
                    ),
                }
            }
            _ => {}
        }
        v.finish()?;
        let (row, inserted) = repo::mobile::device_upsert(
            &self.pool,
            &NewDevice {
                user_id,
                platform,
                token_key: &token_key,
                web_keys: web_keys.as_ref(),
                locale,
                time_zone,
            },
        )
        .await?;
        repo::mobile::devices_trim(&self.pool, user_id, MAX_DEVICES).await?;
        Ok((if inserted { 201 } else { 200 }, row.into()))
    }

    /// `GET /v1/devices`.
    pub async fn list_devices(&self, user_id: Uuid) -> CoreResult<Vec<DeviceView>> {
        Ok(repo::mobile::devices_for(&self.pool, user_id)
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// `DELETE /v1/devices/{id}`: only the owner's devices; anything else is `404`.
    pub async fn delete_device(&self, user_id: Uuid, id: Uuid) -> CoreResult<()> {
        if repo::mobile::device_delete(&self.pool, user_id, id).await? {
            Ok(())
        } else {
            Err(CoreError::with_detail(
                ErrorCode::NotFound,
                "No such device.",
            ))
        }
    }

    /// `GET /v1/me/reminders` (off, 19:00 until set).
    pub async fn get_reminders(&self, user_id: Uuid) -> CoreResult<ReminderSettings> {
        let p = repo::mobile::prefs_get(&self.pool, user_id)
            .await?
            .unwrap_or(ReminderPrefs {
                enabled: false,
                local_minutes: DEFAULT_REMINDER_MINUTES,
            });
        Ok(ReminderSettings {
            enabled: p.enabled,
            local_time: fmt_minutes(p.local_minutes),
        })
    }

    /// `PUT /v1/me/reminders`: the opt-in and the local time.
    pub async fn put_reminders(
        &self,
        user_id: Uuid,
        req: ReminderSettings,
    ) -> CoreResult<ReminderSettings> {
        let minutes = parse_hhmm(&req.local_time).ok_or_else(|| {
            CoreError::field("/local_time", "invalid_format", "Use HH:MM, 24-hour.")
        })?;
        repo::mobile::prefs_put(
            &self.pool,
            user_id,
            &ReminderPrefs {
                enabled: req.enabled,
                local_minutes: minutes,
            },
        )
        .await?;
        self.get_reminders(user_id).await
    }
}

/// A stored device as a push target.
pub(crate) fn push_target(d: &DeviceRow) -> Option<PushTarget> {
    match d.platform.as_str() {
        "web" => {
            let k = d.web_keys.as_ref()?;
            Some(PushTarget::Web {
                endpoint: d.token_key.clone(),
                p256dh: k["p256dh"].as_str()?.to_owned(),
                auth: k["auth"].as_str()?.to_owned(),
            })
        }
        "ios" => Some(PushTarget::Ios {
            token: d.token_key.clone(),
        }),
        "android" => Some(PushTarget::Android {
            token: d.token_key.clone(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hhmm_round_trip() {
        assert_eq!(parse_hhmm("19:30"), Some(19 * 60 + 30));
        assert_eq!(parse_hhmm("00:00"), Some(0));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("7:00"), None);
        assert_eq!(parse_hhmm("07:60"), None);
        assert_eq!(fmt_minutes(7 * 60 + 5), "07:05");
    }
}
