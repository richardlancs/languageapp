//! Phase 5A strict score mapping (PA-SCORE-1).
//!
//! Every number the mapping uses sits in one [`StrictTable`] per
//! [`Strictness`] ([`table`]). The rules:
//!
//! * **Phone level.** `Wrong` when `p_wrong >= wrong_at`, else `Accented` when
//!   `p_accented >= accented_at`, else `Native`. `Unjudged` only when *both*
//!   decisions are close (`|p_wrong - wrong_at| < wrong_margin` and
//!   `|p_accented - accented_at| < accented_margin`), so it is rare. `error`
//!   is `Some` only for `Wrong`.
//! * **Phone score.** Native 90-100, accented 50-85, wrong 0-40, each falling
//!   linearly with the probability inside its band.
//! * **Word score.** `round(0.7 * min + 0.3 * mean)` of its phone scores.
//! * **Overall.** Graded: `100 * exp(-z)` with
//!   `z = k_accented * mean(p_accented) + k_word_wrong * share of words with a
//!   Wrong phone + k_word_issue * share of words with a Wrong or Accented
//!   phone` (target phones only, insertions excluded from the mean). Capped
//!   at `wrong_cap` when at least `cap_min_wrong` phones are confidently
//!   `Wrong` (confidence at least `cap_min_confidence`). 0 when the utterance
//!   check is not `Matched`. Fitted on the accent-ladder dev half against the
//!   speechocean762 experts' sentence accuracy (Pearson 0.70 on test, vs 0.66
//!   for the earlier single-wrong-phone cap at 55, which put a 10% synthetic
//!   accent and a 60% one at the same 55); the "native below 80" guard was a
//!   hard constraint (see `crates/scoring/STRICT.md`).
//! * **Confidence.** 0.5 at a decision threshold rising to 1.0 at the far end
//!   of the band; an `Unjudged` phone gets less than 0.5. The UI shows a
//!   verdict at 0.5 and above, so every judged phone is shown.
//! * **Insertions.** Inserted phones from [`WordEvidence`] become `Wrong`
//!   phones with `error = Insertion`, gated by `insertion_min_posterior` and
//!   `insertion_min_gain`.
//!
//! # Swap points for Wave 2
//!
//! Two functions stand in for parts that land in parallel streams. The lead
//! replaces their bodies at integration; nothing else needs to change.
//!
//! * [`levels_for`]: three-level verdicts. Today it derives them from the v2
//!   classifier's single `p_error` (`p_accented = p_wrong = p_error`). PA-ML-2
//!   replaces it with `Classifier::classify_levels`.
//! * [`check_utterance`]: utterance verification. Today it uses the
//!   forced-vs-free likelihood ratio (PA-ML-3) and word coverage. PA-ML-4
//!   replaces it with `Verifier::check`.

use clearspeak_domain::{
    PhoneError, PhoneLevel, PhoneScore, Phoneme, Strictness, UtteranceCheck, UtteranceStatus,
    WordScore,
};
use clearspeak_mdd::{Classifier, PhoneFeatures, SegmentFeatures, Verdict};
use clearspeak_speech::FRAME_MS;
use clearspeak_speech::recognise::{EvidenceConfig, FreeDecode, Insertion, WordEvidence};

/// All thresholds and score bands for one strictness.
#[derive(Debug, Clone, PartialEq)]
pub struct StrictTable {
    /// The strictness this row is for.
    pub strictness: Strictness,
    /// Stand-in classifier only: `wrong_at` as a multiple of the classifier's
    /// own decision threshold (0.5 for the GOP baseline).
    pub wrong_scale: f32,
    /// Stand-in classifier only: `accented_at` as a multiple of the
    /// classifier's threshold.
    pub accented_scale: f32,
    /// Half-width of the "unsure" zone around `wrong_at`, in probability.
    pub wrong_margin: f32,
    /// Half-width of the "unsure" zone around `accented_at`, in probability.
    pub accented_margin: f32,
    /// Native phone scores, best first (`p_accented = 0` scores `.0`).
    pub native: (u8, u8),
    /// Accented phone scores, best first.
    pub accented: (u8, u8),
    /// Wrong phone scores, best first.
    pub wrong: (u8, u8),
    /// Weight of the worst phone in a word score (the mean gets the rest).
    pub word_min_weight: f32,
    /// Overall-score cap when at least `cap_min_wrong` phones are confidently wrong.
    pub wrong_cap: u8,
    /// Confidently wrong phones (insertions excluded) that trigger the cap.
    pub cap_min_wrong: usize,
    /// A wrong phone counts toward the cap only at this confidence or above.
    pub cap_min_confidence: f32,
    /// Overall weight of the mean `p_accented` over target phones.
    pub k_accented: f32,
    /// Overall weight of the share of words holding a `Wrong` phone.
    pub k_word_wrong: f32,
    /// Overall weight of the share of words holding a `Wrong` or `Accented` phone.
    pub k_word_issue: f32,
    /// Minimum mean posterior of a reported insertion.
    pub insertion_min_posterior: f32,
    /// Minimum free-minus-forced gain (nats) of a reported insertion.
    pub insertion_min_gain: f32,
    /// A word counts as said when its forced-vs-free LR per frame is at least this.
    pub word_lr_min: f32,
    /// The utterance is off target when its frame-weighted LR is below this.
    pub utterance_lr_min: f32,
    /// `Matched` needs at least this share of target words covered.
    pub matched_coverage: f32,
    /// `Partial` needs at least this share (below it the clip is off target).
    pub partial_coverage: f32,
    /// `NoSpeech` when the free decode finds fewer phones than this share of
    /// the target phones.
    pub no_speech_phone_ratio: f32,
}

