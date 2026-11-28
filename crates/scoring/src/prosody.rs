//! Prosody scorer (P2-ML-1): lexical stress, sentence stress, rhythm and
//! intonation from the aligned phones, the F0/energy track and, when given,
//! the item's reference audio.
//!
//! # Lexical stress (every word with two or more syllables)
//! Each syllable gets a feature vector (see [`FEATURES`]) measured on its
//! vocalic interval, taken relative to the word's mean. A linear score
//! `s_i = w . f_i` gives the acoustic prominence `softmax(s)_i`, reported as
//! `SyllableProsody.prominence`. The verdict adds a prior that the learner
//! put stress where the lexicon does: `posterior_i = softmax(s_i + b [i =
//! expected])`. `detected_syllable` is the posterior argmax, `confidence` its
//! posterior and `correct = detected == expected`. `w` and `b` are fitted on
//! the speechocean762 train split (`ml/prosody/fit_stress.py`).
//!
//! # Sentence stress (items marked with `meta.sentence_stress`)
//! Word prominence is the same linear score on the word's stressed syllable,
//! with features z-scored across the utterance. The detected nucleus is the
//! most prominent word. `NuclearStress.expected_word_index` is the last marked
//! word; `correct` if the detected word is any marked word. The score is 100 if
//! correct, else `100 * p(expected) / p(detected)` under a softmax of the
//! word prominences.
//!
//! # Rhythm
//! Learner nPVI of the vocalic intervals, pooled over inter-pause stretches.
//! The reference nPVI comes from native-like interval durations predicted from
//! the lexicon stress classes (primary, secondary, unstressed full vowel,
//! reduced vowel; longer before a pause), fitted on speechocean762 train
//! utterances with high prosody scores. `rhythm_0_100 = 100 exp(-|nPVI -
//! ref| / scale)`.
//!
//! # Intonation (only with reference audio)
//! The reference F0 track is time-warped onto the learner's frames
//! ([`syllable::warp_reference`]); both are converted to semitones and
//! z-scored over the frames voiced in both. `intonation_0_100` maps their
//! Pearson correlation linearly from `r_floor` (0) to `r_ceiling` (100).
//!
//! `ProsodyScore.score_0_100` is the mean of the sub-scores present. Monosyllabic
//! words take their stress class from a function-word list (content words are
//! primary, function words unstressed), whatever their digit says, because
//! corpora disagree on marking them.

use std::path::Path;

use clearspeak_domain::{
    NuclearStress, Phoneme, ProsodyDetail, ProsodyScore, Stress, StressScore, SyllableProsody,
};
use clearspeak_speech::gop::AlignedPhone;
use clearspeak_speech::pitch::{self, PitchConfig, PitchTrack};
use clearspeak_speech::syllable::{self, Syllable, SyllableAcoustics};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The committed model, embedded at build time.
pub const BUILTIN_MODEL: &str = include_str!("../../../ml/prosody/model/prosody-v1.json");

/// Names of the lexical-stress features, in vector order.
pub const FEATURES: [&str; 10] = [
    "log_nucleus_ms",
    "log_syllable_ms",
    "energy_mean_db/10",
    "energy_max_db/10",
    "f0_mean_st/3",
    "f0_max_st/3",
    "f0_range_st/3",
    "voiced_frac",
    "final_before_pause",
    "gop/5",
];

/// Number of stress features.
pub const NF: usize = FEATURES.len();

/// Spacing of the contour in [`ProsodyDetail`], ms.
pub const DETAIL_FRAME_MS: u16 = 20;

/// Fitted prosody parameters (`ml/prosody/model/prosody-v1.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProsodyModel {
    /// Version, stored in `ProsodyDetail.model_version`.
    pub version: String,
    /// Lexical and sentence stress.
    pub stress: StressModel,
    /// Rhythm.
    pub rhythm: RhythmModel,
    /// Intonation.
    pub intonation: IntonationModel,
}

