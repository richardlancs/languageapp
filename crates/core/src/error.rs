//! Errors with the stable OpenAPI `ErrorCode`s.

use serde::{Deserialize, Serialize};

/// `#/components/schemas/ErrorCode` in `openapi/openapi.yaml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ErrorCode {
    BadRequest,
    ValidationFailed,
    Unauthenticated,
    InvalidCredentials,
    Forbidden,
    ConsentRequired,
    AgeNotConfirmed,
    NotFound,
    EmailTaken,
    InvalidState,
    IdempotencyKeyReused,
    PayloadTooLarge,
    UnsupportedMediaType,
    AudioTooShort,
    AudioTooLong,
    AudioSilent,
    AudioClipped,
    AudioUndecodable,
    RateLimited,
    ScoringUnavailable,
    ScoringTimeout,
    Internal,
    QuotaExceeded,
    PlanRequired,
    AsrUnavailable,
    TtsUnavailable,
    ReauthRequired,
}

impl ErrorCode {
    /// Every code, in schema order.
    pub const ALL: [ErrorCode; 27] = [
        ErrorCode::BadRequest,
        ErrorCode::ValidationFailed,
        ErrorCode::Unauthenticated,
        ErrorCode::InvalidCredentials,
        ErrorCode::Forbidden,
        ErrorCode::ConsentRequired,
        ErrorCode::AgeNotConfirmed,
        ErrorCode::NotFound,
        ErrorCode::EmailTaken,
        ErrorCode::InvalidState,
        ErrorCode::IdempotencyKeyReused,
        ErrorCode::PayloadTooLarge,
        ErrorCode::UnsupportedMediaType,
        ErrorCode::AudioTooShort,
        ErrorCode::AudioTooLong,
        ErrorCode::AudioSilent,
        ErrorCode::AudioClipped,
        ErrorCode::AudioUndecodable,
        ErrorCode::RateLimited,
        ErrorCode::ScoringUnavailable,
        ErrorCode::ScoringTimeout,
        ErrorCode::Internal,
        ErrorCode::QuotaExceeded,
        ErrorCode::PlanRequired,
        ErrorCode::AsrUnavailable,
        ErrorCode::TtsUnavailable,
        ErrorCode::ReauthRequired,
    ];

    /// The wire string.
    pub const fn as_str(self) -> &'static str {
        use ErrorCode::*;
        match self {
            BadRequest => "bad_request",
            ValidationFailed => "validation_failed",
            Unauthenticated => "unauthenticated",
            InvalidCredentials => "invalid_credentials",
            Forbidden => "forbidden",
            ConsentRequired => "consent_required",
            AgeNotConfirmed => "age_not_confirmed",
            NotFound => "not_found",
            EmailTaken => "email_taken",
            InvalidState => "invalid_state",
            IdempotencyKeyReused => "idempotency_key_reused",
            PayloadTooLarge => "payload_too_large",
            UnsupportedMediaType => "unsupported_media_type",
            AudioTooShort => "audio_too_short",
            AudioTooLong => "audio_too_long",
            AudioSilent => "audio_silent",
            AudioClipped => "audio_clipped",
            AudioUndecodable => "audio_undecodable",
            RateLimited => "rate_limited",
            ScoringUnavailable => "scoring_unavailable",
            ScoringTimeout => "scoring_timeout",
            Internal => "internal",
            QuotaExceeded => "quota_exceeded",
            PlanRequired => "plan_required",
            AsrUnavailable => "asr_unavailable",
            TtsUnavailable => "tts_unavailable",
            ReauthRequired => "reauth_required",
        }
    }

    /// Parse a wire string (for example an `AudioError::code()` from `clearspeak-audio`).
    pub fn parse(s: &str) -> Option<ErrorCode> {
        ErrorCode::ALL.into_iter().find(|c| c.as_str() == s)
    }

    /// HTTP status for a problem response with this code.
    pub const fn http_status(self) -> u16 {
        use ErrorCode::*;
        match self {
            BadRequest => 400,
            ValidationFailed => 422,
            Unauthenticated | InvalidCredentials => 401,
            Forbidden | ConsentRequired | AgeNotConfirmed | ReauthRequired => 403,
            QuotaExceeded | PlanRequired => 402,
            NotFound => 404,
            EmailTaken | InvalidState | IdempotencyKeyReused => 409,
            PayloadTooLarge => 413,
            UnsupportedMediaType => 415,
            AudioTooShort | AudioTooLong | AudioSilent | AudioClipped | AudioUndecodable => 422,
            RateLimited => 429,
            ScoringUnavailable | AsrUnavailable | TtsUnavailable => 503,
            ScoringTimeout => 504,
            Internal => 500,
        }
    }

    /// Short English title (clients must not branch on it).
    pub const fn title(self) -> &'static str {
        use ErrorCode::*;
        match self {
            BadRequest => "Bad request",
            ValidationFailed => "Validation failed",
            Unauthenticated => "Not signed in",
            InvalidCredentials => "Wrong email or password",
            Forbidden => "Forbidden",
            ConsentRequired => "Consent required",
            AgeNotConfirmed => "Age not confirmed",
            NotFound => "Not found",
            EmailTaken => "Email already registered",
            InvalidState => "Invalid state",
            IdempotencyKeyReused => "Idempotency key reused",
            PayloadTooLarge => "Payload too large",
            UnsupportedMediaType => "Unsupported media type",
            AudioTooShort => "Recording too short",
            AudioTooLong => "Recording too long",
            AudioSilent => "No speech detected",
            AudioClipped => "Recording too loud",
            AudioUndecodable => "Recording could not be read",
            RateLimited => "Too many requests",
            ScoringUnavailable => "Scoring unavailable",
            ScoringTimeout => "Scoring timed out",
            Internal => "Internal error",
            QuotaExceeded => "Daily limit reached",
            PlanRequired => "Plan upgrade required",
            AsrUnavailable => "Speech recognition unavailable",
            TtsUnavailable => "Speech synthesis unavailable",
            ReauthRequired => "Sign in again",
        }
    }

    /// Learner-friendly explanation used for attempt failures.
    pub const fn learner_detail(self) -> &'static str {
        use ErrorCode::*;
        match self {
            AudioTooShort => "The recording was too short. Please say the whole phrase.",
            AudioTooLong => "The recording was too long. Please keep it under 30 seconds.",
            AudioSilent => "We could not hear any speech. Check your microphone and try again.",
            AudioClipped => "The recording was too loud. Move a little away from the microphone.",
            AudioUndecodable => "We could not read the recording. Please try again.",
            ScoringTimeout => "Scoring took too long. Please try again.",
            ScoringUnavailable => "Scoring is unavailable right now. Please try again in a moment.",
            PayloadTooLarge => "The recording is too large.",
            _ => "Something went wrong while scoring. Please try again.",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One field-level validation error (`#/components/schemas/FieldError`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// JSON Pointer into the request body.
    pub pointer: String,
    /// Field-level reason (`required`, `too_short`, `invalid_format`, ...).
    pub code: String,
    /// Human-readable explanation.
    pub detail: String,
}

/// Structured data of a `quota_exceeded` problem (`#/components/schemas/QuotaDetail`),
/// so clients can format the limit and the reset time in the learner's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaDetail {
    /// Which allowance ran out (`attempts`, `free_speech_seconds`, `conversation_turns`).
    pub kind: String,
    /// Units used today.
    pub used: u32,
    /// Units allowed per day.
    pub limit: u32,
    /// When the allowance resets (the next local midnight).
    #[serde(with = "time::serde::rfc3339")]
    pub resets_at: time::OffsetDateTime,
}