// Stand-in thresholds were tuned on the dev half of the accent ladder
// (`qa/accuracy`, PA-EVAL-1) with the v2 classifier (threshold 0.3045), so
// `clear` puts wrong at p >= 0.046 and accented at p >= 0.015. The guards
// decided where to stop: below wrong 0.15x, native TTS clips under 80 rise
// past 2% (0.6% at 0.15x, 4.4% at 0.10x). See `crates/scoring/STRICT.md`.
const BASE: StrictTable = StrictTable {
    strictness: Strictness::Clear,
    wrong_scale: 0.15,
    accented_scale: 0.05,
    wrong_margin: 0.02,
    accented_margin: 0.02,
    native: (100, 90),
    accented: (85, 50),
    wrong: (40, 0),
    word_min_weight: 0.7,
    // Graded overall, fitted on the dev half (qa/accuracy, Phase 5A wave 2).
    wrong_cap: 45,
    cap_min_wrong: 2,
    k_accented: 2.0,
    k_word_wrong: 0.25,
    k_word_issue: 0.5,
    // 0.635 = p_error 0.3045 (the v2 classifier's own threshold) at wrong_at 0.046.
    cap_min_confidence: 0.635,
    // RECOGNISE.md: 0.03 false insertions per 50 native words at gain 8 (0.08
    // at 5, 0.16 at the 0.5 / 3 default). One false insertion caps a native
    // clip at 55; at gain 5, 3% of LibriSpeech dev clips had one, which alone
    // breaks the 2% "native below 80" guard.
    insertion_min_posterior: 0.5,
    insertion_min_gain: 8.0,
    // RECOGNISE.md: own text -1.19 per frame, other text -5.60, swapped word
    // -6.24, native minimum -0.91.
    // At -3.0 / 0.6, 13% of so762 dev strong-accent reads were rejected; at
    // -3.5 / 0.5, 6% (8 clips, 6 of them with expert completeness below 10)
    // while 99.2% of the negatives are still caught.
    word_lr_min: -4.0,
    utterance_lr_min: -3.5,
    matched_coverage: 0.5,
    partial_coverage: 0.3,
    no_speech_phone_ratio: 0.15,
};

const INTELLIGIBLE: StrictTable = StrictTable {
    strictness: Strictness::Intelligible,
    wrong_scale: 0.3,
    accented_scale: 0.15,
    // p_error 0.40.
    cap_min_confidence: 0.67,
    k_accented: 1.4,
    k_word_wrong: 0.175,
    k_word_issue: 0.35,
    wrong_cap: 55,
    ..BASE
};

const CLEAR: StrictTable = BASE;

const NEAR_NATIVE: StrictTable = StrictTable {
    strictness: Strictness::NearNative,
    wrong_scale: 0.12,
    accented_scale: 0.03,
    // p_error 0.18.
    cap_min_confidence: 0.575,
    // 1.4x the clear weights put 6.5% of native test clips below 80.
    k_accented: 2.4,
    k_word_wrong: 0.3,
    k_word_issue: 0.6,
    // One confident wrong phone capping put 8.6% of native test clips below 80.
    wrong_cap: 40,
    ..BASE
};

/// The table for `s`.
pub fn table(s: Strictness) -> &'static StrictTable {
    match s {
        Strictness::Intelligible => &INTELLIGIBLE,
        Strictness::Clear => &CLEAR,
        Strictness::NearNative => &NEAR_NATIVE,
    }
}

/// Parse `intelligible`, `clear` or `near_native` (also `near-native`).
pub fn parse_strictness(s: &str) -> Option<Strictness> {
    match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "intelligible" => Some(Strictness::Intelligible),
        "clear" => Some(Strictness::Clear),
        "near_native" => Some(Strictness::NearNative),
        _ => None,
    }
}

impl StrictTable {
    /// Insertion thresholds for `forced_vs_free_with`.
    pub fn evidence_config(&self) -> EvidenceConfig {
        EvidenceConfig {
            min_posterior: self.insertion_min_posterior,
            min_gain: self.insertion_min_gain,
        }
    }
}

/// Decision thresholds on `p_accented` and `p_wrong`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    /// `p_accented` at or above this is at least accented.
    pub accented_at: f32,
    /// `p_wrong` at or above this is wrong.
    pub wrong_at: f32,
}