/// Linear syllable-prominence model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StressModel {
    /// Feature names; must equal [`FEATURES`].
    pub features: Vec<String>,
    /// One weight per feature.
    pub weights: Vec<f32>,
    /// Log-odds bonus for the lexicon's stressed syllable.
    pub prior_logit: f32,
}

/// Native-like vocalic interval durations by stress class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RhythmModel {
    /// Mean vocalic interval per class, ms.
    pub nucleus_ms: ClassDurations,
    /// Multiplier for the syllable before a pause.
    pub pause_factor: f32,
    /// nPVI distance at which the score falls to 100/e.
    pub scale: f32,
}

/// Durations per stress class, ms.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClassDurations {
    /// Primary stress.
    pub primary: f32,
    /// Secondary stress.
    pub secondary: f32,
    /// Unstressed full vowel.
    pub unstressed: f32,
    /// Reduced vowel (AH0, IH0, ER0, UH0).
    pub reduced: f32,
}

/// Intonation score mapping.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IntonationModel {
    /// Correlation that scores 0.
    pub r_floor: f32,
    /// Correlation that scores 100.
    pub r_ceiling: f32,
    /// Fewer frames voiced in both contours than this gives no score.
    pub min_frames: usize,
}

/// Errors loading a [`ProsodyModel`].
#[derive(Debug, thiserror::Error)]
pub enum ProsodyModelError {
    /// The file could not be read.
    #[error("read {0}: {1}")]
    Io(String, std::io::Error),
    /// The JSON is malformed or inconsistent.
    #[error("prosody model: {0}")]
    Invalid(String),
}

impl ProsodyModel {
    /// The committed model.
    pub fn builtin() -> Self {
        Self::parse(BUILTIN_MODEL).expect("committed prosody model is valid")
    }

    /// Load a model file.
    pub fn load(path: &Path) -> Result<Self, ProsodyModelError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ProsodyModelError::Io(path.display().to_string(), e))?;
        Self::parse(&text)
    }

    /// Parse and check a model.
    pub fn parse(text: &str) -> Result<Self, ProsodyModelError> {
        let m: ProsodyModel =
            serde_json::from_str(text).map_err(|e| ProsodyModelError::Invalid(e.to_string()))?;
        if m.stress.features != FEATURES {
            return Err(ProsodyModelError::Invalid(format!(
                "stress features {:?} differ from {:?}",
                m.stress.features, FEATURES
            )));
        }
        if m.stress.weights.len() != NF || m.stress.weights.iter().any(|w| !w.is_finite()) {
            return Err(ProsodyModelError::Invalid(
                "stress weights must be NF finite numbers".into(),
            ));
        }
        if m.rhythm.scale <= 0.0 || m.intonation.r_ceiling <= m.intonation.r_floor {
            return Err(ProsodyModelError::Invalid(
                "bad rhythm/intonation scale".into(),
            ));
        }
        Ok(m)
    }

    fn score(&self, f: &[f32; NF]) -> f32 {
        self.stress.weights.iter().zip(f).map(|(w, x)| w * x).sum()
    }
}

/// What the prosody scorer needs from one attempt.
#[derive(Debug, Clone, Copy)]
pub struct ProsodyInput<'a> {
    /// 16 kHz learner samples.
    pub samples: &'a [f32],
    /// Aligned expected phones.
    pub phones: &'a [AlignedPhone],
    /// Acoustic frames in the utterance.
    pub frames: usize,
    /// Word texts (for the function-word list), in order.
    pub words: &'a [String],
    /// 16 kHz reference samples, if the item has reference audio.
    pub reference: Option<&'a [f32]>,
    /// Word indices marked as carrying sentence stress.
    pub sentence_stress: &'a [u32],
}

