//! End-to-end evaluation of the Rust pipeline on speechocean762 (P1-ML-2).
//!
//! Every utterance is scored against its corpus phones (no lexicon, so the
//! expected phones line up one to one with the expert labels). A phone is
//! wrong when its mean expert accuracy is below [`so762::WRONG_BELOW`]. A
//! phone is *flagged* when the classifier returns an error. That is the
//! decision the learner sees.

use std::time::Instant;

use anyhow::{Context, Result};
use clearspeak_domain::{PhoneError, Phoneme};
use clearspeak_mdd::PhoneFeatures;
use clearspeak_speech::audio;
use serde::Serialize;

use crate::scorer::{ScoreInput, Scorer};
use crate::so762::{self, Utterance};

/// One expected phone with its features, verdict and label.
#[derive(Debug, Clone, Serialize)]
pub struct PhoneRow {
    /// Utterance id.
    pub utt: String,
    /// Index of the phone in the utterance.
    pub pos: usize,
    /// Expected phone.
    pub expected: Phoneme,
    /// Previous expected phone.
    pub prev: Option<Phoneme>,
    /// Next expected phone.
    pub next: Option<Phoneme>,
    /// GOP.
    pub gop: f32,
    /// Mean log posteriors, `Phoneme::ALL` order.
    pub mlp: Vec<f32>,
    /// Aligned duration.
    pub duration_ms: u32,
    /// Aligned frames.
    pub frames: u32,
    /// First aligned frame.
    pub start_frame: usize,
    /// Position in the word.
    pub index_in_word: u8,
    /// Phones in the word.
    pub word_len: u8,
    /// Lexical stress.
    pub stress: Option<u8>,
    /// Segment features (v2 models only).
    pub seg: Option<SegRow>,
    /// Classifier p_error.
    pub p_error: f32,
    /// Classifier verdict.
    pub error: Option<PhoneError>,
    /// Recognised phone.
    pub recognized: Option<Phoneme>,
    /// Mean expert accuracy (0 to 2).
    pub accuracy: f32,
    /// `accuracy < 0.5`.
    pub label: bool,
}

impl PhoneRow {
    fn new(utt: &str, pos: usize, f: &PhoneFeatures, start_frame: usize, acc: f32) -> Self {
        Self {
            utt: utt.to_owned(),
            pos,
            expected: f.expected,
            prev: f.prev,
            next: f.next,
            gop: f.gop,
            mlp: f.mean_log_posteriors.to_vec(),
            duration_ms: f.duration_ms,
            frames: f.frames,
            start_frame,
            index_in_word: f.index_in_word,
            word_len: f.word_len,
            stress: f.stress,
            seg: None,
            p_error: 0.0,
            error: None,
            recognized: None,
            accuracy: acc,
            label: acc < so762::WRONG_BELOW,
        }
    }
}

/// [`clearspeak_mdd::SegmentFeatures`] as dumped.
#[derive(Debug, Clone, Serialize)]
pub struct SegRow {
    /// Deletion delta.
    pub deletion_delta: f32,
    /// Best substitution delta.
    pub sub_delta: f32,
    /// Best substitute.
    pub sub_best: Option<Phoneme>,
    /// Mean blank log posterior over the span.
    pub blank_mean: f32,
    /// Peak expected log posterior in the window.
    pub window_expected_peak: f32,
}

/// Rows plus per-utterance timing.
#[derive(Debug, Default)]
pub struct EvalRun {
    /// Every phone of every scored utterance.
    pub rows: Vec<PhoneRow>,
    /// Utterances that could not be aligned (too short).
    pub skipped: Vec<String>,
    /// Wall-clock `score()` time per utterance, in ms.
    pub total_ms: Vec<f64>,
    /// Alignment + GOP + classification time per utterance, in ms.
    pub align_ms: Vec<f64>,
    /// Audio seconds scored.
    pub audio_secs: f64,
}

