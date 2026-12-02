//! Response shapes from `openapi/openapi.yaml`. Nullable fields serialise as
//! `null`, never omitted.

use std::collections::BTreeMap;

use clearspeak_domain::{AttemptStatus, ConsentType, FeedbackTip, ScoringResult};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::ErrorCode;

/// `Consent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentView {
    /// Type.
    #[serde(rename = "type")]
    pub consent_type: ConsentType,
    /// Active grant exists.
    pub granted: bool,
    /// Version of the latest record.
    pub policy_version: Option<String>,
    /// Latest grant time.
    #[serde(with = "time::serde::rfc3339::option")]
    pub granted_at: Option<OffsetDateTime>,
    /// Latest revocation time.
    #[serde(with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
}

/// `Me`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeView {
    /// User ID.
    pub id: Uuid,
    /// Email.
    pub email: String,
    /// Email verified.
    pub email_verified: bool,
    /// Display name.
    pub display_name: Option<String>,
    /// L1 (`null` only for OAuth accounts that have not finished onboarding).
    pub l1: Option<String>,
    /// `us` / `uk`.
    pub target_accent: String,
    /// CEFR level.
    pub level: Option<String>,
    /// Goals.
    pub goals: Vec<String>,
    /// Country.
    pub country_code: Option<String>,
    /// 18+ confirmed.
    pub age_confirmed: bool,
    /// All six consent types.
    pub consents: Vec<ConsentView>,
    /// Account creation.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// UI locale (Phase 3).
    pub ui_locale: String,
    /// IANA time zone; `None` = UTC (Phase 3).
    pub time_zone: Option<String>,
    /// Notification preferences (Phase 3).
    pub notifications: NotificationPrefs,
    /// Phase 5A scoring strictness: `intelligible`, `clear` or `near_native`.
    pub scoring_strictness: String,
    /// Effective plan (Phase 3).
    pub plan_id: clearspeak_domain::PlanId,
    /// Set only while the account's deletion is scheduled: when it will run.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    pub deletion_scheduled_for: Option<OffsetDateTime>,
}

/// `NotificationPrefs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPrefs {
    /// Weekly report by email (opt-in).
    pub weekly_report_email: bool,
}

/// `AuthSession`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthSessionView {
    /// The learner.
    pub user: MeView,
    /// Opaque token (Bearer for native clients).
    pub token: String,
    /// Expiry.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// `ReferenceAudio`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceAudioView {
    /// Accent.
    pub accent: String,
    /// Voice.
    pub voice: String,
    /// Presigned URL.
    pub url: String,
    /// MIME type.
    pub mime_type: String,
    /// Duration.
    pub duration_ms: u32,
    /// URL expiry.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// `Item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemView {
    /// ID.
    pub id: Uuid,
    /// Content ID.
    pub content_id: String,
    /// Kind.
    #[serde(rename = "type")]
    pub kind: String,
    /// Text.
    pub text: String,
    /// ARPAbet.
    pub phones: String,
    /// Skills.
    pub skills: Vec<String>,
    /// Primary skill.
    pub primary_skill: Option<String>,
    /// CEFR level.
    pub level: String,
    /// L1 tags.
    pub l1_tags: Vec<String>,
    /// RP transcription (empty when unknown; see `meta.uk_needs_review`).
    pub phones_uk: String,
    /// Content-bank metadata.
    pub meta: ItemMeta,
    /// Phones per word, in text order (empty when the bank has no word split).
    pub words: Vec<ItemWord>,
    /// Reference audio.
    pub reference_audio: Vec<ReferenceAudioView>,
}

/// `ItemWord`: one word of an item with its phones per accent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemWord {
    /// The word.
    pub word: String,
    /// General American phones (ARPAbet with stress digits).
    pub us: Vec<String>,
    /// RP phones.
    pub uk: Vec<String>,
}