/// Three-level verdict for one expected phone (the shape PA-ML-2's
/// `LevelVerdict` will have).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelVerdict {
    /// The level.
    pub level: PhoneLevel,
    /// Probability the phone is not native-like.
    pub p_accented: f32,
    /// Probability the phone is not the intended phoneme.
    pub p_wrong: f32,
    /// Error type; `Some` only for `Wrong`.
    pub error: Option<PhoneError>,
    /// The phone most likely produced (`None` = deleted).
    pub recognized: Option<Phoneme>,
    /// Confidence in `level`, 0 to 1; below 0.5 only for `Unjudged`.
    pub confidence: f32,
    /// Phone score, 0 to 100.
    pub score: u8,
}

fn clean(p: f32) -> f32 {
    if p.is_finite() {
        p.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn frac(x: f32, lo: f32, hi: f32) -> f32 {
    if hi <= lo {
        return if x >= hi { 1.0 } else { 0.0 };
    }
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0)
}

fn band(range: (u8, u8), f: f32) -> u8 {
    let (best, worst) = (f32::from(range.0), f32::from(range.1));
    (best - (best - worst) * f.clamp(0.0, 1.0)).round() as u8
}

/// Level, confidence and score from the two probabilities (the shared part of
/// every [`levels_for`] implementation).
pub fn decide(p_accented: f32, p_wrong: f32, th: Thresholds, t: &StrictTable) -> LevelVerdict {
    let (pa, pw) = (clean(p_accented), clean(p_wrong));
    let (a, w) = (th.accented_at, th.wrong_at);
    let provisional = if pw >= w {
        PhoneLevel::Wrong
    } else if pa >= a {
        PhoneLevel::Accented
    } else {
        PhoneLevel::Native
    };
    // Distance from the deciding boundary, 0 at the threshold, 1 at the far end.
    let n_native = frac(a - pa, 0.0, a);
    let n_wrong = frac(pw - w, 0.0, 1.0 - w);
    let n_acc = frac(pa - a, 0.0, 1.0 - a).min(frac(w - pw, 0.0, w));
    let (score, d) = match provisional {
        PhoneLevel::Native => (band(t.native, frac(pa, 0.0, a)), n_native),
        PhoneLevel::Accented => {
            // Severity: how far past the accent threshold, or how close to wrong.
            let f = frac(pa, a, 1.0).max(frac(pw, a.min(w), w));
            (band(t.accented, f), n_acc)
        }
        _ => (band(t.wrong, frac(pw, w, 1.0)), n_wrong),
    };
    let near_w = (pw - w).abs() < t.wrong_margin;
    let near_a = (pa - a).abs() < t.accented_margin;
    let (level, confidence) = if near_w && near_a {
        let u = ((pw - w).abs() / t.wrong_margin.max(1e-6))
            .max((pa - a).abs() / t.accented_margin.max(1e-6));
        (PhoneLevel::Unjudged, 0.49 * u.clamp(0.0, 1.0))
    } else {
        (provisional, 0.5 + 0.5 * d)
    };
    LevelVerdict {
        level,
        p_accented: pa,
        p_wrong: pw,
        error: None,
        recognized: None,
        confidence,
        score,
    }
}

/// Stand-in thresholds for today's single-head classifier.
pub fn standin_thresholds(classifier: &Classifier, t: &StrictTable) -> Thresholds {
    let base = classifier.threshold().unwrap_or(0.5);
    Thresholds {
        accented_at: (base * t.accented_scale).clamp(1e-3, 0.999),
        wrong_at: (base * t.wrong_scale).clamp(1e-3, 0.999),
    }
}

/// **Swap point 1 (PA-ML-2).** Three-level verdicts for the expected phones.
///
/// Stand-in: the v2 classifier has one head, so `p_accented = p_wrong =
/// p_error`, and the strictness moves the two thresholds as multiples of the
/// classifier's threshold. A phone the classifier flags but that falls below
/// `wrong_at` is accented; a phone above `wrong_at` that the classifier did not
/// flag takes its error type from the best competing phone.
pub fn levels_for(
    classifier: &Classifier,
    verdicts: &[Verdict],
    features: &[PhoneFeatures],
    t: &StrictTable,
) -> Vec<LevelVerdict> {
    let th = standin_thresholds(classifier, t);
    verdicts
        .iter()
        .zip(features)
        .map(|(v, f)| {
            let p = clean(v.p_error);
            let mut lv = decide(p, p, th, t);
            match lv.level {
                PhoneLevel::Wrong => {
                    let (error, recognized) = match v.error {
                        Some(e) => (e, v.recognized),
                        None => fallback_error(f),
                    };
                    lv.error = Some(error);
                    lv.recognized = recognized;
                }
                _ => lv.recognized = Some(f.expected),
            }
            lv
        })
        .collect()
}

/// Three-level verdicts from a v3 (two-head) classifier: the level, both
/// probabilities, the error type and the confidence come from the classifier
/// at `strictness`; only the 0-100 score comes from this table's bands.
pub fn levels_v3(
    classifier: &Classifier,
    features: &[PhoneFeatures],
    seg: Option<&[SegmentFeatures]>,
    l1: Option<&str>,
    strictness: Strictness,
    t: &StrictTable,
) -> Vec<LevelVerdict> {
    let Some(lt) = classifier.level_thresholds(strictness) else {
        return Vec::new();
    };
    let th = Thresholds {
        accented_at: (lt.accented as f32).clamp(1e-3, 0.999),
        wrong_at: (lt.wrong as f32).clamp(1e-3, 0.999),
    };
    classifier
        .classify_levels(features, seg, l1, strictness)
        .iter()
        .zip(features)
        .map(|(v, f)| {
            let mut lv = decide(v.p_accented, v.p_wrong, th, t);
            lv.level = v.level;
            lv.confidence = if v.confidence.is_finite() {
                v.confidence.clamp(0.0, 1.0)
            } else {
                0.0
            };
            match v.level {
                PhoneLevel::Wrong => {
                    let (error, recognized) = match v.error {
                        Some(e) => (e, v.recognized),
                        None => fallback_error(f),
                    };
                    lv.error = Some(error);
                    lv.recognized = recognized;
                }
                _ => {
                    lv.error = None;
                    lv.recognized = Some(f.expected);
                }
            }
            lv
        })
        .collect()
}

/// Error type of a phone judged wrong that the classifier itself passed.
fn fallback_error(f: &PhoneFeatures) -> (PhoneError, Option<Phoneme>) {
    if f.frames == 0 {
        return (PhoneError::Deletion, None);
    }
    let best = f
        .mean_log_posteriors
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| Phoneme::ALL[i]);
    match best {
        Some(b) if b != f.expected => (PhoneError::Substitution, Some(b)),
        _ => (PhoneError::Distortion, Some(f.expected)),
    }
}