/// An error from a core operation, ready to become a problem+json response.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {}", detail.as_deref().unwrap_or(""))]
pub struct CoreError {
    /// Stable code.
    pub code: ErrorCode,
    /// Learner-safe explanation.
    pub detail: Option<String>,
    /// Field errors (validation only).
    pub errors: Vec<FieldError>,
    /// Seconds to wait (rate limits).
    pub retry_after_secs: Option<u64>,
    /// Limit, usage and reset time (`quota_exceeded` only).
    pub quota: Option<QuotaDetail>,
}

impl CoreError {
    /// An error with only a code.
    pub fn new(code: ErrorCode) -> Self {
        CoreError {
            code,
            detail: None,
            errors: Vec::new(),
            retry_after_secs: None,
            quota: None,
        }
    }

    /// An error with a detail message.
    pub fn with_detail(code: ErrorCode, detail: impl Into<String>) -> Self {
        CoreError {
            detail: Some(detail.into()),
            ..CoreError::new(code)
        }
    }

    /// `validation_failed` with field errors.
    pub fn validation(errors: Vec<FieldError>) -> Self {
        CoreError {
            errors,
            ..CoreError::new(ErrorCode::ValidationFailed)
        }
    }

    /// `validation_failed` for one field.
    pub fn field(pointer: &str, code: &str, detail: &str) -> Self {
        CoreError::validation(vec![FieldError {
            pointer: pointer.to_owned(),
            code: code.to_owned(),
            detail: detail.to_owned(),
        }])
    }

    /// `rate_limited` with `Retry-After`.
    pub fn rate_limited(retry_after_secs: u64) -> Self {
        CoreError {
            retry_after_secs: Some(retry_after_secs.max(1)),
            ..CoreError::new(ErrorCode::RateLimited)
        }
    }

    /// `internal`, logging the cause (never shown to the client).
    pub fn internal(cause: impl std::fmt::Display) -> Self {
        tracing::error!(error = %cause, "internal error");
        CoreError::new(ErrorCode::Internal)
    }
}

impl From<clearspeak_store::StoreError> for CoreError {
    fn from(e: clearspeak_store::StoreError) -> Self {
        CoreError::internal(e)
    }
}

impl From<sqlx::Error> for CoreError {
    fn from(e: sqlx::Error) -> Self {
        CoreError::internal(e)
    }
}

/// Result alias.
pub type CoreResult<T> = Result<T, CoreError>;

/// Collects field errors.
#[derive(Debug, Default)]
pub(crate) struct Validator {
    errors: Vec<FieldError>,
}

impl Validator {
    pub(crate) fn push(
        &mut self,
        pointer: impl Into<String>,
        code: &str,
        detail: impl Into<String>,
    ) {
        self.errors.push(FieldError {
            pointer: pointer.into(),
            code: code.to_owned(),
            detail: detail.into(),
        });
    }

    pub(crate) fn finish(self) -> CoreResult<()> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(CoreError::validation(self.errors))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip_and_match_serde() {
        for c in ErrorCode::ALL {
            assert_eq!(ErrorCode::parse(c.as_str()), Some(c));
            assert_eq!(
                serde_json::to_value(c).unwrap(),
                serde_json::Value::String(c.as_str().into())
            );
            assert!((400..600).contains(&c.http_status()));
        }
    }
}
