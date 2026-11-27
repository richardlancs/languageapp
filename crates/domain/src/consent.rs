//! Consent types. Must match the `consents.consent_type` check constraint and
//! the security policy (P0-SEC-1).

use std::fmt;

use serde::{Deserialize, Serialize};

/// A purpose the learner can consent to. Each grant is recorded with the
/// policy version it was given under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentType {
    /// Terms of service (required).
    TermsOfService,
    /// Privacy policy (required).
    PrivacyPolicy,
    /// Process my audio to give me feedback (required to use the product).
    AudioProcessing,
    /// Keep my recordings beyond the default retention window (optional).
    AudioStorage,
    /// Use my audio to improve the models (optional, off by default).
    ModelTraining,
    /// Product analytics (optional).
    Analytics,
}

impl ConsentType {
    /// Every consent type.
    pub const ALL: [ConsentType; 6] = [
        ConsentType::TermsOfService,
        ConsentType::PrivacyPolicy,
        ConsentType::AudioProcessing,
        ConsentType::AudioStorage,
        ConsentType::ModelTraining,
        ConsentType::Analytics,
    ];

    /// The wire / database string.
    pub const fn as_str(self) -> &'static str {
        match self {
            ConsentType::TermsOfService => "terms_of_service",
            ConsentType::PrivacyPolicy => "privacy_policy",
            ConsentType::AudioProcessing => "audio_processing",
            ConsentType::AudioStorage => "audio_storage",
            ConsentType::ModelTraining => "model_training",
            ConsentType::Analytics => "analytics",
        }
    }

    /// Whether the product cannot be used without this consent.
    pub const fn is_required(self) -> bool {
        matches!(
            self,
            ConsentType::TermsOfService | ConsentType::PrivacyPolicy | ConsentType::AudioProcessing
        )
    }
}

impl fmt::Display for ConsentType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
