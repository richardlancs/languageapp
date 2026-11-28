//! Lexical-stress and rhythm evaluation on speechocean762 (P2-ML-1).
//!
//! # Label
//! speechocean762 gives every word an expert stress score (`scores.json`,
//! `words[].stress`): 10 when the stress is placed correctly, 5 when it is
//! misplaced (monosyllables are always 10). We use it as the annotator proxy.
//! For a word with two or more syllables, our verdict `StressScore.correct`
//! ("detected syllable == lexicon syllable") agrees with the annotators when
//! `correct == (label == 10)`. That agreement is the *stress placement
//! accuracy*. Because only about 4% of words are labelled 5, the report also
//! gives the balanced accuracy, the recall/precision of "misplaced", the AUC of
//! `1 - p(expected)`, and the *acoustic placement accuracy*: on words the
//! annotators judged correct, how often the acoustic prominence alone (no
//! prior) peaks on the lexicon syllable.
//!
//! Rhythm is checked against the utterance `prosodic` score (0 to 10) with a
//! Spearman correlation.

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};
use clearspeak_domain::PhoneToken;
use clearspeak_mdd::PhoneFeatures;
use clearspeak_speech::audio;
use clearspeak_speech::gop::AlignedPhone;
use serde::{Deserialize, Serialize};

use crate::prosody::{self, ProsodyInput, ProsodyModel, WordStress};
use crate::scorer::{ScoreInput, Scorer};
use crate::so762::Utterance;

/// One polysyllabic word.
#[derive(Debug, Clone, Serialize)]
pub struct WordRow {
    /// Word text.
    pub text: String,
    /// Expert stress score (10 or 5).
    pub label: f32,
    /// Verdict and features.
    #[serde(flatten)]
    pub stress: WordStress,
}

/// One utterance.
#[derive(Debug, Clone, Serialize)]
pub struct UttRow {
    /// Utterance id.
    pub utt: String,
    /// Expert prosody score, 0 to 10.
    pub prosodic: f32,
    /// Polysyllabic words.
    pub words: Vec<WordRow>,
    /// Learner nPVI.
    pub npvi: Option<f32>,
    /// Predicted native nPVI.
    pub reference_npvi: Option<f32>,
    /// Rhythm score.
    pub rhythm_0_100: Option<u8>,
    /// Intonation score (only with a reference recording).
    pub intonation_0_100: Option<u8>,
    /// Learner vocalic intervals per inter-pause group, ms.
    pub intervals: Vec<Vec<f32>>,
    /// Lexicon stress class per interval: 1 primary, 2 secondary, 0 unstressed, 3 reduced.
    pub classes: Vec<Vec<u8>>,
    /// Prosody time, ms.
    pub prosody_ms: f64,
    /// Audio length, s.
    pub audio_s: f64,
}

/// Alignment of one utterance, cached so that prosody can be re-run without
/// the acoustic model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedAlignment {
    /// Acoustic frames.
    pub frames: usize,
    /// `(phone with stress, word, start_frame, end_frame, gop)`.
    pub phones: Vec<(String, usize, usize, usize, f32)>,
}

impl CachedAlignment {
    fn from_phones(frames: usize, phones: &[AlignedPhone]) -> Self {
        Self {
            frames,
            phones: phones
                .iter()
                .map(|p| {
                    (
                        p.token.to_string(),
                        p.word,
                        p.start_frame,
                        p.end_frame,
                        p.features.gop,
                    )
                })
                .collect(),
        }
    }

    fn to_phones(&self) -> Result<Vec<AlignedPhone>> {
        self.phones
            .iter()
            .map(|(t, w, s, e, gop)| {
                let token: PhoneToken = t.parse()?;
                Ok(AlignedPhone {
                    token,
                    word: *w,
                    start_frame: *s,
                    end_frame: *e,
                    features: PhoneFeatures {
                        expected: token.phoneme,
                        prev: None,
                        next: None,
                        gop: *gop,
                        mean_log_posteriors: [0.0; 39],
                        duration_ms: 0,
                        frames: 0,
                        index_in_word: 0,
                        word_len: 0,
                        stress: None,
                    },
                })
            })
            .collect()
    }
}