/// One polysyllabic word's stress verdict and features (for evaluation).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WordStress {
    /// Word index.
    pub word: usize,
    /// Lexicon primary syllable.
    pub expected: usize,
    /// Posterior argmax.
    pub detected: usize,
    /// Acoustic argmax (no prior).
    pub acoustic: usize,
    /// Posterior of the expected syllable.
    pub p_expected: f32,
    /// Posterior of the detected syllable.
    pub confidence: f32,
    /// Feature vectors (relative to the word mean), one per syllable.
    pub features: Vec<[f32; NF]>,
    /// Lexicon stress digit per syllable.
    pub stress: Vec<u8>,
}

/// Output of [`analyse`].
#[derive(Debug, Clone, PartialEq)]
pub struct ProsodyOutput {
    /// Scores; `None` if nothing could be scored.
    pub score: Option<ProsodyScore>,
    /// Per word: the stress verdict for polysyllabic words.
    pub word_stress: Vec<Option<StressScore>>,
    /// Contour and syllables (attempt id left nil; the scorer fills it).
    pub detail: ProsodyDetail,
    /// Per polysyllabic word, the full verdict (evaluation).
    pub words: Vec<WordStress>,
    /// Learner vocalic intervals (ms) per inter-pause group.
    pub intervals: Vec<Vec<f32>>,
    /// Predicted native intervals (ms), same grouping.
    pub predicted: Vec<Vec<f32>>,
    /// Stress class per interval, same grouping: 1 primary, 2 secondary,
    /// 0 unstressed full vowel, 3 reduced.
    pub classes: Vec<Vec<u8>>,
}

/// Small English function-word list (articles, pronouns, prepositions,
/// auxiliaries, conjunctions): monosyllables on it count as unstressed.
const FUNCTION_WORDS: &[&str] = &[
    "a", "an", "the", "i", "me", "my", "we", "us", "our", "you", "your", "he", "him", "his", "she",
    "her", "it", "its", "they", "them", "their", "this", "that", "these", "those", "of", "to",
    "in", "on", "at", "by", "for", "with", "from", "up", "as", "into", "than", "and", "or", "but",
    "nor", "so", "if", "is", "am", "are", "was", "were", "be", "been", "being", "do", "does",
    "did", "has", "have", "had", "can", "could", "will", "would", "shall", "should", "may",
    "might", "must", "not", "there", "some", "what", "who", "which", "when", "how", "where", "all",
    "just",
];

/// True if `word` is on the function-word list.
pub fn is_function_word(word: &str) -> bool {
    let w: String = word
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '\'')
        .flat_map(char::to_lowercase)
        .collect();
    FUNCTION_WORDS.contains(&w.as_str())
}

fn is_reduced(v: Phoneme, s: Stress) -> bool {
    s == Stress::Unstressed && matches!(v, Phoneme::Ah | Phoneme::Ih | Phoneme::Er | Phoneme::Uh)
}

/// The stress used for prosody: the lexicon digit, except that a
/// monosyllable is primary if it is a content word and unstressed otherwise.
fn effective_stress(s: &Syllable, mono: bool, word: &str) -> Stress {
    if mono {
        if is_function_word(word) {
            Stress::Unstressed
        } else {
            Stress::Primary
        }
    } else {
        s.stress
    }
}

fn softmax(x: &[f32]) -> Vec<f32> {
    let m = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let e: Vec<f32> = x.iter().map(|v| (v - m).exp()).collect();
    let s: f32 = e.iter().sum();
    e.into_iter().map(|v| v / s).collect()
}

fn argmax(x: &[f32]) -> usize {
    x.iter()
        .enumerate()
        .fold(
            (0, f32::NEG_INFINITY),
            |a, (i, &v)| if v > a.1 { (i, v) } else { a },
        )
        .0
}