/// An inserted phone as a `Wrong` [`PhoneScore`].
pub fn insertion_phone(ins: &Insertion, t: &StrictTable) -> PhoneScore {
    let p = clean(ins.posterior);
    let f = frac(p, t.insertion_min_posterior, 1.0);
    PhoneScore {
        expected: ins.token.phoneme,
        recognized: Some(ins.token.phoneme),
        start_ms: ins.start_frame as u32 * FRAME_MS,
        end_ms: ins.end_frame.max(ins.start_frame) as u32 * FRAME_MS,
        gop: 0.0,
        score_0_100: band(t.wrong, f),
        error: Some(PhoneError::Insertion),
        confidence: 0.5 + 0.5 * f,
        level: Some(PhoneLevel::Wrong),
        p_accented: Some(p),
        p_wrong: Some(p),
    }
}

/// Insert `ins` (one word's insertions) into that word's phones, in order.
pub fn add_insertions(phones: &mut Vec<PhoneScore>, ins: &[Insertion], t: &StrictTable) {
    let mut at: Vec<(usize, &Insertion)> = ins
        .iter()
        .map(|i| {
            let pos = i.after_phone_index.map_or(0, |k| k + 1).min(phones.len());
            (pos, i)
        })
        .collect();
    // Back to front so earlier positions stay valid; equal positions end up in time order.
    at.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.start_frame.cmp(&a.1.start_frame)));
    for (pos, i) in at {
        phones.insert(pos, insertion_phone(i, t));
    }
}

/// `round(w * min + (1 - w) * mean)` of the phone scores (0 for none).
pub fn word_score(phones: &[PhoneScore], t: &StrictTable) -> u8 {
    if phones.is_empty() {
        return 0;
    }
    let min = phones.iter().map(|p| p.score_0_100).min().unwrap_or(0);
    let mean = phones.iter().map(|p| f32::from(p.score_0_100)).sum::<f32>() / phones.len() as f32;
    let w = t.word_min_weight.clamp(0.0, 1.0);
    (w * f32::from(min) + (1.0 - w) * mean)
        .round()
        .clamp(0.0, 100.0) as u8
}

/// True when the word holds a `Wrong` phone.
pub fn has_wrong(w: &WordScore) -> bool {
    w.phones.iter().any(|p| p.level == Some(PhoneLevel::Wrong))
}

/// Target phones of the word that are confidently `Wrong` (insertions excluded).
pub fn confident_wrong(w: &WordScore, t: &StrictTable) -> usize {
    w.phones
        .iter()
        .filter(|p| {
            p.level == Some(PhoneLevel::Wrong)
                && p.error != Some(PhoneError::Insertion)
                && p.confidence >= t.cap_min_confidence
        })
        .count()
}

/// True when the words hold enough confidently wrong phones to cap the overall.
pub fn caps_overall(words: &[WordScore], t: &StrictTable) -> bool {
    words.iter().map(|w| confident_wrong(w, t)).sum::<usize>() >= t.cap_min_wrong.max(1)
}