/// Align every utterance (or read its alignment from `cache`, a directory),
/// run the prosody scorer with `model`, and collect the rows. The scorer is
/// only used on a cache miss; new alignments are written to `cache`. If
/// `references` holds `<utt>.wav` (16 kHz mono), it is the reference audio.
pub fn run(
    scorer: &Scorer,
    model: &ProsodyModel,
    utts: &[Utterance],
    cache: Option<&Path>,
    references: Option<&Path>,
) -> Result<Vec<UttRow>> {
    let mut out = Vec::new();
    for u in utts {
        let samples = audio::decode_wav(&std::fs::read(&u.wav)?)
            .with_context(|| format!("decode {}", u.wav.display()))?;
        let audio_s = samples.len() as f64 / 16_000.0;
        let cached = cache.map(|d| d.join(format!("{}.json", u.id)));
        let hit = match &cached {
            Some(p) if p.is_file() => Some(serde_json::from_str::<CachedAlignment>(
                &std::fs::read_to_string(p)?,
            )?),
            _ => None,
        };
        let align = match hit {
            Some(a) => a,
            None => {
                let input = ScoreInput {
                    samples: samples.clone(),
                    expected: u.words.clone(),
                    ..Default::default()
                };
                let d = scorer
                    .score_detailed(&input)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", u.id))?;
                let a = CachedAlignment::from_phones(d.frames, &d.phones);
                if let Some(p) = &cached {
                    std::fs::write(p, serde_json::to_string(&a)?)?;
                }
                a
            }
        };
        if align.phones.is_empty() {
            continue;
        }
        let phones = align.to_phones()?;
        let texts: Vec<String> = u.words.iter().map(|w| w.text.clone()).collect();
        let reference = match references.map(|d| d.join(format!("{}.wav", u.id))) {
            Some(p) if p.is_file() => Some(audio::decode_wav(&std::fs::read(&p)?)?),
            _ => None,
        };
        let t = Instant::now();
        let p = prosody::analyse(
            model,
            &ProsodyInput {
                samples: &samples,
                phones: &phones,
                frames: align.frames,
                words: &texts,
                reference: reference.as_deref(),
                sentence_stress: &[],
            },
        );
        let prosody_ms = t.elapsed().as_secs_f64() * 1000.0;
        out.push(UttRow {
            utt: u.id.clone(),
            prosodic: u.prosodic,
            words: p
                .words
                .iter()
                .map(|w| WordRow {
                    text: u.words[w.word].text.clone(),
                    label: u.word_stress.get(w.word).copied().unwrap_or(10.0),
                    stress: w.clone(),
                })
                .collect(),
            npvi: p.score.and_then(|s| s.rhythm_npvi),
            reference_npvi: p.score.and_then(|s| s.reference_npvi),
            rhythm_0_100: p.score.and_then(|s| s.rhythm_0_100),
            intonation_0_100: p.score.and_then(|s| s.intonation_0_100),
            intervals: p.intervals,
            classes: p.classes,
            prosody_ms,
            audio_s,
        });
    }
    Ok(out)
}

/// Stress and rhythm metrics.
#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    /// Utterances.
    pub utterances: usize,
    /// Polysyllabic words with a label.
    pub words: usize,
    /// Of those, labelled misplaced (5).
    pub misplaced: usize,
    /// Agreement of `correct` with `label == 10`.
    pub placement_accuracy: f64,
    /// Accuracy of always answering "correct" (the base rate).
    pub base_rate: f64,
    /// Mean of the per-class recalls.
    pub balanced_accuracy: f64,
    /// Recall of "misplaced".
    pub misplaced_recall: f64,
    /// Precision of "misplaced".
    pub misplaced_precision: f64,
    /// AUC of `1 - p(expected)` for "misplaced".
    pub auc: f64,
    /// On words labelled correct: acoustic argmax == lexicon syllable.
    pub acoustic_placement_accuracy: f64,
    /// Same, two-syllable words only.
    pub acoustic_placement_accuracy_2syl: f64,
    /// Spearman of `rhythm_0_100` with the utterance prosody score.
    pub rhythm_spearman: f64,
    /// Spearman of the learner nPVI with the utterance prosody score.
    pub npvi_spearman: f64,
    /// Utterances with an intonation score, and its Spearman with the prosody score.
    pub intonation: (usize, f64),
    /// Prosody time per 4 s of audio, ms: p50, p95, max.
    pub prosody_ms_per_4s: [f64; 3],
}