impl ItemWord {
    /// Read `items.meta.words`.
    pub fn list_from_db(v: &serde_json::Value) -> Vec<Self> {
        let split = |s: &serde_json::Value| -> Vec<String> {
            s.as_str()
                .map(|p| p.split_whitespace().map(str::to_owned).collect())
                .unwrap_or_default()
        };
        v["words"]
            .as_array()
            .map(|ws| {
                ws.iter()
                    .filter_map(|w| {
                        Some(ItemWord {
                            word: w["word"].as_str()?.to_owned(),
                            us: split(&w["us"]),
                            uk: split(&w["uk"]),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// `ItemMeta`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ItemMeta {
    /// Phones the item drills.
    pub target_phonemes: Vec<String>,
    /// Minimal pairs: `{a, b, position}`; `null` otherwise.
    pub contrast: Option<serde_json::Value>,
    /// True while the UK transcription is rule-derived and unreviewed.
    pub uk_needs_review: bool,
    /// Human review state (1.1.0-draft.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_status: Option<String>,
    /// Word indices carrying sentence stress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sentence_stress: Option<serde_json::Value>,
    /// Word index of the nuclear stress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nuclear_stress: Option<serde_json::Value>,
    /// Word-stress target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lexical_stress: Option<serde_json::Value>,
    /// Connected-speech features.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_speech: Option<serde_json::Value>,
    /// Perception options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<serde_json::Value>,
    /// Perception answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_index: Option<serde_json::Value>,
    /// Prompt items: the free-speech task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Prompt items: picture to describe, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    /// Prompt items: alt text, or the text-only scene description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_alt: Option<String>,
}

impl ItemMeta {
    /// Read the API fields out of `items.meta`, ignoring anything unexpected.
    pub fn from_db(v: &serde_json::Value) -> Self {
        ItemMeta {
            target_phonemes: v["target_phonemes"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            contrast: v.get("contrast").filter(|c| c.is_object()).cloned(),
            uk_needs_review: v["uk_needs_review"].as_bool().unwrap_or(false),
            review_status: v["review_status"]
                .as_str()
                .filter(|s| matches!(*s, "pending" | "approved" | "rejected"))
                .map(str::to_owned),
            sentence_stress: v
                .get("sentence_stress")
                .filter(|x| x.as_array().is_some_and(|a| a.iter().all(|i| i.is_u64())))
                .cloned(),
            nuclear_stress: v.get("nuclear_stress").filter(|x| x.is_u64()).cloned(),
            lexical_stress: v.get("lexical_stress").filter(|x| x.is_object()).cloned(),
            connected_speech: v
                .get("connected_speech")
                .filter(|x| x["types"].is_array())
                .cloned(),
            choices: v
                .get("choices")
                .filter(|x| {
                    x.as_array()
                        .is_some_and(|a| a.len() >= 2 && a.iter().all(|c| c.is_string()))
                })
                .cloned(),
            answer_index: v.get("answer_index").filter(|x| x.is_u64()).cloned(),
            task: v["task"]
                .as_str()
                .filter(|t| {
                    matches!(
                        *t,
                        "picture_description" | "open_question" | "interview_answer"
                    )
                })
                .map(str::to_owned),
            image_url: v["image_url"].as_str().map(str::to_owned),
            image_alt: v["image_alt"].as_str().map(str::to_owned),
        }
    }
}

/// `ItemPage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemPage {
    /// Items.
    pub items: Vec<ItemView>,
    /// Next cursor.
    pub next_cursor: Option<String>,
}

/// `UploadTarget`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadTarget {
    /// Always `PUT`.
    pub method: String,
    /// URL.
    pub url: String,
    /// Headers to send.
    pub headers: BTreeMap<String, String>,
    /// Expiry.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// `AttemptCreated`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptCreatedView {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Status.
    pub status: AttemptStatus,
    /// Presigned upload, or `null` for multipart.
    pub upload: Option<UploadTarget>,
}

/// `AttemptFailure`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptFailure {
    /// Code.
    pub code: ErrorCode,
    /// Learner-friendly message.
    pub detail: String,
    /// Whether retrying may help.
    pub retryable: bool,
}

impl AttemptFailure {
    /// The failure shown for a stored `failure_code`.
    pub fn from_code(code: ErrorCode) -> Self {
        AttemptFailure {
            code,
            detail: code.learner_detail().to_owned(),
            retryable: true,
        }
    }
}

/// `Attempt`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttemptView {
    /// ID.
    pub id: Uuid,
    /// Item.
    pub item_id: Uuid,
    /// Learning session.
    pub session_id: Option<Uuid>,
    /// Status.
    pub status: AttemptStatus,
    /// Created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Updated.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// Set when failed.
    pub failure: Option<AttemptFailure>,
    /// Set when scored.
    pub result: Option<ScoringResult>,
    /// Tips (empty until scored).
    pub feedback: Vec<FeedbackTip>,
}
