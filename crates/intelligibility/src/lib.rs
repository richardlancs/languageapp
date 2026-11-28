//! Intelligibility score (P3-ML-2): [`IntelligibilityFeatures`] from scoring
//! output to one calibrated 0-100 [`IntelligibilityScore`].
//!
//! The model is a small additive model (linear terms plus a few hinge terms)
//! and a monotone (isotonic) calibration curve, fitted offline in
//! `ml/intelligibility/` and shipped as JSON ([`IntelligibilityModel::load`],
//! `ml/intelligibility/model/intel-v0.1.0-so762.json`, also embedded as
//! [`IntelligibilityModel::shipped`]). No listener panel exists yet: the
//! calibration target is the speechocean762 sentence-level human `total` score
//! (0-10, scaled to 0-100), so `calibration` is `so762_proxy`. See
//! `ml/reports/p3-intelligibility.md` for what that proxy does and does not
//! measure. [`IntelligibilityModel::baseline`] is an unfitted placeholder.
//!
//! Features come from [`features_from_read`] (read speech) and
//! [`features_from_free`] (free speech); both use the same definitions
//! ([`features`] module docs).

#![forbid(unsafe_code)]

pub mod features;

use std::path::Path;

use clearspeak_domain::{
    IntelligibilityCalibration, IntelligibilityFeatures, IntelligibilityScore,
};
use serde::{Deserialize, Serialize};

pub use features::{features_from_free, features_from_read, functional_load};

/// Env var with the model JSON path.
pub const ENV_INTELLIGIBILITY_MODEL: &str = "INTELLIGIBILITY_MODEL_PATH";
/// Version of [`IntelligibilityModel::baseline`].
pub const BASELINE_VERSION: &str = "intel-v0-baseline";
/// The committed model (`ml/intelligibility/model/intel-v0.1.0-so762.json`).
pub const SHIPPED_MODEL_JSON: &str =
    include_str!("../../../ml/intelligibility/model/intel-v0.1.0-so762.json");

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
    /// Parsed, but inconsistent.
    #[error("invalid model: {0}")]
    Invalid(String),
}

/// A model input, after imputation and scaling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// `phone_accuracy`, 0 to 1.
    PhoneAccuracy,
    /// `weighted_error_load`.
    WeightedErrorLoad,
    /// `word_accuracy`, 0 to 1.
    WordAccuracy,
    /// `stress_accuracy`, 0 to 1.
    StressAccuracy,
    /// `prosody_0_100 / 100`.
    Prosody,
    /// `speech_rate_wpm / 100`.
    SpeechRate,
    /// `pause_ratio`.
    PauseRatio,
    /// `snr_db / 10`.
    Snr,
}

/// Every [`Feature`], in input order.
pub const FEATURES: [Feature; 8] = [
    Feature::PhoneAccuracy,
    Feature::WeightedErrorLoad,
    Feature::WordAccuracy,
    Feature::StressAccuracy,
    Feature::Prosody,
    Feature::SpeechRate,
    Feature::PauseRatio,
    Feature::Snr,
];

/// Values used when an optional feature is missing (`None` = the baseline rule).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Imputation {
    /// Stress accuracy when no polysyllable was scored (`None`: use `phone_accuracy`).
    #[serde(default)]
    pub stress_accuracy: Option<f32>,
    /// Prosody, 0 to 100 (`None`: 70).
    #[serde(default)]
    pub prosody_0_100: Option<f32>,
    /// Speech rate, wpm (`None`: 120).
    #[serde(default)]
    pub speech_rate_wpm: Option<f32>,
    /// Pause ratio (`None`: 0.2).
    #[serde(default)]
    pub pause_ratio: Option<f32>,
}

/// A hinge term `weight * max(0, sign * (x - knot))` on one scaled input.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hinge {
    /// Input.
    pub feature: Feature,
    /// Knot, on the scaled input.
    pub knot: f32,
    /// `1` for the part above the knot, `-1` for the part below.
    pub sign: f32,
    /// Coefficient (points per unit).
    pub weight: f32,
}