/// Compute [`Metrics`].
pub fn metrics(rows: &[UttRow]) -> Metrics {
    let words: Vec<&WordRow> = rows
        .iter()
        .flat_map(|r| &r.words)
        .filter(|w| w.label == 10.0 || w.label == 5.0)
        .collect();
    let n = words.len().max(1) as f64;
    let wrong = |w: &&WordRow| w.label == 5.0;
    let flagged = |w: &&WordRow| w.stress.detected != w.stress.expected;
    let agree = words.iter().filter(|w| flagged(w) == wrong(w)).count();
    let misplaced = words.iter().filter(|w| wrong(w)).count();
    let tp = words.iter().filter(|w| flagged(w) && wrong(w)).count();
    let fp = words.iter().filter(|w| flagged(w) && !wrong(w)).count();
    let tn = words.len() - misplaced - fp;
    let rec_w = tp as f64 / misplaced.max(1) as f64;
    let rec_c = tn as f64 / (words.len() - misplaced).max(1) as f64;
    let correct_words: Vec<&&WordRow> = words.iter().filter(|w| !wrong(w)).collect();
    let acoustic = |ws: &[&&WordRow]| {
        ws.iter()
            .filter(|w| w.stress.acoustic == w.stress.expected)
            .count() as f64
            / ws.len().max(1) as f64
    };
    let two: Vec<&&WordRow> = correct_words
        .iter()
        .copied()
        .filter(|w| w.stress.stress.len() == 2)
        .collect();
    let scores: Vec<(f64, bool)> = words
        .iter()
        .map(|w| (1.0 - w.stress.p_expected as f64, wrong(w)))
        .collect();
    let rhythm: Vec<(f64, f64)> = rows
        .iter()
        .filter_map(|r| r.rhythm_0_100.map(|v| (v as f64, r.prosodic as f64)))
        .collect();
    let npvi: Vec<(f64, f64)> = rows
        .iter()
        .filter_map(|r| r.npvi.map(|v| (v as f64, r.prosodic as f64)))
        .collect();
    let inton: Vec<(f64, f64)> = rows
        .iter()
        .filter_map(|r| r.intonation_0_100.map(|v| (v as f64, r.prosodic as f64)))
        .collect();
    let mut per4: Vec<f64> = rows
        .iter()
        .map(|r| r.prosody_ms * 4.0 / r.audio_s.max(0.5))
        .collect();
    per4.sort_by(f64::total_cmp);
    let pct = |p: f64| {
        if per4.is_empty() {
            0.0
        } else {
            per4[((per4.len() - 1) as f64 * p).round() as usize]
        }
    };
    Metrics {
        utterances: rows.len(),
        words: words.len(),
        misplaced,
        placement_accuracy: agree as f64 / n,
        base_rate: (words.len() - misplaced) as f64 / n,
        balanced_accuracy: (rec_w + rec_c) / 2.0,
        misplaced_recall: rec_w,
        misplaced_precision: tp as f64 / (tp + fp).max(1) as f64,
        auc: crate::mdd_eval::auc(&scores),
        acoustic_placement_accuracy: acoustic(&correct_words),
        acoustic_placement_accuracy_2syl: acoustic(&two),
        rhythm_spearman: spearman(&rhythm),
        npvi_spearman: spearman(&npvi),
        intonation: (inton.len(), spearman(&inton)),
        prosody_ms_per_4s: [pct(0.5), pct(0.95), pct(1.0)],
    }
}

fn ranks(v: &[f64]) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| v[a].total_cmp(&v[b]));
    let mut r = vec![0.0; v.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && v[idx[j + 1]] == v[idx[i]] {
            j += 1;
        }
        let avg = (i + j) as f64 / 2.0;
        for &k in &idx[i..=j] {
            r[k] = avg;
        }
        i = j + 1;
    }
    r
}

/// Spearman rank correlation (average ranks for ties); 0 for fewer than 3 pairs.
pub fn spearman(p: &[(f64, f64)]) -> f64 {
    if p.len() < 3 {
        return 0.0;
    }
    let a = ranks(&p.iter().map(|v| v.0).collect::<Vec<_>>());
    let b = ranks(&p.iter().map(|v| v.1).collect::<Vec<_>>());
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(&b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    if saa == 0.0 || sbb == 0.0 {
        return 0.0;
    }
    sab / (saa * sbb).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spearman_basics() {
        let up: Vec<(f64, f64)> = (0..10).map(|i| (i as f64, (i * i) as f64)).collect();
        assert!((spearman(&up) - 1.0).abs() < 1e-9);
        let down: Vec<(f64, f64)> = (0..10).map(|i| (i as f64, -(i as f64))).collect();
        assert!((spearman(&down) + 1.0).abs() < 1e-9);
        assert_eq!(ranks(&[1.0, 1.0, 3.0]), vec![0.5, 0.5, 2.0]);
    }
}
