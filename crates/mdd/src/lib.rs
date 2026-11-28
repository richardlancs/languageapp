//! Mispronunciation detection and diagnosis (P1-ML-2).
//!
//! The scoring service (`crates/scoring`) computes [`PhoneFeatures`] for every
//! expected phone after forced alignment, and asks a [`Classifier`] for a
//! [`Verdict`]. This file is the frozen Phase 1 interface (see
//! `docs/phase1-plan.md`, interface 4). The `phase1/mdd` branch owns the
//! trained model behind it; [`Classifier::threshold_baseline`] reproduces the
//! Phase 0 GOP-threshold behaviour so scoring works before a model exists.
//!
//! [`Classifier::load`] reads the JSON model exported by `ml/mdd/train.py`: a
//! LightGBM tree ensemble over [`PhoneFeatures`] plus derived context features,
//! an isotonic calibrator and a decision threshold. It is evaluated in pure
//! Rust (no Python, no native libraries). See `ml/mdd/README.md`.
//!
//! # Error-type rule (trained model)
//!
//! When a phone is flagged (`p_error >= threshold`):
//! * **Deletion** (`recognized = None`) when `frames == 0`, or when neither the
//!   expected phone nor any other English phone has a non-negligible posterior
//!   (both `mean_log_posteriors[expected]` and the best other phone's value are
//!   below `ln(0.01)`), i.e. the frames hold blank or non-English output.
//!   With a v2 model and [`SegmentFeatures`], a deletion is also reported when
//!   the local re-alignment without the phone beats the canonical one and every
//!   substitution (`deletion_delta > 0` and `>= sub_delta`).
//! * **Substitution** with a v2 model when `sub_delta > 0`: `recognized` is
//!   `sub_best`, the replacement that fits the frames best.
//! * **Substitution** (`recognized = best other phone`) when the best other
//!   phone's mean log posterior is higher than the expected phone's.
//! * **Distortion** (`recognized = expected`) otherwise: the expected phone is
//!   still the most likely English phone, but badly produced.
//!
//! When not flagged: `error = None`, `recognized = expected`.

#![forbid(unsafe_code)]

mod gbdt;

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
    Gbdt(Box<Gbdt>),
}

/// Names of the model-input columns, in order. Must equal
/// `ml/mdd/phones.py::FEATURE_NAMES`; [`Classifier::load`] checks the model file.
pub const FEATURE_NAMES: [&str; N_FEATURES] = [
    "expected",
    "prev",
    "next",
    "gop",
    "lp_AA",
    "lp_AE",
    "lp_AH",
    "lp_AO",
    "lp_AW",
    "lp_AY",
    "lp_B",
    "lp_CH",
    "lp_D",
    "lp_DH",
    "lp_EH",
    "lp_ER",
    "lp_EY",
    "lp_F",
    "lp_G",
    "lp_HH",
    "lp_IH",
    "lp_IY",
    "lp_JH",
    "lp_K",
    "lp_L",
    "lp_M",
    "lp_N",
    "lp_NG",
    "lp_OW",
    "lp_OY",
    "lp_P",
    "lp_R",
    "lp_S",
    "lp_SH",
    "lp_T",
    "lp_TH",
    "lp_UH",
    "lp_UW",
    "lp_V",
    "lp_W",
    "lp_Y",
    "lp_Z",
    "lp_ZH",
    "duration_ms",
    "frames",
    "index_in_word",
    "word_len",
    "stress",
    "lp_expected",
    "best_other",
    "lp_best_other",
    "margin",
    "rank_expected",
    "l1_prior",
    "l1_sub_margin",
    "word_initial",
    "word_final",
];

/// Number of model-input columns.
pub const N_FEATURES: usize = 57;

/// Categorical code for "no previous / next phone".
const NONE_ID: f32 = 39.0;

/// Below this mean log posterior a phone counts as "not heard" (`ln 0.01`).
pub const NEGLIGIBLE_LOG_POSTERIOR: f32 = -4.605_170_2;

