//! Ports: the narrow interfaces core needs from other teams' crates.
//!
//! Each is a trait so the services can be tested now with fakes ([`crate::fakes`])
//! and the lead can swap in `clearspeak-audio`, `clearspeak-blobstore`,
//! `clearspeak-engine` and the scoring gRPC client behind thin adapters
//! (see `crates/api-gateway/src/adapters.rs`).

use std::collections::BTreeMap;
use std::time::Duration;

use bytes::Bytes;
use clearspeak_domain::{
    AttemptStatus, CoachDelta, CoachMessage, FeedbackTip, ProsodyDetail, ScoringResult,
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::ErrorCode;
use crate::views::AttemptFailure;

/// Audio after decode + normalisation (mirror of `clearspeak_audio::NormalisedAudio`).
#[derive(Debug, Clone)]
pub struct NormalisedAudio {
    /// Duration of the normalised audio.
    pub duration_ms: u32,
    /// 16 kHz mono PCM16 WAV file (stored as `normalised.wav`).
    pub wav: Vec<u8>,
    /// Raw 16 kHz mono PCM16 little-endian samples (sent to scoring).
    pub pcm16: Vec<u8>,
}

/// Why audio was refused. `code` is one of the `audio_*` codes,
/// `unsupported_media_type` or `payload_too_large`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioRejection {
    /// Stable code.
    pub code: ErrorCode,
    /// Learner-safe detail.
    pub detail: String,
}

/// `clearspeak_audio::normalise` behind a trait. CPU-bound; core runs it on the
/// blocking pool.
pub trait AudioNormaliser: Send + Sync + 'static {
    /// Decode, validate and normalise one upload.
    fn normalise(
        &self,
        bytes: &[u8],
        content_type: &str,
    ) -> Result<NormalisedAudio, AudioRejection>;
}

/// A blob-store failure (logged, surfaced as `internal`).
#[derive(Debug, Clone)]
pub struct BlobError(pub String);

impl std::fmt::Display for BlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "blob store: {}", self.0)
    }
}

/// A presigned PUT for the browser.
#[derive(Debug, Clone)]
pub struct PresignedPut {
    /// URL to PUT to.
    pub url: String,
    /// Headers the client must send.
    pub headers: BTreeMap<String, String>,
    /// Expiry.
    pub expires_at: OffsetDateTime,
}

/// The subset of `clearspeak_blobstore::BlobStore` core needs.
#[async_trait::async_trait]
pub trait BlobStore: Send + Sync + 'static {
    /// Store an object.
    async fn put(&self, key: &str, bytes: Bytes, content_type: &str) -> Result<(), BlobError>;
    /// Fetch an object (`None` if missing).
    async fn get(&self, key: &str) -> Result<Option<Bytes>, BlobError>;
    /// Size in bytes of an object (`None` if missing) without downloading it. The default
    /// downloads; adapters override it with a metadata request.
    async fn head(&self, key: &str) -> Result<Option<u64>, BlobError> {
        Ok(self.get(key).await?.map(|b| b.len() as u64))
    }
    /// Presign a PUT of at most `max_bytes` with this content type.
    async fn presign_put(
        &self,
        key: &str,
        content_type: &str,
        max_bytes: u64,
        ttl: Duration,
    ) -> Result<PresignedPut, BlobError>;
    /// Presign a GET.
    async fn presign_get(&self, key: &str, ttl: Duration) -> Result<String, BlobError>;
    /// Delete an object (missing objects are not an error).
    async fn delete(&self, key: &str) -> Result<(), BlobError>;
}

/// What scoring needs to know about one attempt.
#[derive(Debug, Clone)]
pub struct ScoreInput {
    /// Attempt ID (idempotency key).
    pub attempt_id: Uuid,
    /// Item text.
    pub target_text: String,
    /// Item kind (wire string).
    pub item_kind: String,
    /// Human-reviewed ARPAbet transcription of the item.
    pub item_phones: String,
    /// Expected pronunciation per word for the learner's accent (`(word, phones)`),
    /// from `items.meta.words`. Empty means "use the lexicon".
    pub expected: Vec<(String, Vec<String>)>,
    /// Learner L1.
    pub l1: Option<String>,
    /// `us` or `uk`.
    pub target_accent: String,
    /// 16 kHz mono PCM16 LE.
    pub pcm16: Vec<u8>,
    /// Reference-bucket key of the item's recording for the learner's accent
    /// (`item_audio.storage_key`), for intonation. `None` = no reference.
    pub reference_audio_key: Option<String>,
    /// Word indices carrying sentence stress (`items.meta.sentence_stress`).
    pub sentence_stress: Vec<u32>,
}

/// Why scoring failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoringFailure {
    /// Deadline exceeded (`scoring_timeout`).
    Timeout,
    /// Service unreachable or erroring (`scoring_unavailable`).
    Unavailable(String),
    /// The service answered with something unusable (`internal`).
    InvalidResponse(String),
}

impl ScoringFailure {
    /// The attempt failure code.
    pub fn code(&self) -> ErrorCode {
        match self {
            ScoringFailure::Timeout => ErrorCode::ScoringTimeout,
            ScoringFailure::Unavailable(_) => ErrorCode::ScoringUnavailable,
            ScoringFailure::InvalidResponse(_) => ErrorCode::Internal,
        }
    }
}

/// The scoring service (gRPC `clearspeak.scoring.v1.Scoring/Score`).
#[async_trait::async_trait]
pub trait Scorer: Send + Sync + 'static {
    /// Score one attempt. Implementations set their own deadline; core also
    /// enforces `CoreConfig::scoring_timeout` around the call.
    async fn score(&self, input: ScoreInput) -> Result<ScoringResult, ScoringFailure>;

    /// Score one attempt and return the prosody detail too (P2-ML-1). The default
    /// calls [`Scorer::score`] and returns no detail; scorers that produce
    /// `ScoringResult.prosody_detail` override it.
    async fn score_detailed(
        &self,
        input: ScoreInput,
    ) -> Result<(ScoringResult, Option<ProsodyDetail>), ScoringFailure> {
        Ok((self.score(input).await?, None))
    }
}

/// `clearspeak_engine::FeedbackComposer::compose` behind a trait.
pub trait FeedbackComposer: Send + Sync + 'static {
    /// Learner-facing tips for a result.
    fn compose(&self, result: &ScoringResult, l1: Option<&str>, ui_lang: &str) -> Vec<FeedbackTip>;
}

/// A change pushed to the learner's WebSocket connections.
#[derive(Debug, Clone, PartialEq)]
pub enum AttemptUpdate {
    /// `attempt.status`.
    Status {
        /// Attempt.
        attempt_id: Uuid,
        /// New status.
        status: AttemptStatus,
        /// Set when failed.
        failure: Option<AttemptFailure>,
    },
    /// `attempt.result`.
    Result {
        /// Attempt.
        attempt_id: Uuid,
        /// The scores.
        result: Box<ScoringResult>,
        /// The tips.
        feedback: Vec<FeedbackTip>,
    },
    /// `coach.delta`: a piece of the coach text (sent after `attempt.result`).
    CoachDelta(CoachDelta),
    /// `coach.done`: the final coach text.
    CoachDone(CoachMessage),
}

/// Delivers attempt updates to a user's live connections (the WebSocket hub).
pub trait AttemptNotifier: Send + Sync + 'static {
    /// Fire and forget.
    fn notify(&self, user_id: Uuid, update: AttemptUpdate);
}
