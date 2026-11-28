//! Intelligibility score contract (P3-ML-2): one calibrated 0-100 number per
//! answer. Until a listener panel exists the model is calibrated against the
//! speechocean762 human sentence scores (`calibration: so762_proxy`).

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// What the score was calibrated against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntelligibilityCalibration {
    /// speechocean762 sentence-level human `total`/`accuracy` scores (proxy).
    So762Proxy,
    /// A listener panel (transcription accuracy and ratings). Not available yet.
    ListenerPanel,
}

/// Features the intelligibility model reads (all from scoring output).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct IntelligibilityFeatures {
    /// Share of confident phone verdicts without an error, 0.0 to 1.0.
    pub phone_accuracy: f32,
    /// Errors weighted by functional load, per phone (lower is better).
    pub weighted_error_load: f32,
    /// Share of words with score of at least 60, 0.0 to 1.0.
    pub word_accuracy: f32,
    /// Lexical stress accuracy, 0.0 to 1.0, when polysyllables were scored.
    pub stress_accuracy: Option<f32>,
    /// Prosody score, 0 to 100.
    pub prosody_0_100: Option<f32>,
    /// Speech rate, words per minute (free speech only).
    pub speech_rate_wpm: Option<f32>,
    /// Pause time over total time, 0.0 to 1.0 (free speech only).
    pub pause_ratio: Option<f32>,
    /// Share of words scored, 0.0 to 1.0 (1.0 for read speech).
    pub scored_ratio: f32,
    /// Signal-to-noise ratio, dB.
    pub snr_db: f32,
}

/// A calibrated intelligibility estimate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntelligibilityScore {
    /// Point estimate, 0 to 100.
    pub score_0_100: u8,
    /// Lower end of the 80% interval.
    pub ci_low_0_100: u8,
    /// Upper end of the 80% interval.
    pub ci_high_0_100: u8,
    /// Model version, for example `intel-v0.1.0-so762`.
    pub model_version: String,
    /// Calibration target.
    pub calibration: IntelligibilityCalibration,
    /// False when too little was scored for a stable number (the UI shows no number).
    pub reliable: bool,
}

/// One point of the intelligibility trend (dashboard, weekly report).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntelligibilityPoint {
    /// Day in the learner's time zone, `YYYY-MM-DD`.
    pub day: String,
    /// Mean reliable score that day.
    pub score_0_100: u8,
    /// Reliable scores that day.
    pub answers: u32,
    /// Latest answer time that day.
    #[serde(with = "time::serde::rfc3339")]
    pub last_at: OffsetDateTime,
}