/// Segment and variant features of one expected phone, computed by the
/// scoring service from a local re-alignment (`clearspeak_speech::variants`,
/// mirrored by `ml/mdd/segment.py`). Used by `clearspeak-mdd-gbdt-v2` models.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentFeatures {
    /// Path score with the phone removed minus the canonical path score, over
    /// the local window, clipped to -100..100.
    pub deletion_delta: f32,
    /// Best path score with the phone replaced by any token of another phone,
    /// minus the canonical score, clipped to -100..100.
    pub sub_delta: f32,
    /// The phone of that best replacement (`None` if no replacement fits).
    pub sub_best: Option<Phoneme>,
    /// Mean of `log_softmax[blank]` over the phone's own frames.
    pub blank_mean: f32,
    /// Max over the window frames of the expected phone's log posterior.
    pub window_expected_peak: f32,
}

/// Names of the five [`SegmentFeatures`] columns in a v2 model input.
pub const SEGMENT_FEATURE_NAMES: [&str; 5] = [
    "del_delta",
    "sub_delta",
    "sub_best",
    "seg_blank",
    "win_exp_peak",
];

/// Names of the 14 utterance-context columns in a v2 model input
/// (`ml/mdd/phones.py::context_features`).
pub const CONTEXT_FEATURE_NAMES: [&str; 14] = [
    "p1_lpe",
    "p1_mar",
    "p1_subd",
    "p1_deld",
    "n1_lpe",
    "n1_mar",
    "n1_subd",
    "n1_deld",
    "w_min_lpe",
    "w_mean_lpe",
    "w_min_mar",
    "w_max_subd",
    "u_mean_lpe",
    "u_mean_mar",
];

/// Number of model-input columns of a v2 model.
pub const N_FEATURES_V2: usize = N_FEATURES + 5 + 14;

/// Clip applied to the variant deltas.
pub const VARIANT_DELTA_CLIP: f32 = 100.0;

#[derive(Debug, Clone)]
struct Gbdt {
    version: String,
    /// `clearspeak-mdd-gbdt-v2`: segment + context features.
    v2: bool,
    ensemble: gbdt::Ensemble,
    calibration: gbdt::Isotonic,
    threshold: f64,
    no_sub_margin: f32,
    /// Per L1 code: for each expected phone, a bitmask of listed substitutes.
    /// The `*` entry (union of all profiles) is used for unknown L1s.
    l1: Vec<(String, [u64; 39])>,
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

