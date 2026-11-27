//! `ScoringResult`: the scoring -> backend -> engine contract.
//!
//! Field names and shapes match `docs/02-system-architecture.md` ("Shared
//! contracts", item 1) and `#/components/schemas/ScoringResult` in
//! `openapi/openapi.yaml`. Changing anything here is a contract change.
//! `Option` fields serialise as `null` (never omitted).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DomainError, Phoneme};

/// Result of scoring one attempt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoringResult {
    /// The attempt this result belongs to.
    pub attempt_id: Uuid,
    /// Version string of the scoring pipeline/models that produced it.
    pub model_version: String,
    /// Input audio quality measurements.
    pub audio_quality: AudioQuality,
    /// Per-word scores, in utterance order.
    pub words: Vec<WordScore>,
    /// Prosody scores (Phase 2; `null` until then).
    pub prosody: Option<ProsodyScore>,
    /// Overall score, 0 to 100.
    pub overall_0_100: u8,
}

/// Audio quality measurements.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioQuality {
    /// Estimated signal-to-noise ratio in dB.
    pub snr_db: f32,
    /// True if the signal clipped.
    pub clipped: bool,
    /// True if there was too little speech to score.
    pub too_short: bool,
}

/// Score for one word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordScore {
    /// The word as written in the item text.
    pub text: String,
    /// Start time in milliseconds from the start of the normalised audio.
    pub start_ms: u32,
    /// End time in milliseconds.
    pub end_ms: u32,
    /// Word score, 0 to 100.
    pub score_0_100: u8,
    /// Lexical stress result (Phase 2; `null` until then).
    pub stress: Option<StressScore>,
    /// Per-phone scores, in order.
    pub phones: Vec<PhoneScore>,
}

/// Lexical stress result for one word (Phase 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StressScore {
    /// Zero-based index of the syllable that should carry primary stress.
    pub expected_syllable: u8,
    /// Zero-based index of the syllable detected as stressed.
    pub detected_syllable: u8,
    /// True if they match.
    pub correct: bool,
}

/// Score for one phone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhoneScore {
    /// The phone the learner was expected to say (from the item transcription).
    pub expected: Phoneme,
    /// The phone recognised; `None` means it was deleted.
    pub recognized: Option<Phoneme>,
    /// Start time in milliseconds.
    pub start_ms: u32,
    /// End time in milliseconds.
    pub end_ms: u32,
    /// Goodness of pronunciation (model-specific scale).
    pub gop: f32,
    /// Phone score, 0 to 100.
    pub score_0_100: u8,
    /// Error classification; `None` means no error.
    pub error: Option<PhoneError>,
    /// Confidence in the verdict, 0.0 to 1.0. Below the UI threshold the client
    /// shows no verdict.
    pub confidence: f32,
}

/// Kind of pronunciation error on a phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneError {
    /// A different phone was produced.
    Substitution,
    /// The phone was missing.
    Deletion,
    /// An extra phone was produced.
    Insertion,
    /// The right phone, badly produced.
    Distortion,
}

/// Prosody scores (Phase 2). PROVISIONAL: the shape will be finalised in
/// P2-ML-1 and is expected to grow; consumers must tolerate `null`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProsodyScore {
    /// Overall prosody score, 0 to 100.
    pub score_0_100: u8,
    /// Normalised pairwise variability index for vowel durations, if computed.
    pub rhythm_npvi: Option<f32>,
    /// Intonation contour score, 0 to 100, if computed.
    pub intonation_0_100: Option<u8>,
}

fn check_score(field: &'static str, v: u8) -> Result<(), DomainError> {
    if v > 100 {
        return Err(DomainError::InvalidScoringResult(format!(
            "{field} = {v} is above 100"
        )));
    }
    Ok(())
}

fn check_span(field: &'static str, start: u32, end: u32) -> Result<(), DomainError> {
    if end < start {
        return Err(DomainError::InvalidScoringResult(format!(
            "{field}: end_ms {end} < start_ms {start}"
        )));
    }
    Ok(())
}

impl ScoringResult {
    /// Check invariants that the type system cannot express: scores within
    /// 0..=100, time spans ordered, confidence within 0.0..=1.0.
    pub fn validate(&self) -> Result<(), DomainError> {
        check_score("overall_0_100", self.overall_0_100)?;
        if let Some(p) = &self.prosody {
            check_score("prosody.score_0_100", p.score_0_100)?;
            if let Some(i) = p.intonation_0_100 {
                check_score("prosody.intonation_0_100", i)?;
            }
        }
        for w in &self.words {
            check_score("word.score_0_100", w.score_0_100)?;
            check_span("word", w.start_ms, w.end_ms)?;
            for p in &w.phones {
                check_score("phone.score_0_100", p.score_0_100)?;
                check_span("phone", p.start_ms, p.end_ms)?;
                if !(0.0..=1.0).contains(&p.confidence) {
                    return Err(DomainError::InvalidScoringResult(format!(
                        "phone.confidence = {} is outside 0..=1",
                        p.confidence
                    )));
                }
                if !p.gop.is_finite() {
                    return Err(DomainError::InvalidScoringResult(
                        "phone.gop is not finite".to_owned(),
                    ));
                }
            }
        }
        Ok(())
    }
}
