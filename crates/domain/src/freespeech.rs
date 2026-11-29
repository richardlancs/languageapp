//! Free-speech scoring contract (P3-ML-1): ASR words, per-word scores where
//! the pipeline is confident, and explicit "not scored" regions elsewhere.
//!
//! The pipeline never guesses: a word whose ASR confidence, alignment or audio
//! quality is too poor gets `score: None` and is covered by a
//! [`LowConfidenceRegion`]. `FreeSpeechResult` is stored in
//! `attempt_free_speech.result` (jsonb) and served by
//! `GET /v1/attempts/{id}/free-speech` (OpenAPI `FreeSpeechResult`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AudioQuality, IntelligibilityScore, ProsodyScore, ScoringResult, WordScore};

/// Words with ASR confidence below this are never scored.
pub const MIN_ASR_CONFIDENCE: f32 = 0.6;
/// Longest free-speech answer accepted, milliseconds (P3-BE-2 limit).
pub const MAX_FREE_SPEECH_MS: u32 = 90_000;

/// What the learner was asked to do. Matches OpenAPI `FreeSpeechTask`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreeSpeechTask {
    /// Describe a picture.
    PictureDescription,
    /// Answer an open question.
    OpenQuestion,
    /// Answer an interview question.
    InterviewAnswer,
    /// One learner turn of a conversation (P3-ENG-1).
    ConversationTurn,
}

/// One word from the ASR (`Asr` trait in `clearspeak-asr`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsrWord {
    /// Word as recognised (normalised spelling, no punctuation).
    pub text: String,
    /// Start, milliseconds from the start of the normalised audio.
    pub start_ms: u32,
    /// End, milliseconds.
    pub end_ms: u32,
    /// ASR confidence, 0.0 to 1.0 (mean token probability).
    pub confidence: f32,
}

/// An ASR transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsrTranscript {
    /// ASR model version, for example `whisper-large-v3-turbo-ggml`.
    pub model_version: String,
    /// Detected or forced language (`en`).
    pub language: String,
    /// Full text, punctuated.
    pub text: String,
    /// Words in order.
    pub words: Vec<AsrWord>,
    /// Audio duration, milliseconds.
    pub duration_ms: u32,
}

/// Why a stretch of speech was not scored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LowConfidenceReason {
    /// ASR word confidence below [`MIN_ASR_CONFIDENCE`].
    AsrConfidence,
    /// Forced alignment of the recognised words failed or was poor.
    AlignmentFailed,
    /// Noise, clipping or overlapping speech.
    AudioQuality,
    /// The word is not in the lexicon, so there are no expected phones.
    OutOfVocabulary,
    /// Not English, or no speech.
    NoSpeech,
}

/// A stretch of audio the pipeline refuses to give a verdict on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowConfidenceRegion {
    /// Start, milliseconds.
    pub start_ms: u32,
    /// End, milliseconds.
    pub end_ms: u32,
    /// First word index covered (into `FreeSpeechResult.words`).
    pub word_start: u32,
    /// One past the last word index covered.
    pub word_end: u32,
    /// Why.
    pub reason: LowConfidenceReason,
}

/// One recognised word, with its pronunciation score when it was scored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FreeSpeechWord {
    /// Word as recognised.
    pub text: String,
    /// Start, milliseconds.
    pub start_ms: u32,
    /// End, milliseconds.
    pub end_ms: u32,
    /// ASR confidence, 0.0 to 1.0.
    pub asr_confidence: f32,
    /// Read-speech score of the word (phones, stress); `None` = not scored.
    pub score: Option<WordScore>,
}

/// Fluency measures over the whole answer.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FluencyMetrics {
    /// Words per minute including pauses.
    pub speech_rate_wpm: f32,
    /// Syllables per second excluding pauses.
    pub articulation_rate_sps: f32,
    /// Silent pauses of at least 250 ms.
    pub pause_count: u32,
    /// Silent pauses of at least 1 s.
    pub long_pause_count: u32,
    /// Mean silent pause, milliseconds.
    pub mean_pause_ms: u32,
    /// Filled pauses ("um", "uh") the ASR reported.
    pub filled_pause_count: u32,
}

/// Result of scoring one free-speech answer (final or partial).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FreeSpeechResult {
    /// The attempt (a conversation turn's attempt for `ConversationTurn`).
    pub attempt_id: Uuid,
    /// Scoring pipeline version.
    pub model_version: String,
    /// ASR model version.
    pub asr_model_version: String,
    /// Task.
    pub task: FreeSpeechTask,
    /// Audio quality.
    pub audio_quality: AudioQuality,
    /// Audio covered, milliseconds (for a partial: up to the last processed segment).
    pub duration_ms: u32,
    /// Transcript text.
    pub transcript: String,
    /// Words in order.
    pub words: Vec<FreeSpeechWord>,
    /// Regions with no verdict, in time order, non-overlapping.
    pub low_confidence_regions: Vec<LowConfidenceRegion>,
    /// Prosody over the scored segments.
    pub prosody: Option<ProsodyScore>,
    /// Fluency.
    pub fluency: FluencyMetrics,
    /// Share of words that were scored, 0.0 to 1.0.
    pub scored_word_ratio: f32,
    /// Mean of the scored words' scores; `None` when nothing could be scored.
    pub overall_0_100: Option<u8>,
    /// Intelligibility (P3-ML-2); `None` on partials or when too little was scored.
    pub intelligibility: Option<IntelligibilityScore>,
    /// True for a streaming partial (P3-BE-2); the final result has `false`.
    pub is_partial: bool,
}

impl FreeSpeechResult {
    /// The scored words as a read-speech [`ScoringResult`], so the learner model
    /// (`clearspeak_engine::learner::extract_evidence`) and the coach can reuse
    /// their Phase 2 code. Unscored words are left out.
    pub fn to_scoring_result(&self) -> ScoringResult {
        ScoringResult {
            attempt_id: self.attempt_id,
            model_version: self.model_version.clone(),
            audio_quality: self.audio_quality,
            words: self.words.iter().filter_map(|w| w.score.clone()).collect(),
            prosody: self.prosody,
            overall_0_100: self.overall_0_100.unwrap_or(0),
            utterance_check: None,
            strictness: None,
        }
    }
}