    /// Load a trained classifier from `path`: the JSON model written by
    /// `ml/mdd/train.py` (format `clearspeak-mdd-gbdt-v1`).
    pub fn load(path: &Path) -> Result<Self, MddError> {
        let text = std::fs::read_to_string(path).map_err(|source| MddError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::from_json(&text)
    }

    /// Parse a trained classifier from the JSON text of a model file.
    pub fn from_json(text: &str) -> Result<Self, MddError> {
        let m: gbdt::ModelFile =
            serde_json::from_str(text).map_err(|e| MddError::Invalid(e.to_string()))?;
        let v2 = match m.format.as_str() {
            gbdt::FORMAT => false,
            gbdt::FORMAT_V2 => true,
            other => return Err(MddError::Invalid(format!("unknown format {other:?}"))),
        };
        let names: Vec<&str> = if v2 {
            FEATURE_NAMES
                .iter()
                .chain(&SEGMENT_FEATURE_NAMES)
                .chain(&CONTEXT_FEATURE_NAMES)
                .copied()
                .collect()
        } else {
            FEATURE_NAMES.to_vec()
        };
        if m.feature_names != names || m.lightgbm.feature_names != names {
            return Err(MddError::Invalid(
                "feature list does not match this crate".into(),
            ));
        }
        let phones: Vec<&str> = Phoneme::ALL.iter().map(|p| p.as_str()).collect();
        if m.phones != phones || m.none_id != 39 {
            return Err(MddError::Invalid("phone inventory does not match".into()));
        }
        if !(0.0..=1.0).contains(&m.threshold) {
            return Err(MddError::Invalid("threshold outside 0..1".into()));
        }
        let mut l1 = Vec::new();
        for (code, map) in &m.l1_substitutions {
            let mut masks = [0u64; 39];
            for (target, subs) in map {
                let t = phone_index_str(target)?;
                for s in subs {
                    masks[t] |= 1u64 << phone_index_str(s)?;
                }
            }
            l1.push((code.clone(), masks));
        }
        if !l1.iter().any(|(c, _)| c == "*") {
            return Err(MddError::Invalid(
                "missing \"*\" L1 substitution map".into(),
            ));
        }
        Ok(Self {
            kind: Kind::Gbdt(Box::new(Gbdt {
                version: m.version,
                v2,
                ensemble: gbdt::Ensemble::from_file(m.lightgbm, names.len())?,
                calibration: gbdt::Isotonic::from_file(m.calibration)?,
                threshold: m.threshold,
                no_sub_margin: m.no_sub_margin,
                l1,
            })),
        })
    }

    /// A short identifier for `ScoringResult.model_version`.
    pub fn version(&self) -> String {
        match &self.kind {
            Kind::Threshold { .. } => "mdd-threshold-p0".into(),
            Kind::Gbdt(g) => g.version.clone(),
        }
    }

    /// The decision threshold on `p_error` (trained model), or `None` for the baseline.
    pub fn threshold(&self) -> Option<f32> {
        match &self.kind {
            Kind::Threshold { .. } => None,
            Kind::Gbdt(g) => Some(g.threshold as f32),
        }
    }

    /// The model-input vector for one phone, as `ml/mdd/phones.py::feature_matrix`
    /// builds it. `l1` selects the L1 substitution map (`*` when unknown).
    /// Returns `None` for the threshold baseline.
    pub fn model_input(&self, f: &PhoneFeatures, l1: Option<&str>) -> Option<[f32; N_FEATURES]> {
        match &self.kind {
            Kind::Threshold { .. } => None,
            Kind::Gbdt(g) => Some(g.input(f, l1)),
        }
    }

    /// Uncalibrated ensemble output (log-odds), or `None` for the baseline.
    /// For a v2 model this treats `f` as a one-phone utterance without segment
    /// features; use [`Classifier::raw_scores_utterance`] instead.
    pub fn raw_score(&self, f: &PhoneFeatures, l1: Option<&str>) -> Option<f64> {
        self.raw_scores_utterance(std::slice::from_ref(f), None, l1)
            .map(|v| v[0])
    }

    /// Uncalibrated ensemble outputs for every phone of an utterance, or `None`
    /// for the baseline. `seg` is used by v2 models (missing values are NaN).
    pub fn raw_scores_utterance(
        &self,
        phones: &[PhoneFeatures],
        seg: Option<&[SegmentFeatures]>,
        l1: Option<&str>,
    ) -> Option<Vec<f64>> {
        match &self.kind {
            Kind::Threshold { .. } => None,
            Kind::Gbdt(g) => Some(g.inputs(phones, seg, l1).iter().map(|x| g.raw(x)).collect()),
        }
    }

    /// True if the model uses [`SegmentFeatures`] and utterance context
    /// (call [`Classifier::classify_utterance`] with segment features).
    pub fn uses_segment_features(&self) -> bool {
        matches!(&self.kind, Kind::Gbdt(g) if g.v2)
    }

    /// Classify every expected phone of an utterance, in order. v2 models use
    /// the neighbouring phones, word and utterance context and `seg` (one
    /// entry per phone; `None` or a length mismatch means "not available" and
    /// fills those columns with NaN). v1 models and the baseline classify each
    /// phone on its own, exactly as [`Classifier::classify`].
    pub fn classify_utterance(
        &self,
        phones: &[PhoneFeatures],
        seg: Option<&[SegmentFeatures]>,
        l1: Option<&str>,
    ) -> Vec<Verdict> {
        match &self.kind {
            Kind::Gbdt(g) if g.v2 => {
                let seg = seg.filter(|s| s.len() == phones.len());
                g.inputs(phones, seg, l1)
                    .iter()
                    .enumerate()
                    .map(|(i, x)| g.verdict(&phones[i], x, seg.map(|s| &s[i])))
                    .collect()
            }
            _ => phones.iter().map(|f| self.classify(f, l1)).collect(),
        }
    }

    /// Classify one expected phone. `l1` is the learner's first language code
    /// (`zh`, `yue`, `ja`, `ko`, `vi`, `hi`) when known.
    /// With a v2 model, `f` is treated as a one-phone utterance without
    /// segment features; prefer [`Classifier::classify_utterance`].
    pub fn classify(&self, f: &PhoneFeatures, l1: Option<&str>) -> Verdict {
        match &self.kind {
            Kind::Gbdt(g) if g.v2 => self.classify_utterance(std::slice::from_ref(f), None, l1)[0],
            Kind::Gbdt(g) => {
                let x = g.input(f, l1);
                g.verdict(f, &x, None)
            }
            &Kind::Threshold { gop_threshold } => {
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

impl Gbdt {
    fn subs(&self, l1: Option<&str>) -> &[u64; 39] {
        let find = |code: &str| self.l1.iter().find(|(c, _)| c == code).map(|(_, m)| m);
        l1.and_then(find)
            .or_else(|| find("*"))
            .expect("checked in from_json")
    }

    fn input(&self, f: &PhoneFeatures, l1: Option<&str>) -> [f32; N_FEATURES] {
        let lp = &f.mean_log_posteriors;
        let e = phone_index(f.expected);
        let lp_exp = lp[e];
        // first index wins ties, like numpy argmax
        let mut best = usize::MAX;
        for (j, v) in lp.iter().enumerate() {
            if j != e && (best == usize::MAX || *v > lp[best]) {
                best = j;
            }
        }
        let lp_best = lp[best];
        let rank = lp.iter().filter(|v| **v > lp_exp).count();
        let mask = self.subs(l1)[e];
        let (l1_prior, sub_margin) = if mask == 0 {
            (0.0, self.no_sub_margin)
        } else {
            let mut m = f32::NEG_INFINITY;
            for (j, v) in lp.iter().enumerate() {
                if mask & (1u64 << j) != 0 && *v > m {
                    m = *v;
                }
            }
            let prior = if mask & (1u64 << best) != 0 { 1.0 } else { 0.0 };
            (prior, m - lp_exp)
        };
        let opt = |p: Option<Phoneme>| p.map_or(NONE_ID, |p| phone_index(p) as f32);
        let mut x = [0f32; N_FEATURES];
        x[0] = e as f32;
        x[1] = opt(f.prev);
        x[2] = opt(f.next);
        x[3] = f.gop;
        x[4..43].copy_from_slice(lp);
        x[43] = f.duration_ms as f32;
        x[44] = f.frames as f32;
        x[45] = f32::from(f.index_in_word);
        x[46] = f32::from(f.word_len);
        x[47] = f.stress.map_or(-1.0, f32::from);
        x[48] = lp_exp;
        x[49] = best as f32;
        x[50] = lp_best;
        x[51] = lp_exp - lp_best;
        x[52] = rank as f32;
        x[53] = l1_prior;
        x[54] = sub_margin;
        x[55] = if f.index_in_word == 0 { 1.0 } else { 0.0 };
        x[56] = if i32::from(f.index_in_word) == i32::from(f.word_len) - 1 {
            1.0
        } else {
            0.0
        };
        x
    }

    /// Model inputs for an utterance (57 columns for v1, 76 for v2).
    fn inputs(
        &self,
        phones: &[PhoneFeatures],
        seg: Option<&[SegmentFeatures]>,
        l1: Option<&str>,
    ) -> Vec<Vec<f32>> {
        let base: Vec<[f32; N_FEATURES]> = phones.iter().map(|f| self.input(f, l1)).collect();
        if !self.v2 {
            return base.into_iter().map(|x| x.to_vec()).collect();
        }
        let segcols: Vec<[f32; 5]> = (0..phones.len())
            .map(|i| match seg.and_then(|s| s.get(i)) {
                Some(s) => [
                    s.deletion_delta,
                    s.sub_delta,
                    s.sub_best.map_or(NONE_ID, |p| phone_index(p) as f32),
                    s.blank_mean,
                    s.window_expected_peak,
                ],
                None => [f32::NAN; 5],
            })
            .collect();
        let ctx = context_features(phones, &base, &segcols);
        base.iter()
            .zip(&segcols)
            .zip(&ctx)
            .map(|((b, s), c)| b.iter().chain(s).chain(c).copied().collect())
            .collect()
    }

    fn raw(&self, x: &[f32]) -> f64 {
        let xd: Vec<f64> = x.iter().map(|v| f64::from(*v)).collect();
        self.ensemble.raw_score(&xd)
    }

    fn verdict(&self, f: &PhoneFeatures, x: &[f32], seg: Option<&SegmentFeatures>) -> Verdict {
        let raw = self.raw(x);
        let p = self.calibration.apply(1.0 / (1.0 + (-raw).exp()));
        let t = self.threshold;
        let flagged = f.frames == 0 || p >= t;
        let p_error = if f.frames == 0 { p.max(t) } else { p };
        let confidence = if flagged {
            (p_error - t) / (1.0 - t).max(1e-9)
        } else {
            (t - p_error) / t.max(1e-9)
        }
        .clamp(0.0, 1.0) as f32;
        let (error, recognized) = if !flagged {
            (None, Some(f.expected))
        } else {
            let (lp_exp, best, lp_best) = (x[48], x[49] as usize, x[50]);
            let variant = seg.and_then(|s| {
                // v2: trust the local re-alignment when a variant beats the canonical phone.
                if s.deletion_delta > 0.0 && s.deletion_delta >= s.sub_delta {
                    Some((Some(PhoneError::Deletion), None))
                } else if s.sub_delta > 0.0 {
                    s.sub_best
                        .map(|b| (Some(PhoneError::Substitution), Some(b)))
                } else {
                    None
                }
            });
            if f.frames == 0
                || (lp_exp < NEGLIGIBLE_LOG_POSTERIOR && lp_best < NEGLIGIBLE_LOG_POSTERIOR)
            {
                (Some(PhoneError::Deletion), None)
            } else if let Some(v) = variant {
                v
            } else if lp_best > lp_exp {
                (Some(PhoneError::Substitution), Some(Phoneme::ALL[best]))
            } else {
                (Some(PhoneError::Distortion), Some(f.expected))
            }
        };
        Verdict {
            error,
            recognized,
            p_error: p_error as f32,
            confidence,
        }
    }
}

/// The 14 context columns (`ml/mdd/phones.py::context_features`): previous /
/// next phone's (lp_expected, margin, sub_delta, del_delta), 0 at the
/// utterance edges; word min/mean of lp_expected, word min margin, word max
/// sub_delta; utterance mean lp_expected and margin. A word starts at
/// `index_in_word == 0` (or at the first phone). Means are sequential f64 sums.
fn context_features(
    phones: &[PhoneFeatures],
    base: &[[f32; N_FEATURES]],
    seg: &[[f32; 5]],
) -> Vec<[f32; 14]> {
    let n = phones.len();
    let q: Vec<[f32; 4]> = (0..n)
        .map(|i| [base[i][48], base[i][51], seg[i][1], seg[i][0]])
        .collect();
    let mut out = vec![[0f32; 14]; n];
    for i in 0..n {
        if i > 0 {
            out[i][0..4].copy_from_slice(&q[i - 1]);
        }
        if i + 1 < n {
            out[i][4..8].copy_from_slice(&q[i + 1]);
        }
    }
    let mut a = 0;
    while a < n {
        let mut b = a + 1;
        while b < n && phones[b].index_in_word != 0 {
            b += 1;
        }
        let w = &q[a..b];
        let min_lpe = w.iter().map(|v| v[0]).fold(f32::INFINITY, nan_min);
        let mean_lpe = mean64(w.iter().map(|v| v[0]));
        let min_mar = w.iter().map(|v| v[1]).fold(f32::INFINITY, nan_min);
        let max_subd = w.iter().map(|v| v[2]).fold(f32::NEG_INFINITY, nan_max);
        for o in &mut out[a..b] {
            o[8] = min_lpe;
            o[9] = mean_lpe;
            o[10] = min_mar;
            o[11] = max_subd;
        }
        a = b;
    }
    let u_lpe = mean64(q.iter().map(|v| v[0]));
    let u_mar = mean64(q.iter().map(|v| v[1]));
    for o in &mut out {
        o[12] = u_lpe;
        o[13] = u_mar;
    }
    out
}

/// `numpy.min` semantics: NaN propagates.
fn nan_min(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else {
        a.min(b)
    }
}

/// `numpy.max` semantics: NaN propagates.
fn nan_max(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else {
        a.max(b)
    }
}

fn mean64(v: impl Iterator<Item = f32>) -> f32 {
    let (mut s, mut n) = (0f64, 0usize);
    for x in v {
        s += f64::from(x);
        n += 1;
    }
    (s / n.max(1) as f64) as f32
}

fn phone_index(p: Phoneme) -> usize {
    Phoneme::ALL
        .iter()
        .position(|q| *q == p)
        .expect("every phoneme is in ALL")
}

fn phone_index_str(s: &str) -> Result<usize, MddError> {
    let p: Phoneme = s
        .parse()
        .map_err(|_| MddError::Invalid(format!("unknown phone {s:?}")))?;
    Ok(phone_index(p))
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