/// Raw (absolute) feature vector of one syllable.
fn raw_features(
    s: &Syllable,
    a: &SyllableAcoustics,
    last_in_word: bool,
    gop: f32,
) -> [Option<f32>; NF] {
    [
        Some(a.nucleus_ms.max(10.0).ln()),
        Some(a.syllable_ms.max(10.0).ln()),
        Some(a.energy_mean_db / 10.0),
        Some(a.energy_max_db / 10.0),
        a.f0_mean_st.map(|v| v / 3.0),
        a.f0_max_st.map(|v| v / 3.0),
        a.f0_range_st.map(|v| v / 3.0),
        Some(a.voiced_frac),
        Some(if last_in_word && s.before_pause {
            1.0
        } else {
            0.0
        }),
        Some((gop / 5.0).clamp(-4.0, 0.0)),
    ]
}

/// Centre (or, with `scale`, z-score) each feature over `rows`; a missing value
/// becomes the mean (0 after centring).
fn normalise(rows: &[[Option<f32>; NF]], scale: bool) -> Vec<[f32; NF]> {
    let mut out = vec![[0f32; NF]; rows.len()];
    for k in 0..NF {
        let vals: Vec<f32> = rows.iter().filter_map(|r| r[k]).collect();
        if vals.is_empty() {
            continue;
        }
        let mean = vals.iter().sum::<f32>() / vals.len() as f32;
        let sd = if scale {
            let v = vals.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / vals.len() as f32;
            v.sqrt().max(1e-3)
        } else {
            1.0
        };
        for (o, r) in out.iter_mut().zip(rows) {
            o[k] = r[k].map_or(0.0, |v| (v - mean) / sd);
        }
    }
    out
}

