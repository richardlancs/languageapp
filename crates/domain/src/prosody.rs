//! Prosody detail for visuals (P2-ML-1 to P2-FE-2): pitch contour and
//! per-syllable measurements. Kept out of `ScoringResult` (which stays small);
//! served by `GET /v1/attempts/{attempt_id}/prosody`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Stress;

/// Pitch contour and syllable prosody of one attempt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProsodyDetail {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Prosody model/pipeline version.
    pub model_version: String,
    /// Spacing of the F0 samples, in milliseconds.
    pub frame_ms: u16,
    /// Learner F0 in Hz every `frame_ms` from 0 ms; `None` = unvoiced.
    pub learner_f0_hz: Vec<Option<f32>>,
    /// Reference F0 time-warped onto the learner's frames (same length), if there is reference audio.
    pub reference_f0_hz: Option<Vec<Option<f32>>>,
    /// Syllables in utterance order.
    pub syllables: Vec<SyllableProsody>,
    /// Sentence (nuclear) stress, for items marked with it.
    pub nuclear_stress: Option<NuclearStress>,
}

/// Measurements for one syllable.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SyllableProsody {
    /// Index into `ScoringResult.words`.
    pub word_index: u32,
    /// Syllable index within the word, from 0.
    pub syllable_index: u8,
    /// Start in milliseconds.
    pub start_ms: u32,
    /// End in milliseconds.
    pub end_ms: u32,
    /// Lexicon stress of the syllable (serialised as 0, 1 or 2).
    pub expected_stress: Stress,
    /// Relative prominence within the word, 0.0 to 1.0 (duration, energy, F0).
    pub prominence: f32,
    /// True if detected as the word's primary stress.
    pub detected_primary: bool,
}

/// Sentence-stress verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NuclearStress {
    /// Word that should carry nuclear stress.
    pub expected_word_index: u32,
    /// Word detected as carrying it.
    pub detected_word_index: Option<u32>,
    /// True if they match.
    pub correct: bool,
}
