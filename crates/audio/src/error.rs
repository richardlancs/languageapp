//! Errors returned by [`crate::normalise`].

/// Why a recording was rejected. Each variant maps to one OpenAPI `ErrorCode` via [`AudioError::code`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AudioError {
    /// The bytes are not a decodable recording in a supported container/codec.
    #[error("audio could not be decoded: {0}")]
    Undecodable(String),
    /// The declared content type is not one we accept.
    #[error("unsupported media type: {0}")]
    UnsupportedMediaType(String),
    /// The upload exceeds the byte limit.
    #[error("payload of {size} bytes exceeds the {max} byte limit")]
    PayloadTooLarge {
        /// Size of the upload in bytes.
        size: usize,
        /// Configured maximum in bytes.
        max: usize,
    },
    /// The recording is longer than the duration limit.
    #[error("recording is {duration_ms} ms, longer than the {max_ms} ms limit")]
    TooLong {
        /// Duration of the recording in milliseconds (a lower bound if decoding stopped early).
        duration_ms: u32,
        /// Configured maximum in milliseconds.
        max_ms: u32,
    },
    /// Less speech than the minimum was found.
    #[error("only {speech_ms} ms of speech found, need at least {min_ms} ms")]
    TooShort {
        /// Detected speech duration in milliseconds.
        speech_ms: u32,
        /// Configured minimum in milliseconds.
        min_ms: u32,
    },
    /// No speech was detected (silence or steady noise).
    #[error("no speech detected")]
    Silent,
    /// Too many samples sit at full scale.
    #[error("{:.1}% of samples are clipped", fraction * 100.0)]
    Clipped {
        /// Fraction of samples near full scale, 0 to 1.
        fraction: f32,
    },
}

impl AudioError {
    /// The OpenAPI `ErrorCode` string for this error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Undecodable(_) => "audio_undecodable",
            Self::UnsupportedMediaType(_) => "unsupported_media_type",
            Self::PayloadTooLarge { .. } => "payload_too_large",
            Self::TooLong { .. } => "audio_too_long",
            Self::TooShort { .. } => "audio_too_short",
            Self::Silent => "audio_silent",
            Self::Clipped { .. } => "audio_clipped",
        }
    }

    /// The HTTP status the gateway should use: 413, 415, or 422.
    pub fn http_status(&self) -> u16 {
        match self {
            Self::PayloadTooLarge { .. } => 413,
            Self::UnsupportedMediaType(_) => 415,
            _ => 422,
        }
    }
}