/// Linear weights over the scaled inputs, plus optional hinge terms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// `snr_db / 10`.
    #[serde(default)]
    pub snr: f32,
    /// Hinge terms (piecewise-linear shape per input).
    #[serde(default)]
    pub hinges: Vec<Hinge>,
    /// Missing-value rules.
    #[serde(default)]
    pub imputation: Imputation,
    /// Each scaled input is clamped to this `(low, high)` range first (the
    /// training range), in [`FEATURES`] order; empty = no clamping.
    #[serde(default)]
    pub input_range: Vec<(f32, f32)>,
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
                snr: 0.0,
                hinges: Vec::new(),
                imputation: Imputation::default(),
                input_range: Vec::new(),
            },
            calibration_knots: Vec::new(),
            residual_sd: 15.0,
            min_scored_ratio: 0.5,
        }
    }

    /// The committed, fitted model ([`SHIPPED_MODEL_JSON`]).
    pub fn shipped() -> Self {
        Self::from_json(SHIPPED_MODEL_JSON).expect("the committed model JSON is valid")
    }

    /// [`Self::shipped`] unless `INTELLIGIBILITY_MODEL_PATH` names a file
    /// (`baseline` selects [`Self::baseline`]).
    pub fn from_env() -> Result<Self, IntelligibilityError> {
        match std::env::var(ENV_INTELLIGIBILITY_MODEL) {
            Ok(v) if v.trim() == "baseline" => Ok(Self::baseline()),
            Ok(v) if !v.trim().is_empty() => Self::load(Path::new(v.trim())),
            _ => Ok(Self::shipped()),
        }
    }

    /// Load a fitted model from JSON.
    pub fn load(path: &Path) -> Result<Self, IntelligibilityError> {
        let text = std::fs::read_to_string(path).map_err(|source| IntelligibilityError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::from_json(&text)
    }

    /// Parse and check a model JSON.
    pub fn from_json(text: &str) -> Result<Self, IntelligibilityError> {
        let m: Self = serde_json::from_str(text)?;
        let r = &m.weights.input_range;
        if !r.is_empty() && r.len() != FEATURES.len() {
            return Err(IntelligibilityError::Invalid(format!(
                "input_range has {} entries, expected {}",
                r.len(),
                FEATURES.len()
            )));
        }
        if m.calibration_knots.windows(2).any(|k| k[1].0 < k[0].0) {
            return Err(IntelligibilityError::Invalid(
                "calibration_knots are not sorted by raw".into(),
            ));
        }
        Ok(m)
    }

    /// Scaled model inputs in [`FEATURES`] order (after imputation and clamping).
    pub fn inputs(&self, f: &IntelligibilityFeatures) -> [f32; 8] {
        let imp = &self.weights.imputation;
        let mut x = [
            f.phone_accuracy,
            f.weighted_error_load,
            f.word_accuracy,
            f.stress_accuracy
                .or(imp.stress_accuracy)
                .unwrap_or(f.phone_accuracy),
            f.prosody_0_100.or(imp.prosody_0_100).unwrap_or(70.0) / 100.0,
            f.speech_rate_wpm.or(imp.speech_rate_wpm).unwrap_or(120.0) / 100.0,
            f.pause_ratio.or(imp.pause_ratio).unwrap_or(0.2),
            f.snr_db / 10.0,
        ];
        for (v, (lo, hi)) in x.iter_mut().zip(&self.weights.input_range) {
            *v = if v.is_finite() {
                v.clamp(*lo, *hi)
            } else {
                *lo
            };
        }
        x
    }

    /// The uncalibrated additive output and the calibrated value (unrounded, 0-100).
    pub fn raw_and_calibrated(&self, f: &IntelligibilityFeatures) -> (f32, f32) {
        let w = &self.weights;
        let x = self.inputs(f);
        let lin = [
            w.phone_accuracy,
            w.weighted_error_load,
            w.word_accuracy,
            w.stress_accuracy,
            w.prosody,
            w.speech_rate,
            w.pause_ratio,
            w.snr,
        ];
        let mut raw = w.intercept + lin.iter().zip(&x).map(|(a, b)| a * b).sum::<f32>();
        for h in &w.hinges {
            let i = FEATURES.iter().position(|f| *f == h.feature).unwrap_or(0);
            raw += h.weight * (h.sign * (x[i] - h.knot)).max(0.0);
        }
        (
            raw,
            calibrate(&self.calibration_knots, raw).clamp(0.0, 100.0),
        )
    }

    /// Score one answer.
    pub fn score(&self, f: &IntelligibilityFeatures) -> IntelligibilityScore {
        let (_, cal) = self.raw_and_calibrated(f);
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

    fn f(acc: f32, ratio: f32) -> IntelligibilityFeatures {
        IntelligibilityFeatures {
            phone_accuracy: acc,
            word_accuracy: acc,
            scored_ratio: ratio,
            ..Default::default()
        }
    }

    #[test]
    fn baseline_is_monotone_in_accuracy_and_flags_unreliable() {
        let m = IntelligibilityModel::baseline();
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

    #[test]
    fn hinge_and_clamp() {
        let mut m = IntelligibilityModel::baseline();
        m.weights = Weights {
            intercept: 10.0,
            phone_accuracy: 0.0,
            weighted_error_load: 0.0,
            word_accuracy: 0.0,
            stress_accuracy: 0.0,
            prosody: 0.0,
            speech_rate: 0.0,
            pause_ratio: 0.0,
            snr: 0.0,
            hinges: vec![Hinge {
                feature: Feature::PhoneAccuracy,
                knot: 0.5,
                sign: 1.0,
                weight: 100.0,
            }],
            imputation: Imputation::default(),
            input_range: vec![(0.0, 0.8); 8],
        };
        assert_eq!(m.raw_and_calibrated(&f(0.3, 1.0)).0, 10.0);
        assert!((m.raw_and_calibrated(&f(0.7, 1.0)).0 - 30.0).abs() < 1e-4);
        // Clamped at 0.8.
        assert!((m.raw_and_calibrated(&f(1.0, 1.0)).0 - 40.0).abs() < 1e-4);
    }

    #[test]
    fn rejects_bad_models() {
        let mut m = IntelligibilityModel::baseline();
        m.calibration_knots = vec![(10.0, 1.0), (5.0, 2.0)];
        let j = serde_json::to_string(&m).unwrap();
        assert!(IntelligibilityModel::from_json(&j).is_err());
        m.calibration_knots.clear();
        m.weights.input_range = vec![(0.0, 1.0)];
        let j = serde_json::to_string(&m).unwrap();
        assert!(IntelligibilityModel::from_json(&j).is_err());
    }

    #[test]
    fn shipped_model_loads() {
        let m = IntelligibilityModel::shipped();
        assert_eq!(m.calibration, IntelligibilityCalibration::So762Proxy);
        assert!(m.version.starts_with("intel-v0.1.0"));
        assert!(!m.calibration_knots.is_empty());
    }
}