/// Run the prosody scorer.
pub fn analyse(model: &ProsodyModel, input: &ProsodyInput<'_>) -> ProsodyOutput {
    let cfg = PitchConfig::default();
    let track = pitch::track(input.samples, &cfg);
    let syls = syllable::syllabify(input.phones, Some(&track), input.frames);
    let acoustics = syllable::measure(&syls, &track);
    let n_words = input.words.len();
    let word_text = |w: usize| input.words.get(w).map_or("", String::as_str);

    // Group syllables by word.
    let mut by_word: Vec<Vec<usize>> = vec![Vec::new(); n_words];
    for (k, s) in syls.iter().enumerate() {
        if s.word < n_words {
            by_word[s.word].push(k);
        }
    }
    let raw: Vec<[Option<f32>; NF]> = syls
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let last = by_word[s.word].last() == Some(&k);
            raw_features(s, &acoustics[k], last, input.phones[s.nucleus].features.gop)
        })
        .collect();
    let eff: Vec<Stress> = syls
        .iter()
        .map(|s| effective_stress(s, by_word[s.word].len() == 1, word_text(s.word)))
        .collect();

    // Lexical stress.
    let mut word_stress = vec![None; n_words];
    let mut words = Vec::new();
    let mut prominence = vec![1.0f32; syls.len()];
    let mut detected_primary: Vec<bool> = eff.iter().map(|s| *s == Stress::Primary).collect();
    for (w, idx) in by_word.iter().enumerate() {
        if idx.len() < 2 {
            continue;
        }
        let Some(expected) = idx.iter().position(|&k| syls[k].stress == Stress::Primary) else {
            continue;
        };
        let rows: Vec<_> = idx.iter().map(|&k| raw[k]).collect();
        let feats = normalise(&rows, false);
        let s: Vec<f32> = feats.iter().map(|f| model.score(f)).collect();
        let acoustic = softmax(&s);
        let mut z = s.clone();
        z[expected] += model.stress.prior_logit;
        let post = softmax(&z);
        let detected = argmax(&post);
        for (j, &k) in idx.iter().enumerate() {
            prominence[k] = acoustic[j];
            detected_primary[k] = j == detected;
        }
        word_stress[w] = Some(StressScore {
            expected_syllable: expected as u8,
            detected_syllable: detected as u8,
            correct: detected == expected,
            syllable_count: idx.len().min(255) as u8,
            confidence: post[detected].clamp(0.0, 1.0),
        });
        words.push(WordStress {
            word: w,
            expected,
            detected,
            acoustic: argmax(&acoustic),
            p_expected: post[expected],
            confidence: post[detected],
            features: feats,
            stress: idx.iter().map(|&k| syls[k].stress.digit()).collect(),
        });
    }
    let lexical = (!words.is_empty()).then(|| {
        let ok = words.iter().filter(|w| w.detected == w.expected).count();
        (100.0 * ok as f32 / words.len() as f32).round() as u8
    });

    // Sentence stress.
    let nuclear = sentence_stress(model, input, &syls, &raw, &eff, &by_word);
    let sentence = nuclear.map(|(_, s)| s);

    // Rhythm: group intervals at pauses.
    let mut intervals = vec![Vec::new()];
    let mut predicted = vec![Vec::new()];
    let mut classes = vec![Vec::new()];
    let r = &model.rhythm;
    for (k, s) in syls.iter().enumerate() {
        let (class, base) = match eff[k] {
            Stress::Primary => (1u8, r.nucleus_ms.primary),
            Stress::Secondary => (2, r.nucleus_ms.secondary),
            Stress::Unstressed if is_reduced(s.vowel, s.stress) => (3, r.nucleus_ms.reduced),
            Stress::Unstressed => (0, r.nucleus_ms.unstressed),
        };
        classes.last_mut().expect("non-empty").push(class);
        intervals
            .last_mut()
            .expect("non-empty")
            .push(acoustics[k].nucleus_ms);
        predicted
            .last_mut()
            .expect("non-empty")
            .push(if s.before_pause {
                base * r.pause_factor
            } else {
                base
            });
        if s.before_pause && k + 1 < syls.len() {
            intervals.push(Vec::new());
            predicted.push(Vec::new());
            classes.push(Vec::new());
        }
    }
    let learner_npvi = syllable::npvi_grouped(&intervals);
    let reference_npvi = syllable::npvi_grouped(&predicted);
    let rhythm = match (learner_npvi, reference_npvi) {
        (Some(l), Some(rf)) => Some((100.0 * (-(l - rf).abs() / r.scale).exp()).round() as u8),
        _ => None,
    };

    // Intonation.
    let ref_track = input.reference.map(|x| pitch::track(x, &cfg));
    let warped = ref_track
        .as_ref()
        .map(|rt| syllable::warp_reference(&track, rt));
    let intonation = warped
        .as_ref()
        .and_then(|w| intonation_score(&model.intonation, &track, w));

    let parts: Vec<u8> = [lexical, sentence, rhythm, intonation]
        .into_iter()
        .flatten()
        .collect();
    let score = (!parts.is_empty()).then(|| ProsodyScore {
        score_0_100: (parts.iter().map(|&v| v as f32).sum::<f32>() / parts.len() as f32).round()
            as u8,
        rhythm_npvi: learner_npvi,
        intonation_0_100: intonation,
        lexical_stress_0_100: lexical,
        sentence_stress_0_100: sentence,
        rhythm_0_100: rhythm,
        reference_npvi,
    });

    let detail = ProsodyDetail {
        attempt_id: Uuid::nil(),
        model_version: model.version.clone(),
        frame_ms: DETAIL_FRAME_MS,
        learner_f0_hz: track.downsample_f0(DETAIL_FRAME_MS as u32),
        reference_f0_hz: warped
            .as_deref()
            .map(|w| pitch::downsample(w, DETAIL_FRAME_MS as u32)),
        syllables: syls
            .iter()
            .enumerate()
            .map(|(k, s)| SyllableProsody {
                word_index: s.word as u32,
                syllable_index: s.index,
                start_ms: s.start_ms(),
                end_ms: s.end_ms().max(s.start_ms()),
                expected_stress: eff[k],
                prominence: prominence[k].clamp(0.0, 1.0),
                detected_primary: detected_primary[k],
            })
            .collect(),
        nuclear_stress: nuclear.map(|(n, _)| n),
    };
    ProsodyOutput {
        score,
        word_stress,
        detail,
        words,
        intervals,
        predicted,
        classes,
    }
}