/// Overall score (see the module docs): graded on the mean `p_accented` and
/// the share of words with problems, capped on several confident wrong
/// phones, 0 when the utterance check did not match.
pub fn overall(words: &[WordScore], status: UtteranceStatus, t: &StrictTable) -> u8 {
    if status != UtteranceStatus::Matched || words.is_empty() {
        return 0;
    }
    let target: Vec<&PhoneScore> = words
        .iter()
        .flat_map(|w| &w.phones)
        .filter(|p| p.error != Some(PhoneError::Insertion))
        .collect();
    let mean_pa = if target.is_empty() {
        0.0
    } else {
        target
            .iter()
            .map(|p| clean(p.p_accented.unwrap_or(0.0)))
            .sum::<f32>()
            / target.len() as f32
    };
    let n = words.len() as f32;
    let wrong_words = words.iter().filter(|w| has_wrong(w)).count() as f32 / n;
    let issue_words = words
        .iter()
        .filter(|w| {
            w.phones
                .iter()
                .any(|p| matches!(p.level, Some(PhoneLevel::Wrong | PhoneLevel::Accented)))
        })
        .count() as f32
        / n;
    let z = t.k_accented * mean_pa + t.k_word_wrong * wrong_words + t.k_word_issue * issue_words;
    let mut s = (100.0 * (-z.max(0.0)).exp()).round().clamp(0.0, 100.0) as u8;
    if caps_overall(words, t) {
        s = s.min(t.wrong_cap);
    }
    s
}

/// Utterance check plus which target words were found.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckOutcome {
    /// The check for `ScoringResult.utterance_check`.
    pub check: UtteranceCheck,
    /// Per target word: found in the audio.
    pub covered: Vec<bool>,
    /// Frame-weighted forced-vs-free LR of the utterance.
    pub lr_per_frame: f32,
}

/// Frame-weighted mean of `lr_per_frame` over words (0 when no speech frames).
pub fn utterance_lr(evidence: &[WordEvidence]) -> f32 {
    let frames: usize = evidence.iter().map(|e| e.speech_frames).sum();
    if frames == 0 {
        return 0.0;
    }
    evidence
        .iter()
        .map(|e| e.lr_per_frame * e.speech_frames as f32)
        .sum::<f32>()
        / frames as f32
}

/// The outcome for audio with nothing to align (too short or silent).
pub fn no_speech(words: usize) -> CheckOutcome {
    CheckOutcome {
        check: UtteranceCheck {
            status: UtteranceStatus::NoSpeech,
            target_coverage_0_1: 0.0,
            recognised_phones: None,
            recognised_text: None,
        },
        covered: vec![false; words],
        lr_per_frame: 0.0,
    }
}

/// **Swap point 2 (PA-ML-4).** Did the learner say the target text?
///
/// Stand-in: `NoSpeech` when the free decode finds almost no phones; a word is
/// covered when its forced-vs-free LR per frame is at least `word_lr_min`;
/// `Matched` needs the utterance LR at least `utterance_lr_min` and coverage at
/// least `matched_coverage`; otherwise `Partial` from `partial_coverage` up,
/// else `OffTarget`.
pub fn check_utterance(
    target_phones: usize,
    free: &FreeDecode,
    evidence: &[WordEvidence],
    t: &StrictTable,
) -> CheckOutcome {
    let words = evidence.len();
    let recognised: Vec<String> = free
        .phones
        .iter()
        .map(|p| p.token.phoneme.as_str().to_owned())
        .collect();
    let lr = utterance_lr(evidence);
    let min_phones = (t.no_speech_phone_ratio * target_phones as f32)
        .ceil()
        .max(1.0) as usize;
    if free.phones.len() < min_phones {
        let mut out = no_speech(words);
        out.check.recognised_phones = Some(recognised);
        out.lr_per_frame = lr;
        return out;
    }
    let covered: Vec<bool> = evidence
        .iter()
        .map(|e| {
            e.speech_frames > 0 && e.lr_per_frame.is_finite() && e.lr_per_frame >= t.word_lr_min
        })
        .collect();
    let coverage = if words == 0 {
        0.0
    } else {
        covered.iter().filter(|c| **c).count() as f32 / words as f32
    };
    let status = if coverage >= t.matched_coverage && lr >= t.utterance_lr_min {
        UtteranceStatus::Matched
    } else if coverage >= t.partial_coverage {
        UtteranceStatus::Partial
    } else {
        UtteranceStatus::OffTarget
    };
    CheckOutcome {
        check: UtteranceCheck {
            status,
            target_coverage_0_1: coverage.clamp(0.0, 1.0),
            recognised_phones: Some(recognised),
            recognised_text: None,
        },
        covered,
        lr_per_frame: lr,
    }
}

/// Which sentence check runs: the forced-vs-free stand-in, the
/// `clearspeak-verify` crate, or both (matched only when both say matched).
/// `SCORING_VERIFY=standin|crate|both`, read once; default `standin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMode {
    /// [`check_utterance`] only.
    Standin,
    /// `clearspeak_verify::Verifier` only.
    Crate,
    /// Both must say matched.
    Both,
}

/// The configured [`VerifyMode`].
pub fn verify_mode() -> VerifyMode {
    static MODE: std::sync::OnceLock<VerifyMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("SCORING_VERIFY").ok().as_deref() {
        Some("crate") => VerifyMode::Crate,
        Some("both") => VerifyMode::Both,
        _ => VerifyMode::Standin,
    })
}

