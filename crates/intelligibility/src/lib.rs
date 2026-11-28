//! Intelligibility score (P3-ML-2): [`IntelligibilityFeatures`] from scoring
//! output to one calibrated 0-100 [`IntelligibilityScore`].
//!
//! The model is a small linear model plus a monotone calibration curve, fitted
//! offline in `ml/intelligibility/` and shipped as JSON ([`IntelligibilityModel::load`]).
//! No listener panel exists yet: the first calibration target is the
//! speechocean762 sentence-level human `total` score (0-10, scaled to 0-100),
//! so `calibration` is `so762_proxy`. [`IntelligibilityModel::baseline`] is an
//! unfitted placeholder that keeps the API usable before the first fit.

#![forbid(unsafe_code)]

use std::path::Path;

use clearspeak_domain::{
    IntelligibilityCalibration, IntelligibilityFeatures, IntelligibilityScore,
};
use serde::{Deserialize, Serialize};

/// Env var with the model JSON path.
pub const ENV_INTELLIGIBILITY_MODEL: &str = "INTELLIGIBILITY_MODEL_PATH";
/// Version of [`IntelligibilityModel::baseline`].
pub const BASELINE_VERSION: &str = "intel-v0-baseline";

/// Model load failures.
#[derive(Debug, thiserror::Error)]
pub enum IntelligibilityError {
    /// File unreadable.
    #[error("read {path}: {source}")]
    Io {
        /// Path.
        path: String,
        /// Cause.
        source: std::io::Error,
    },
    /// Not a model JSON.
    #[error("parse model: {0}")]
    Parse(#[from] serde_json::Error),
}

/// Linear weights over the features (missing optional features use their mean).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Weights {
    /// Intercept.
    pub intercept: f32,
    /// `phone_accuracy`.
    pub phone_accuracy: f32,
    /// `weighted_error_load`.
    pub weighted_error_load: f32,
    /// `word_accuracy`.
    pub word_accuracy: f32,
    /// `stress_accuracy`.
    pub stress_accuracy: f32,
    /// `prosody_0_100 / 100`.
    pub prosody: f32,
    /// `speech_rate_wpm / 100`.
    pub speech_rate: f32,
    /// `pause_ratio`.
    pub pause_ratio: f32,
}

/// A fitted model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntelligibilityModel {
    /// Version, for example `intel-v0.1.0-so762`.
    pub version: String,
    /// Calibration target.
    pub calibration: IntelligibilityCalibration,
    /// Weights (raw output is on the 0-100 scale before calibration).
    pub weights: Weights,
    /// Monotone calibration knots `(raw, calibrated)`, sorted by raw; empty = identity.
    pub calibration_knots: Vec<(f32, f32)>,
    /// Residual standard deviation on held-out data, points (sets the interval).
    pub residual_sd: f32,
    /// Below this `scored_ratio` the score is marked unreliable.
    pub min_scored_ratio: f32,
}

impl IntelligibilityModel {
    /// Unfitted placeholder: mostly phone accuracy, wide interval.
    pub fn baseline() -> Self {
        Self {
            version: BASELINE_VERSION.into(),
            calibration: IntelligibilityCalibration::So762Proxy,
            weights: Weights {
                intercept: 0.0,
                phone_accuracy: 70.0,
                weighted_error_load: -10.0,
                word_accuracy: 20.0,
                stress_accuracy: 5.0,
                prosody: 5.0,
                speech_rate: 0.0,
                pause_ratio: 0.0,
            },
            calibration_knots: Vec::new(),
            residual_sd: 15.0,
            min_scored_ratio: 0.5,
        }
    }

    /// Load a fitted model from JSON.
    pub fn load(path: &Path) -> Result<Self, IntelligibilityError> {
        let text = std::fs::read_to_string(path).map_err(|source| IntelligibilityError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(serde_json::from_str(&text)?)
    }

    /// Score one answer.
    pub fn score(&self, f: &IntelligibilityFeatures) -> IntelligibilityScore {
        let w = &self.weights;
        let raw = w.intercept
            + w.phone_accuracy * f.phone_accuracy
            + w.weighted_error_load * f.weighted_error_load
            + w.word_accuracy * f.word_accuracy
            + w.stress_accuracy * f.stress_accuracy.unwrap_or(f.phone_accuracy)
            + w.prosody * f.prosody_0_100.unwrap_or(70.0) / 100.0
            + w.speech_rate * f.speech_rate_wpm.unwrap_or(120.0) / 100.0
            + w.pause_ratio * f.pause_ratio.unwrap_or(0.2);
        let cal = calibrate(&self.calibration_knots, raw).clamp(0.0, 100.0);
        // 80% interval, widened when little was scored.
        let half = 1.2816 * self.residual_sd / f.scored_ratio.clamp(0.25, 1.0).sqrt();
        let to_u8 = |v: f32| v.round().clamp(0.0, 100.0) as u8;
        IntelligibilityScore {
            score_0_100: to_u8(cal),
            ci_low_0_100: to_u8(cal - half),
            ci_high_0_100: to_u8(cal + half),
            model_version: self.version.clone(),
            calibration: self.calibration,
            reliable: f.scored_ratio >= self.min_scored_ratio,
        }
    }
}

fn calibrate(knots: &[(f32, f32)], raw: f32) -> f32 {
    match knots {
        [] => raw,
        [(_, y)] => *y,
        _ => {
            if raw <= knots[0].0 {
                return knots[0].1;
            }
            for pair in knots.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                if raw <= x1 {
                    let t = if x1 > x0 { (raw - x0) / (x1 - x0) } else { 1.0 };
                    return y0 + t * (y1 - y0);
                }
            }
            knots[knots.len() - 1].1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_is_monotone_in_accuracy_and_flags_unreliable() {
        let m = IntelligibilityModel::baseline();
        let f = |acc: f32, ratio: f32| IntelligibilityFeatures {
            phone_accuracy: acc,
            word_accuracy: acc,
            scored_ratio: ratio,
            ..Default::default()
        };
        let lo = m.score(&f(0.4, 1.0));
        let hi = m.score(&f(0.9, 1.0));
        assert!(hi.score_0_100 > lo.score_0_100);
        assert!(hi.ci_low_0_100 <= hi.score_0_100 && hi.score_0_100 <= hi.ci_high_0_100);
        assert!(!m.score(&f(0.9, 0.2)).reliable);
        let json = serde_json::to_string(&m).unwrap();
        let back: IntelligibilityModel = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn calibration_interpolates() {
        let k = [(0.0, 10.0), (50.0, 40.0), (100.0, 90.0)];
        assert_eq!(calibrate(&k, -5.0), 10.0);
        assert_eq!(calibrate(&k, 25.0), 25.0);
        assert_eq!(calibrate(&k, 200.0), 90.0);
    }
}
