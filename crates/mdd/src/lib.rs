//! Mispronunciation detection and diagnosis (P1-ML-2).
//!
//! The scoring service (`crates/scoring`) computes [`PhoneFeatures`] for every
//! expected phone after forced alignment, and asks a [`Classifier`] for a
//! [`Verdict`]. This file is the frozen Phase 1 interface (see
//! `docs/phase1-plan.md`, interface 4). The `phase1/mdd` branch owns the
//! trained model behind it; [`Classifier::threshold_baseline`] reproduces the
//! Phase 0 GOP-threshold behaviour so scoring works before a model exists.

#![forbid(unsafe_code)]

use std::path::Path;

use clearspeak_domain::{PhoneError, Phoneme};

/// GOP threshold picked in the Phase 0 bake-off (`ml/reports/p0-bakeoff.md`, model A).
pub const BASELINE_GOP_THRESHOLD: f32 = -7.13;

/// Features for one expected phone, computed by the scoring service.
#[derive(Debug, Clone, PartialEq)]
pub struct PhoneFeatures {
    /// The canonical (expected) phone.
    pub expected: Phoneme,
    /// Previous expected phone in the utterance, if any (crosses word boundaries).
    pub prev: Option<Phoneme>,
    /// Next expected phone in the utterance, if any.
    pub next: Option<Phoneme>,
    /// Goodness of pronunciation, exactly as `ml/bakeoff/gop_eval.py` defines it:
    /// over the frames that CTC forced alignment assigns to this phone, the mean of
    /// `log_softmax(logits)[expected_token] - max_over_vocab(log_softmax(logits))`.
    /// The expected token is the espeak token from `gop_eval.py::token` (AH and ER
    /// pick their token by stress digit). 0 is best, more negative is worse.
    pub gop: f32,
    /// For each of the 39 phones in `Phoneme::ALL` order: the mean over the same
    /// frames of the full-vocabulary `log_softmax` value of that phone's token.
    /// AH uses logsumexp of `ə` and `ʌ`; ER uses logsumexp of `ɚ` and `ɜː`.
    /// No renormalisation; blank and non-English tokens are simply not listed.
    /// Input audio is normalised to zero mean, unit variance before the model,
    /// as the Hugging Face processor does.
    pub mean_log_posteriors: [f32; 39],
    /// Aligned duration in milliseconds (0 if the aligner gave the phone no frames).
    pub duration_ms: u32,
    /// Number of acoustic frames (20 ms each for wav2vec2) in the segment.
    pub frames: u32,
    /// Position of the phone within its word: 0-based index and word length.
    pub index_in_word: u8,
    /// Number of phones in the word.
    pub word_len: u8,
    /// Lexical stress of the expected vowel (0, 1, 2) or `None` for consonants.
    pub stress: Option<u8>,
}

/// The classifier's decision for one expected phone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Verdict {
    /// `None` when the phone is judged correct.
    pub error: Option<PhoneError>,
    /// The phone the learner most likely produced; `None` means deleted.
    pub recognized: Option<Phoneme>,
    /// Probability that the phone is mispronounced, 0 to 1.
    pub p_error: f32,
    /// How sure the classifier is of this verdict, 0 to 1. Below the UI
    /// threshold the learner sees no verdict for the phone.
    pub confidence: f32,
}

/// Errors loading a classifier model.
#[derive(Debug, thiserror::Error)]
pub enum MddError {
    /// The model file could not be read.
    #[error("cannot read classifier model {path}: {source}")]
    Io {
        /// Path that failed.
        path: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// The model file is not a valid classifier model.
    #[error("invalid classifier model: {0}")]
    Invalid(String),
}

/// A mispronunciation classifier.
#[derive(Debug, Clone)]
pub struct Classifier {
    kind: Kind,
}

#[derive(Debug, Clone)]
enum Kind {
    Threshold { gop_threshold: f32 },
}

impl Classifier {
    /// The Phase 0 baseline: flag a phone when GOP is below [`BASELINE_GOP_THRESHOLD`].
    pub fn threshold_baseline() -> Self {
        Self {
            kind: Kind::Threshold {
                gop_threshold: BASELINE_GOP_THRESHOLD,
            },
        }
    }

    /// Load a trained classifier from `path` (format owned by `phase1/mdd`).
    pub fn load(path: &Path) -> Result<Self, MddError> {
        let _ = std::fs::metadata(path).map_err(|source| MddError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Err(MddError::Invalid(
            "trained classifier not implemented yet".into(),
        ))
    }

    /// A short identifier for `ScoringResult.model_version`.
    pub fn version(&self) -> String {
        match self.kind {
            Kind::Threshold { .. } => "mdd-threshold-p0".into(),
        }
    }

    /// Classify one expected phone. `l1` is the learner's first language code
    /// (`zh`, `yue`, `ja`, `ko`, `vi`, `hi`) when known.
    pub fn classify(&self, f: &PhoneFeatures, _l1: Option<&str>) -> Verdict {
        match self.kind {
            Kind::Threshold { gop_threshold } => {
                let best = best_phone(&f.mean_log_posteriors);
                if f.frames == 0 {
                    return Verdict {
                        error: Some(PhoneError::Deletion),
                        recognized: None,
                        p_error: 0.9,
                        confidence: 0.6,
                    };
                }
                let p_error = 1.0 / (1.0 + (f.gop - gop_threshold).exp());
                let wrong = f.gop < gop_threshold;
                let error = match (wrong, best) {
                    (false, _) => None,
                    (true, Some(b)) if b != f.expected => Some(PhoneError::Substitution),
                    (true, _) => Some(PhoneError::Distortion),
                };
                let recognized = if wrong {
                    best.or(Some(f.expected))
                } else {
                    Some(f.expected)
                };
                let confidence = (2.0 * (p_error - 0.5)).abs().clamp(0.0, 1.0);
                Verdict {
                    error,
                    recognized,
                    p_error,
                    confidence,
                }
            }
        }
    }
}

fn best_phone(lp: &[f32; 39]) -> Option<Phoneme> {
    lp.iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| Phoneme::ALL[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feats(gop: f32, best: Phoneme) -> PhoneFeatures {
        let mut lp = [-20.0f32; 39];
        let i = Phoneme::ALL.iter().position(|p| *p == best).unwrap();
        lp[i] = -0.1;
        PhoneFeatures {
            expected: Phoneme::ALL[0],
            prev: None,
            next: None,
            gop,
            mean_log_posteriors: lp,
            duration_ms: 80,
            frames: 4,
            index_in_word: 0,
            word_len: 3,
            stress: None,
        }
    }

    #[test]
    fn baseline_accepts_good_gop() {
        let v = Classifier::threshold_baseline().classify(&feats(-0.5, Phoneme::ALL[0]), None);
        assert_eq!(v.error, None);
    }

    #[test]
    fn baseline_flags_substitution() {
        let v = Classifier::threshold_baseline().classify(&feats(-10.0, Phoneme::ALL[5]), None);
        assert_eq!(v.error, Some(PhoneError::Substitution));
        assert_eq!(v.recognized, Some(Phoneme::ALL[5]));
    }
}