fn sentence_stress(
    model: &ProsodyModel,
    input: &ProsodyInput<'_>,
    syls: &[Syllable],
    raw: &[[Option<f32>; NF]],
    eff: &[Stress],
    by_word: &[Vec<usize>],
) -> Option<(NuclearStress, u8)> {
    let marked: Vec<usize> = input
        .sentence_stress
        .iter()
        .map(|&w| w as usize)
        .filter(|&w| w < by_word.len() && !by_word[w].is_empty())
        .collect();
    let &expected = marked.last()?;
    // One syllable per word: its stressed one (else its first).
    let heads: Vec<(usize, usize)> = by_word
        .iter()
        .enumerate()
        .filter(|(_, idx)| !idx.is_empty())
        .map(|(w, idx)| {
            let k = idx
                .iter()
                .copied()
                .find(|&k| eff[k] == Stress::Primary || syls[k].stress == Stress::Primary)
                .unwrap_or(idx[0]);
            (w, k)
        })
        .collect();
    if heads.len() < 2 {
        return None;
    }
    let rows: Vec<_> = heads.iter().map(|&(_, k)| raw[k]).collect();
    let feats = normalise(&rows, true);
    let s: Vec<f32> = feats.iter().map(|f| model.score(f)).collect();
    let p = softmax(&s);
    let best = argmax(&p);
    let detected = heads[best].0;
    let pe = heads
        .iter()
        .position(|&(w, _)| w == expected)
        .map_or(0.0, |i| p[i]);
    let correct = marked.contains(&detected);
    let score = if correct {
        100
    } else {
        (100.0 * pe / p[best].max(1e-6)).round().clamp(0.0, 100.0) as u8
    };
    Some((
        NuclearStress {
            expected_word_index: expected as u32,
            detected_word_index: Some(detected as u32),
            correct,
        },
        score,
    ))
}