/// Run `clearspeak-verify` on the same evidence. `words` are the target
/// words' phones and time spans (from the forced alignment).
pub fn check_with_crate(
    words: &[(String, Vec<Phoneme>, u32, u32)],
    free: &FreeDecode,
    evidence: &[WordEvidence],
    frames: usize,
    samples: &[f32],
) -> CheckOutcome {
    use clearspeak_verify as v;
    static VERIFIER: std::sync::OnceLock<v::Verifier> = std::sync::OnceLock::new();
    let verifier = VERIFIER.get_or_init(v::Verifier::new);
    let target: Vec<v::TargetWord> = words
        .iter()
        .map(|(text, phones, start_ms, end_ms)| v::TargetWord {
            text: text.clone(),
            phones: phones.clone(),
            start_ms: *start_ms,
            end_ms: *end_ms,
        })
        .collect();
    let ev = v::FreeEvidence {
        frame_ms: FRAME_MS,
        frames,
        phones: free
            .phones
            .iter()
            .map(|p| v::FreePhone {
                phone: p.token.phoneme,
                start_frame: p.start_frame,
                end_frame: p.end_frame,
                posterior: p.posterior,
            })
            .collect(),
        free_logprob: free.path_logprob,
        forced_logprob: None,
        word_lr_per_frame: evidence
            .iter()
            .map(|e| (e.speech_frames > 0 && e.lr_per_frame.is_finite()).then_some(e.lr_per_frame))
            .collect(),
    };
    let (check, sig) = verifier.check_with_signals(&target, &ev, samples, None);
    let ok = verifier.config().word_ok;
    let covered = (0..words.len())
        .map(|i| sig.word_costs.get(i).is_some_and(|c| *c <= ok))
        .collect();
    CheckOutcome {
        check,
        covered,
        lr_per_frame: utterance_lr(evidence),
    }
}

