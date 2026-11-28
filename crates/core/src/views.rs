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
    /// Reference audio.
    pub reference_audio: Vec<ReferenceAudioView>,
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