fn intonation_score(
    m: &IntonationModel,
    learner: &PitchTrack,
    warped: &[Option<f32>],
) -> Option<u8> {
    let lm = learner.median_f0()?;
    let rm = {
        let mut v: Vec<f32> = warped.iter().flatten().copied().collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let pairs: Vec<(f32, f32)> = learner
        .f0_hz
        .iter()
        .zip(warped)
        .filter_map(|(a, b)| Some((pitch::semitones((*a)?, lm), pitch::semitones((*b)?, rm))))
        .collect();
    if pairs.len() < m.min_frames {
        return None;
    }
    let r = pearson(&pairs);
    let t = ((r - m.r_floor) / (m.r_ceiling - m.r_floor)).clamp(0.0, 1.0);
    Some((100.0 * t).round() as u8)
}

fn pearson(p: &[(f32, f32)]) -> f32 {
    let n = p.len() as f32;
    let (mx, my) = (
        p.iter().map(|v| v.0).sum::<f32>() / n,
        p.iter().map(|v| v.1).sum::<f32>() / n,
    );
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for &(x, y) in p {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx) * (x - mx);
        syy += (y - my) * (y - my);
    }
    if sxx <= 1e-9 || syy <= 1e-9 {
        return 0.0;
    }
    sxy / (sxx * syy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::PhoneToken;
    use clearspeak_mdd::PhoneFeatures;

    fn ph(p: &str, word: usize, s: usize, e: usize) -> AlignedPhone {
        let token: PhoneToken = p.parse().unwrap();
        AlignedPhone {
            token,
            word,
            start_frame: s,
            end_frame: e,
            features: PhoneFeatures {
                expected: token.phoneme,
                prev: None,
                next: None,
                gop: -0.5,
                mean_log_posteriors: [0.0; 39],
                duration_ms: 0,
                frames: 0,
                index_in_word: 0,
                word_len: 0,
                stress: None,
            },
        }
    }

    /// Voiced tone segments `(start_frame, end_frame, hz, amp)` in 20 ms frames.
    fn audio(frames: usize, segs: &[(usize, usize, f32, f32)]) -> Vec<f32> {
        let mut x = vec![0.0f32; frames * 320];
        for &(a, b, hz, amp) in segs {
            for (i, v) in x.iter_mut().enumerate().take(b * 320).skip(a * 320) {
                let w = 2.0 * std::f32::consts::PI * hz * i as f32 / 16000.0;
                *v = amp * (w.sin() + 0.5 * (2.0 * w).sin() + 0.3 * (3.0 * w).sin());
            }
        }
        x
    }

    /// "about" (AH0 B AW1 T) then "cat" (K AE1 T).
    fn about_cat() -> Vec<AlignedPhone> {
        vec![
            ph("AH0", 0, 5, 6),
            ph("B", 0, 12, 13),
            ph("AW1", 0, 14, 16),
            ph("T", 0, 28, 29),
            ph("K", 1, 40, 41),
            ph("AE1", 1, 42, 44),
            ph("T", 1, 54, 55),
        ]
    }

    fn input<'a>(
        x: &'a [f32],
        phones: &'a [AlignedPhone],
        words: &'a [String],
    ) -> ProsodyInput<'a> {
        ProsodyInput {
            samples: x,
            phones,
            frames: x.len() / 320,
            words,
            reference: None,
            sentence_stress: &[],
        }
    }

    #[test]
    fn builtin_model_parses_and_rejects_bad_files() {
        let m = ProsodyModel::builtin();
        assert_eq!(m.stress.weights.len(), NF);
        let mut bad: serde_json::Value = serde_json::from_str(BUILTIN_MODEL).unwrap();
        bad["stress"]["weights"] = serde_json::json!([1.0]);
        assert!(ProsodyModel::parse(&bad.to_string()).is_err());
        assert!(ProsodyModel::parse("{}").is_err());
    }

    #[test]
    fn detects_stress_on_the_prominent_syllable() {
        let m = ProsodyModel::builtin();
        let words = vec!["about".to_string(), "cat".to_string()];
        let phones = about_cat();
        // Correct: weak short "a", long loud high "bout".
        let x = audio(
            60,
            &[
                (5, 9, 120.0, 0.05),
                (14, 27, 170.0, 0.4),
                (42, 53, 140.0, 0.3),
            ],
        );
        let out = analyse(&m, &input(&x, &phones, &words));
        let s = out.word_stress[0].unwrap();
        assert_eq!((s.expected_syllable, s.detected_syllable), (1, 1));
        assert!(s.correct);
        assert_eq!(s.syllable_count, 2);
        assert!(s.confidence > 0.5);
        assert!(out.word_stress[1].is_none(), "monosyllables get no verdict");
        assert_eq!(out.words[0].acoustic, 1);
        // Misplaced: long loud high "a", weak short "bout".
        let x = audio(
            60,
            &[
                (5, 12, 190.0, 0.4),
                (14, 17, 110.0, 0.04),
                (42, 53, 140.0, 0.3),
            ],
        );
        let p_correct_case = analyse(
            &m,
            &input(
                &audio(
                    60,
                    &[
                        (5, 9, 120.0, 0.05),
                        (14, 27, 170.0, 0.4),
                        (42, 53, 140.0, 0.3),
                    ],
                ),
                &phones,
                &words,
            ),
        )
        .words[0]
            .p_expected;
        // The fitted model: the acoustics peak on the wrong syllable and lower
        // p(expected), but its calibrated prior (so762: ~96% of words are
        // stressed correctly) keeps the verdict "correct" (silence beats wrong
        // feedback).
        let out = analyse(&m, &input(&x, &phones, &words));
        assert_eq!(out.words[0].acoustic, 0);
        assert!(
            out.words[0].p_expected < p_correct_case,
            "{} vs {p_correct_case}",
            out.words[0].p_expected
        );
        assert!(m.stress.prior_logit > 0.0);
        // Without the prior the same evidence flips the verdict.
        let mut flat = m.clone();
        flat.stress.prior_logit = 0.0;
        let out = analyse(&flat, &input(&x, &phones, &words));
        assert!(out.words[0].p_expected < 0.5, "{}", out.words[0].p_expected);
        let s = out.word_stress[0].unwrap();
        assert_eq!(s.detected_syllable, 0);
        assert!(!s.correct);
        assert!(s.confidence > 0.5);
        let score = out.score.unwrap();
        assert_eq!(score.lexical_stress_0_100, Some(0));
        assert!(score.rhythm_npvi.is_some() && score.reference_npvi.is_some());
        assert!(score.intonation_0_100.is_none(), "no reference audio");
        assert!(score.sentence_stress_0_100.is_none(), "item not marked");
    }

    #[test]
    fn detail_contour_and_syllables() {
        let m = ProsodyModel::builtin();
        let words = vec!["about".to_string(), "cat".to_string()];
        let phones = about_cat();
        let x = audio(
            60,
            &[
                (5, 9, 120.0, 0.05),
                (14, 27, 170.0, 0.4),
                (42, 53, 140.0, 0.3),
            ],
        );
        let out = analyse(&m, &input(&x, &phones, &words));
        let d = &out.detail;
        assert_eq!(d.frame_ms, 20);
        assert_eq!(d.learner_f0_hz.len(), 60);
        assert!(d.learner_f0_hz[0].is_none());
        let f = d.learner_f0_hz[20].unwrap();
        assert!((f - 170.0).abs() < 5.0, "{f}");
        assert!(d.reference_f0_hz.is_none());
        assert_eq!(d.syllables.len(), 3);
        assert_eq!(d.syllables[2].expected_stress, Stress::Primary);
        assert!(d.syllables[1].detected_primary && !d.syllables[0].detected_primary);
        let p: f32 = d.syllables[..2].iter().map(|s| s.prominence).sum();
        assert!((p - 1.0).abs() < 1e-4);
    }

    #[test]
    fn sentence_stress_and_intonation_with_reference() {
        let m = ProsodyModel::builtin();
        let words = vec!["about".to_string(), "cat".to_string()];
        let phones = about_cat();
        // "cat" is the loudest, longest, highest word.
        let x = audio(
            60,
            &[
                (5, 9, 120.0, 0.05),
                (14, 20, 130.0, 0.1),
                (42, 56, 220.0, 0.5),
            ],
        );
        let marked = [1u32];
        let mut inp = input(&x, &phones, &words);
        inp.sentence_stress = &marked;
        inp.reference = Some(&x);
        let out = analyse(&m, &inp);
        let n = out.detail.nuclear_stress.unwrap();
        assert_eq!(n.expected_word_index, 1);
        assert_eq!(n.detected_word_index, Some(1));
        assert!(n.correct);
        let s = out.score.unwrap();
        assert_eq!(s.sentence_stress_0_100, Some(100));
        // The learner is their own reference: a perfect contour match.
        assert_eq!(s.intonation_0_100, Some(100));
        assert_eq!(
            out.detail.reference_f0_hz.as_ref().unwrap().len(),
            out.detail.learner_f0_hz.len()
        );
        // Marking the weak word instead gives a wrong nucleus.
        let marked = [0u32];
        inp.sentence_stress = &marked;
        let out = analyse(&m, &inp);
        let n = out.detail.nuclear_stress.unwrap();
        assert!(!n.correct);
        assert!(out.score.unwrap().sentence_stress_0_100.unwrap() < 100);
    }

    #[test]
    fn function_words() {
        assert!(is_function_word("The"));
        assert!(!is_function_word("cat"));
    }
}