/// Combine the stand-in and the crate under [`VerifyMode::Both`]: matched only
/// when both say matched; otherwise the crate's verdict when it is not
/// matched, else the stand-in's. Covered words are the intersection.
pub fn combine(standin: CheckOutcome, krate: CheckOutcome) -> CheckOutcome {
    let both_matched = standin.check.status == UtteranceStatus::Matched
        && krate.check.status == UtteranceStatus::Matched;
    let covered: Vec<bool> = standin
        .covered
        .iter()
        .zip(&krate.covered)
        .map(|(a, b)| *a && *b)
        .collect();
    let mut out = if both_matched || krate.check.status != UtteranceStatus::Matched {
        krate
    } else {
        standin
    };
    if !both_matched && out.covered.len() == covered.len() {
        out.covered = covered;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TH: Thresholds = Thresholds {
        accented_at: 0.15,
        wrong_at: 0.3,
    };

    #[test]
    fn levels_and_bands() {
        let t = table(Strictness::Clear);
        let n = decide(0.0, 0.0, TH, t);
        assert_eq!((n.level, n.score), (PhoneLevel::Native, 100));
        assert!(n.confidence >= 0.99);
        let n2 = decide(0.14, 0.14, TH, t);
        assert_eq!(n2.level, PhoneLevel::Native);
        assert!((90..=91).contains(&n2.score), "{}", n2.score);
        let a = decide(0.2, 0.2, TH, t);
        assert_eq!(a.level, PhoneLevel::Accented);
        assert!((50..=85).contains(&a.score), "{}", a.score);
        assert!(a.confidence >= 0.5);
        let w = decide(0.31, 0.31, TH, t);
        assert_eq!(w.level, PhoneLevel::Wrong);
        assert!(w.score <= 40 && w.confidence >= 0.5);
        assert_eq!(decide(1.0, 1.0, TH, t).score, 0);
        // Two heads: accented but surely the right phoneme.
        let a2 = decide(0.9, 0.0, TH, t);
        assert_eq!(a2.level, PhoneLevel::Accented);
        assert!(a2.score >= 50 && a2.score < 60, "{}", a2.score);
        // NaN is treated as certain error.
        assert_eq!(decide(f32::NAN, f32::NAN, TH, t).level, PhoneLevel::Wrong);
    }

    #[test]
    fn unjudged_only_when_both_heads_are_near() {
        let t = table(Strictness::Clear);
        // Near the wrong threshold but clearly accented: judged.
        let v = decide(0.9, 0.305, TH, t);
        assert_eq!(v.level, PhoneLevel::Wrong);
        assert!(v.confidence >= 0.5);
        // Both near: unjudged, below the UI threshold.
        let th = Thresholds {
            accented_at: 0.3,
            wrong_at: 0.3,
        };
        let u = decide(0.305, 0.305, th, t);
        assert_eq!(u.level, PhoneLevel::Unjudged);
        assert!(u.confidence < 0.5);
    }

    #[test]
    fn strictness_moves_thresholds_in_order() {
        let c = Classifier::threshold_baseline();
        let i = standin_thresholds(&c, table(Strictness::Intelligible));
        let m = standin_thresholds(&c, table(Strictness::Clear));
        let n = standin_thresholds(&c, table(Strictness::NearNative));
        assert!(i.wrong_at > m.wrong_at && m.wrong_at > n.wrong_at);
        assert!(i.accented_at > m.accented_at && m.accented_at > n.accented_at);
        assert_eq!(
            parse_strictness("near-native"),
            Some(Strictness::NearNative)
        );
        assert_eq!(parse_strictness(" Clear "), Some(Strictness::Clear));
        assert_eq!(parse_strictness("lenient"), None);
    }

    fn phone(score: u8, level: PhoneLevel) -> PhoneScore {
        PhoneScore {
            expected: Phoneme::K,
            recognized: Some(Phoneme::K),
            start_ms: 0,
            end_ms: 20,
            gop: 0.0,
            score_0_100: score,
            error: (level == PhoneLevel::Wrong).then_some(PhoneError::Substitution),
            confidence: 0.9,
            level: Some(level),
            p_accented: Some(0.0),
            p_wrong: Some(0.0),
        }
    }

    fn word(phones: Vec<PhoneScore>, t: &StrictTable) -> WordScore {
        WordScore {
            text: "w".into(),
            start_ms: 0,
            end_ms: 20,
            score_0_100: word_score(&phones, t),
            stress: None,
            phones,
        }
    }

    #[test]
    fn word_and_overall_rules() {
        let t = table(Strictness::Clear);
        let n = PhoneLevel::Native;
        // One missed vowel in a five-phone word: 0.7*20 + 0.3*84 = 39.2.
        let ps = vec![
            phone(100, n),
            phone(100, n),
            phone(20, PhoneLevel::Wrong),
            phone(100, n),
            phone(100, n),
        ];
        assert_eq!(word_score(&ps, t), 39);
        assert_eq!(word_score(&[], t), 0);
        let good = word(vec![phone(100, n); 3], t);
        // All native: 100.
        assert_eq!(
            overall(&[good.clone(), good.clone()], UtteranceStatus::Matched, t),
            100
        );
        // One wrong word in four: graded, not capped (one confident wrong phone).
        let bad = word(ps.clone(), t);
        let words = vec![good.clone(), good.clone(), good.clone(), bad.clone()];
        let one = overall(&words, UtteranceStatus::Matched, t);
        assert!((70..100).contains(&one), "{one}");
        // Two confident wrong phones: capped at wrong_cap.
        let two = vec![good.clone(), bad.clone(), bad];
        assert!(caps_overall(&two, t));
        assert!(overall(&two, UtteranceStatus::Matched, t) <= t.wrong_cap);
        // More problems, lower score.
        let mut acc_p = phone(70, PhoneLevel::Accented);
        acc_p.p_accented = Some(0.8);
        let acc = word(vec![phone(100, n), acc_p], t);
        let light = overall(
            &[good.clone(), good.clone(), acc.clone()],
            UtteranceStatus::Matched,
            t,
        );
        let heavy = overall(
            &[good.clone(), acc.clone(), acc],
            UtteranceStatus::Matched,
            t,
        );
        assert!(heavy < light && light < 100, "{light} {heavy}");
        // A wrong phone the model is unsure of does not count toward the cap.
        let mut unsure = phone(20, PhoneLevel::Wrong);
        unsure.confidence = 0.55;
        let soft = word(vec![phone(100, n), unsure, unsure], t);
        assert!(has_wrong(&soft) && !caps_overall(std::slice::from_ref(&soft), t));
        // Not matched: 0.
        assert_eq!(
            overall(std::slice::from_ref(&good), UtteranceStatus::OffTarget, t),
            0
        );
        assert_eq!(overall(&[good], UtteranceStatus::Partial, t), 0);
    }

    fn ev(lr: f32, frames: usize) -> WordEvidence {
        WordEvidence {
            lr_per_frame: lr,
            free_phones: Vec::new(),
            insertions: Vec::new(),
            start_frame: 0,
            end_frame: frames,
            speech_frames: frames,
        }
    }

    fn free(n: usize) -> FreeDecode {
        use clearspeak_domain::PhoneToken;
        use clearspeak_speech::recognise::FreePhone;
        FreeDecode {
            phones: (0..n)
                .map(|i| FreePhone {
                    token: PhoneToken {
                        phoneme: Phoneme::K,
                        stress: None,
                    },
                    start_frame: i,
                    end_frame: i + 1,
                    posterior: 0.9,
                })
                .collect(),
            path_logprob: 0.0,
        }
    }

    #[test]
    fn utterance_check_rules() {
        let t = table(Strictness::Clear);
        let m = check_utterance(6, &free(6), &[ev(-1.0, 10), ev(-0.5, 10)], t);
        assert_eq!(m.check.status, UtteranceStatus::Matched);
        assert_eq!(m.check.target_coverage_0_1, 1.0);
        assert_eq!(m.check.recognised_phones.as_ref().unwrap().len(), 6);
        // Half the sentence: one word fits, one does not.
        let p = check_utterance(6, &free(6), &[ev(-1.0, 10), ev(-8.0, 10)], t);
        assert_eq!(p.check.status, UtteranceStatus::Partial);
        assert_eq!(p.covered, vec![true, false]);
        let o = check_utterance(9, &free(6), &[ev(-6.0, 10), ev(-5.5, 10), ev(-7.0, 9)], t);
        assert_eq!(o.check.status, UtteranceStatus::OffTarget);
        let s = check_utterance(20, &free(1), &[ev(0.0, 0)], t);
        assert_eq!(s.check.status, UtteranceStatus::NoSpeech);
    }

    #[test]
    fn insertions_go_in_order() {
        use clearspeak_domain::PhoneToken;
        let t = table(Strictness::Clear);
        let tok = |p| PhoneToken {
            phoneme: p,
            stress: None,
        };
        let mut phones = vec![
            phone(100, PhoneLevel::Native),
            phone(100, PhoneLevel::Native),
        ];
        let ins = [
            Insertion {
                after_phone_index: Some(1),
                token: tok(Phoneme::Uw),
                start_frame: 10,
                end_frame: 12,
                posterior: 0.9,
            },
            Insertion {
                after_phone_index: None,
                token: tok(Phoneme::Ah),
                start_frame: 0,
                end_frame: 1,
                posterior: 0.5,
            },
        ];
        add_insertions(&mut phones, &ins, t);
        assert_eq!(phones.len(), 4);
        assert_eq!(phones[0].expected, Phoneme::Ah);
        assert_eq!(phones[3].expected, Phoneme::Uw);
        for p in [&phones[0], &phones[3]] {
            assert_eq!(p.error, Some(PhoneError::Insertion));
            assert_eq!(p.level, Some(PhoneLevel::Wrong));
            assert!(p.score_0_100 <= 40 && p.confidence >= 0.5);
        }
        assert_eq!(phones[3].start_ms, 200);
    }
}

/// Raw evidence dump for tuning the table offline (ignored test; needs the
/// real model and the accent-ladder audio).
///
/// ```text
/// STRICT_DUMP=/path/dev.jsonl STRICT_HALF=dev \
///   cargo test --release -p clearspeak-scoring --lib strict::tune -- --ignored --nocapture
/// ```
#[cfg(test)]
mod tune {
    use std::io::Write;

    use clearspeak_speech::audio;
    use serde_json::json;

    use crate::accuracy_eval::{self, AudioRoots, Lvl};
    use crate::config::Config;
    use crate::scorer::{ExpectedPhones, ScoreInput};

    #[test]
    #[ignore]
    fn dump_evidence() {
        let Ok(out) = std::env::var("STRICT_DUMP") else {
            eprintln!("STRICT_DUMP not set; skipping");
            return;
        };
        let half = std::env::var("STRICT_HALF").unwrap_or_else(|_| "dev".into());
        let rows = accuracy_eval::load_manifests(
            &accuracy_eval::default_manifest_dir().display().to_string(),
        )
        .unwrap();
        let roots = AudioRoots::from_env();
        let scorer = Config::from_env().unwrap().build_scorer().unwrap();
        let mut f = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
        for row in rows.iter().filter(|r| half == "all" || r.half == half) {
            let path = roots.resolve(&row.wav).unwrap();
            let samples = audio::decode_wav(&std::fs::read(&path).unwrap()).unwrap();
            let input = ScoreInput {
                samples,
                expected: row
                    .words
                    .iter()
                    .map(|w| ExpectedPhones {
                        text: w.text.clone(),
                        phones: w.phones.clone(),
                    })
                    .collect(),
                l1: row.l1.clone().filter(|l| l != "en"),
                ..Default::default()
            };
            let d = scorer.score_detailed(&input).unwrap();
            let labels: Option<Vec<&str>> = row.labels.as_ref().map(|ls| {
                ls.iter()
                    .map(|l| match l.level {
                        Lvl::Native => "n",
                        Lvl::Accented => "a",
                        Lvl::Wrong => "w",
                    })
                    .collect()
            });
            let phones: Vec<_> = d
                .phones
                .iter()
                .zip(&d.verdicts)
                .map(|(p, v)| json!([p.word, v.p_error, v.error.is_some(), p.features.frames]))
                .collect();
            let words: Vec<_> = d
                .evidence
                .iter()
                .map(|e| {
                    json!([
                        e.lr_per_frame,
                        e.speech_frames,
                        e.insertions.iter().map(|i| i.posterior).collect::<Vec<_>>()
                    ])
                })
                .collect();
            let line = json!({
                "id": row.id, "source": row.source, "kind": row.kind, "rung": row.rung,
                "expect": row.expect, "half": row.half, "l1": row.l1, "labels": labels,
                "n_words": row.words.len(),
                "n_target": row.words.iter().map(|w| w.phones.len()).sum::<usize>(),
                "free_n": d.free.as_ref().map(|f| f.phones.len()),
                "too_short": d.result.audio_quality.too_short,
                "phones": phones, "words": words,
                "ms": (d.timings.inference + d.timings.align + d.timings.plan + d.timings.prosody).as_secs_f64() * 1000.0,
            });
            writeln!(f, "{line}").unwrap();
        }
    }
}
