//! The read-speech scorer as the pipeline sees it.
//!
//! [`SegmentScorer`] is a port rather than a direct use of
//! `clearspeak_scoring::Scorer` because the scoring binary serves the
//! `FreeSpeech` gRPC service, so `clearspeak-scoring` depends on this crate and
//! this crate cannot depend back on it (cargo forbids the cycle). The scoring
//! binary implements the trait for its `Scorer` in a few lines; tests use fakes
//! or a real `Scorer` through a dev-dependency.

use clearspeak_domain::ScoringResult;
use uuid::Uuid;

/// One run of recognised words to score as read speech.
#[derive(Debug, Clone, Copy)]
pub struct SegmentRequest<'a> {
    /// Attempt id echoed into the result.
    pub attempt_id: Uuid,
    /// 16 kHz mono audio of the run (with a little padding).
    pub samples: &'a [f32],
    /// The run's words, space separated, each one that [`SegmentScorer::knows_word`] accepted.
    pub text: &'a str,
    /// Learner L1 code.
    pub l1: Option<&'a str>,
}

/// Why a segment could not be scored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SegmentError {
    /// The scorer refused the input (text it cannot plan, audio too short).
    /// The run's words become `alignment_failed` regions.
    #[error("segment rejected: {0}")]
    Rejected(String),
    /// The scorer failed (model error). The whole answer fails.
    #[error("segment scoring failed: {0}")]
    Failed(String),
}

/// The read-speech pipeline (G2P, alignment, GOP, MDD classifier, prosody).
pub trait SegmentScorer: Send + Sync + 'static {
    /// `ScoringResult.model_version` of the scorer.
    fn model_version(&self) -> String;
    /// True when the lexicon gives `word` (one normalised word) a pronunciation.
    fn knows_word(&self, word: &str) -> bool;
    /// Syllables of `word` (an ASR word as recognised) from the lexicon: the
    /// vowels of its first pronunciation. `None` when the lexicon has none;
    /// fluency then counts syllables from spelling. Defaults to `None`.
    fn syllables(&self, word: &str) -> Option<u32> {
        let _ = word;
        None
    }
    /// Score `request.text` against `request.samples`. The result has one word
    /// per word of `text`, times relative to `samples`.
    fn score_segment(&self, request: &SegmentRequest<'_>) -> Result<ScoringResult, SegmentError>;
}

/// Intelligibility estimate for a final result. Implemented for the P3-ML-2
/// `IntelligibilityModel` (`features_from_free` then `score`).
pub trait IntelligibilityHook: Send + Sync + 'static {
    /// Score a final result; `None` when it cannot.
    fn score(
        &self,
        result: &clearspeak_domain::FreeSpeechResult,
    ) -> Option<clearspeak_domain::IntelligibilityScore>;
}

impl IntelligibilityHook for clearspeak_intelligibility::IntelligibilityModel {
    fn score(
        &self,
        result: &clearspeak_domain::FreeSpeechResult,
    ) -> Option<clearspeak_domain::IntelligibilityScore> {
        Some(clearspeak_intelligibility::IntelligibilityModel::score(
            self,
            &clearspeak_intelligibility::features_from_free(result),
        ))
    }
}