/// Score `utts` against their corpus phones and collect one row per phone.
pub fn run(scorer: &Scorer, utts: &[Utterance], l1: Option<&str>) -> Result<EvalRun> {
    let mut out = EvalRun::default();
    for u in utts {
        let samples = audio::decode_wav(&std::fs::read(&u.wav)?)
            .with_context(|| format!("decode {}", u.wav.display()))?;
        out.audio_secs += samples.len() as f64 / 16_000.0;
        let input = ScoreInput {
            attempt_id: Default::default(),
            samples,
            text: String::new(),
            expected: u.words.clone(),
            l1: l1.map(str::to_owned),
            ..Default::default()
        };
        let t = Instant::now();
        let d = scorer
            .score_detailed(&input)
            .map_err(|e| anyhow::anyhow!("{}: {e}", u.id))?;
        out.total_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        out.align_ms.push(d.timings.align.as_secs_f64() * 1000.0);
        if d.phones.is_empty() {
            out.skipped.push(u.id.clone());
            continue;
        }
        anyhow::ensure!(
            d.phones.len() == u.phone_accuracy.len(),
            "{}: {} aligned phones, {} labels",
            u.id,
            d.phones.len(),
            u.phone_accuracy.len()
        );
        let scored = d.result.words.iter().flat_map(|w| &w.phones);
        for (i, (p, s)) in d.phones.iter().zip(scored).enumerate() {
            let mut row = PhoneRow::new(&u.id, i, &p.features, p.start_frame, u.phone_accuracy[i]);
            row.p_error = d.verdicts[i].p_error;
            row.seg = d.segment.get(i).map(|g| SegRow {
                deletion_delta: g.deletion_delta,
                sub_delta: g.sub_delta,
                sub_best: g.sub_best,
                blank_mean: g.blank_mean,
                window_expected_peak: g.window_expected_peak,
            });
            row.error = s.error;
            row.recognized = s.recognized;
            out.rows.push(row);
        }
    }
    Ok(out)
}

/// Detection metrics.
#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    /// Phones evaluated.
    pub n: usize,
    /// Phones labelled wrong.
    pub wrong: usize,
    /// Flagged and wrong.
    pub tp: usize,
    /// Flagged but correct.
    pub fp: usize,
    /// Wrong but not flagged.
    pub fn_: usize,
    /// tp / (tp + fp).
    pub precision: f64,
    /// tp / (tp + fn).
    pub recall: f64,
    /// Harmonic mean of precision and recall.
    pub f1: f64,
    /// Share of correct phones that are flagged.
    pub false_error_rate: f64,
    /// ROC AUC of `p_error` (ties averaged).
    pub auc: f64,
}

/// Metrics of flagged-vs-label over `rows`.
pub fn metrics(rows: &[PhoneRow]) -> Metrics {
    let (mut tp, mut fp, mut fn_) = (0, 0, 0);
    for r in rows {
        match (r.error.is_some(), r.label) {
            (true, true) => tp += 1,
            (true, false) => fp += 1,
            (false, true) => fn_ += 1,
            _ => {}
        }
    }
    let wrong = rows.iter().filter(|r| r.label).count();
    let p = tp as f64 / (tp + fp).max(1) as f64;
    let r = tp as f64 / (tp + fn_).max(1) as f64;
    let scores: Vec<(f64, bool)> = rows.iter().map(|r| (r.p_error as f64, r.label)).collect();
    Metrics {
        n: rows.len(),
        wrong,
        tp,
        fp,
        fn_,
        precision: p,
        recall: r,
        f1: if p + r > 0.0 {
            2.0 * p * r / (p + r)
        } else {
            0.0
        },
        false_error_rate: fp as f64 / (rows.len() - wrong).max(1) as f64,
        auc: auc(&scores),
    }
}

/// ROC AUC with tied scores given their average rank (as `sklearn.roc_auc_score`).
pub fn auc(scores: &[(f64, bool)]) -> f64 {
    let mut v = scores.to_vec();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut rank_sum, mut i) = (0.0, 0);
    while i < v.len() {
        let mut j = i;
        while j < v.len() && v[j].0 == v[i].0 {
            j += 1;
        }
        let avg = (i + j + 1) as f64 / 2.0; // ranks are 1-based: (i+1 + j) / 2
        rank_sum += avg * v[i..j].iter().filter(|s| s.1).count() as f64;
        i = j;
    }
    let pos = v.iter().filter(|s| s.1).count() as f64;
    let neg = v.len() as f64 - pos;
    if pos == 0.0 || neg == 0.0 {
        return f64::NAN;
    }
    (rank_sum - pos * (pos + 1.0) / 2.0) / (pos * neg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auc_handles_ties() {
        assert_eq!(auc(&[(0.1, false), (0.9, true)]), 1.0);
        assert_eq!(auc(&[(0.5, false), (0.5, true)]), 0.5);
        let a = auc(&[(0.1, false), (0.4, true), (0.5, false), (0.8, true)]);
        assert!((a - 0.75).abs() < 1e-12, "{a}");
    }
}
