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
    AttemptStatus, CoachDelta, CoachMessage, ConversationStatus, FeedbackTip, FreeSpeechResult,
    FreeSpeechTask, ProsodyDetail, ScoringResult,
};
use time::OffsetDateTime;
use tokio::sync::mpsc;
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

    /// Like [`AudioNormaliser::normalise`] with another duration limit (free-speech
    /// prompts accept 90 s). The default ignores the limit.
    fn normalise_max(
        &self,
        bytes: &[u8],
        content_type: &str,
        _max_duration_ms: u32,
    ) -> Result<NormalisedAudio, AudioRejection> {
        self.normalise(bytes, content_type)
    }

    /// Like [`AudioNormaliser::normalise_max`] with another minimum amount of speech: a
    /// single word is short, so it needs less than a sentence (see
    /// `validate::min_speech_ms`). The default ignores the minimum.
    fn normalise_limits(
        &self,
        bytes: &[u8],
        content_type: &str,
        max_duration_ms: u32,
        _min_speech_ms: u32,
    ) -> Result<NormalisedAudio, AudioRejection> {
        self.normalise_max(bytes, content_type, max_duration_ms)
    }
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
    /// Phase 5A verdict strictness; `None` = the scorer default.
    pub strictness: Option<clearspeak_domain::Strictness>,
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
    /// Speech recognition is off or its model is missing (`asr_unavailable`, Phase 3).
    AsrUnavailable(String),
}

impl ScoringFailure {
    /// The attempt failure code.
    pub fn code(&self) -> ErrorCode {
        match self {
            ScoringFailure::Timeout => ErrorCode::ScoringTimeout,
            ScoringFailure::Unavailable(_) => ErrorCode::ScoringUnavailable,
            ScoringFailure::InvalidResponse(_) => ErrorCode::Internal,
            ScoringFailure::AsrUnavailable(_) => ErrorCode::AsrUnavailable,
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
    /// `stream.partial` (Phase 3): a partial free-speech result of a streamed answer.
    StreamPartial {
        /// Client stream ID.
        stream_id: Uuid,
        /// The partial result.
        result: Box<FreeSpeechResult>,
    },
    /// `free_speech.result` (Phase 3): the final free-speech result and tips.
    FreeSpeechResult {
        /// Attempt.
        attempt_id: Uuid,
        /// Stream it came from (`None` for uploads).
        stream_id: Option<Uuid>,
        /// The result.
        result: Box<FreeSpeechResult>,
        /// The tips.
        feedback: Vec<FeedbackTip>,
    },
    /// `conversation.turn` (Phase 3): a new or updated turn (already rendered as the
    /// OpenAPI `ConversationTurn`).
    ConversationTurn {
        /// Conversation.
        conversation_id: Uuid,
        /// The turn as JSON (`ConversationTurn` schema).
        turn: serde_json::Value,
    },
    /// `conversation.status` (Phase 3).
    ConversationStatus {
        /// Conversation.
        conversation_id: Uuid,
        /// New status.
        status: ConversationStatus,
    },
    /// `error` for a streamed answer (Phase 3), for example a failure after `stream.ack`.
    StreamError {
        /// Stable code.
        code: ErrorCode,
        /// Learner-safe detail.
        detail: String,
    },
}

/// Delivers attempt updates to a user's live connections (the WebSocket hub).
pub trait AttemptNotifier: Send + Sync + 'static {
    /// Fire and forget.
    fn notify(&self, user_id: Uuid, update: AttemptUpdate);
}

// ---------------------------------------------------------------------------
// Phase 3 ports
// ---------------------------------------------------------------------------

/// What the free-speech service needs to know about one answer
/// (`clearspeak.freespeech.v1.StreamConfig` / `FreeSpeechRequest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeSpeechConfig {
    /// Attempt ID (idempotency key).
    pub attempt_id: Uuid,
    /// Task.
    pub task: FreeSpeechTask,
    /// Learner L1.
    pub l1: Option<String>,
    /// `us` or `uk`.
    pub target_accent: String,
    /// Prompt text or scenario words to bias the ASR (no PII).
    pub hint: Option<String>,
    /// Hard stop.
    pub max_duration_ms: u32,
}

/// Audio sent into an open free-speech stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamChunk {
    /// 16 kHz mono PCM16 little-endian, at most 64 KiB.
    Pcm(Vec<u8>),
    /// End of speech: the service finishes and sends the final result.
    End,
}

/// One message from an open free-speech stream.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamUpdate {
    /// A partial result (words and regions only grow).
    Partial {
        /// The result so far (`is_partial = true`).
        result: Box<FreeSpeechResult>,
        /// Audio consumed by the service so far.
        processed_ms: u32,
    },
    /// The final result; the stream ends after it.
    Final {
        /// The result.
        result: Box<FreeSpeechResult>,
        /// Audio consumed.
        processed_ms: u32,
    },
}

/// An open free-speech stream. Dropping `audio` without sending
/// [`StreamChunk::End`] cancels it.
#[derive(Debug)]
pub struct FreeSpeechStream {
    /// Audio in (bounded: a full channel is backpressure).
    pub audio: mpsc::Sender<StreamChunk>,
    /// Updates out; closes after the final result or an error.
    pub updates: mpsc::Receiver<Result<StreamUpdate, ScoringFailure>>,
}

/// The free-speech scoring service (gRPC `clearspeak.freespeech.v1.FreeSpeech`).
#[async_trait::async_trait]
pub trait FreeSpeechService: Send + Sync + 'static {
    /// Open a streaming session (`StreamFreeSpeech`).
    async fn open(&self, config: FreeSpeechConfig) -> Result<FreeSpeechStream, ScoringFailure>;
    /// Score a whole recording (`ScoreFreeSpeech`, uploaded answers).
    async fn score(
        &self,
        config: FreeSpeechConfig,
        pcm16: Vec<u8>,
    ) -> Result<FreeSpeechResult, ScoringFailure>;
}
