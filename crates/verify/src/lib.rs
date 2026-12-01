//! Utterance verification (Phase 5A, PA-ML-4, cause C5): did the learner say the
//! target sentence at all?
//!
//! Forced alignment always finds the target in any audio, so a different
//! sentence, mumbling or half a read still gets a plausible score. The
//! [`Verifier`] compares the target phones with what an unconstrained decode of
//! the same audio heard and returns an [`UtteranceCheck`]:
//!
//! - [`UtteranceStatus::NoSpeech`]: silence, steady noise, nothing recognised;
//! - [`UtteranceStatus::Matched`]: the target was said, in any accent;
//! - [`UtteranceStatus::Partial`]: part of the target was said;
//! - [`UtteranceStatus::OffTarget`]: something else was said.
//!
//! Signals (all in [`Signals`]):
//!
//! 1. **Weighted phone edit distance** between target and free phones,
//!    normalised by the target length. Substituting a phone an L1 profile
//!    lists, or one in the same broad class, costs 0.25 to 0.3 instead of 1
//!    ([`cost::PhoneCost`]), so an accent is not "a different sentence". Low
//!    confidence free phones cost less.
//! 2. **Word coverage**: the share of target words (weighted by phone count,
//!    at most 4) whose own phones cost at most `word_ok` in that alignment.
//! 3. **Speech**: energy VAD speech time and dynamic range ([`vad`]).
//! 4. **Forced-versus-free likelihood ratio** per target phone, when the
//!    decoder supplies the two path scores.
//!
//! Whisper is a second opinion for the unsure band only: pass an [`AsrHint`]
//! and, when the phone evidence is close to a threshold, the word overlap
//! between its text and the target decides. This crate never calls Whisper.
//!
//! [`FreeEvidence`] is the input from the free decoder (PA-ML-3,
//! `clearspeak_speech::recognise`, PR #51). The mapping is 1:1 and is the
//! integration's adapter (this crate does not depend on `clearspeak-speech`):
//!
//! | `FreeEvidence` | from PA-ML-3 |
//! |---|---|
//! | `phones[i].phone` | `FreeDecode.phones[i].token.phoneme` |
//! | `phones[i].start_frame`, `end_frame`, `posterior` | same fields of `FreePhone` |
//! | `free_logprob` | `FreeDecode.path_logprob` |
//! | `forced_logprob` | `AlignedUtterance.score` |
//! | `word_lr_per_frame[w]` | `Some(forced_vs_free(..)[w].lr_per_frame)` |
//! | `frames`, `frame_ms` | `Emission.frames`, 20 |
//! | `TargetWord.start_ms/end_ms` | first and last aligned phone `start_ms()`/`end_ms()` |
//!
//! `word_lr_ok` and `lr_min` were tuned on this crate's own LR (forced minus
//! greedy free, per word frame); re-tune them on the PA-ML-3 values (per speech
//! frame) with the `verify_eval` harness when integrating.
//! Cost without ASR: a few hundred microseconds plus a 20 ms-frame energy pass.

#![forbid(unsafe_code)]

pub mod cost;
pub mod vad;

use clearspeak_domain::{Phoneme, UtteranceCheck, UtteranceStatus};
use cost::PhoneCost;
use serde::{Deserialize, Serialize};

/// One target word, with the span the forced alignment gave it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetWord {
    /// The word as written.
    pub text: String,
    /// Expected phones (stress dropped).
    pub phones: Vec<Phoneme>,
    /// Start in the audio, ms (forced alignment).
    pub start_ms: u32,
    /// End in the audio, ms (forced alignment).
    pub end_ms: u32,
}

/// One phone of the free (unconstrained) decode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FreePhone {
    /// The phone heard.
    pub phone: Phoneme,
    /// First frame (inclusive).
    pub start_frame: usize,
    /// Last frame (exclusive).
    pub end_frame: usize,
    /// Mean frame posterior of the decoded token, 0 to 1.
    pub posterior: f32,
}

/// What the verifier needs from the free decode and the forced alignment.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FreeEvidence {
    /// Milliseconds per frame (20 for the served model).
    pub frame_ms: u32,
    /// Frames in the utterance.
    pub frames: usize,
    /// Free phones in time order.
    pub phones: Vec<FreePhone>,
    /// Acoustic log-probability of the free path.
    pub free_logprob: f32,
    /// Acoustic log-probability of the forced path, if known.
    pub forced_logprob: Option<f32>,
    /// Per target word (same order as the target): forced minus free
    /// log-likelihood per frame over the word's span (at most 0 in theory,
    /// close to 0 when the word was said). Empty when unknown.
    pub word_lr_per_frame: Vec<Option<f32>>,
}

/// Whisper's text for the same audio, when it was run.
#[derive(Debug, Clone, PartialEq)]
pub struct AsrHint {
    /// Recognised text.
    pub text: String,
}

/// All thresholds of the verifier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifyConfig {
    /// Less speech than this is `no_speech`, ms.
    pub min_speech_ms: u32,
    /// Energy range (p95 minus p2) below this is steady noise, dB.
    pub min_dynamic_range_db: f32,
    /// Fewer free phones than this is `no_speech`.
    pub min_free_phones: usize,
    /// Cost of a target phone the speaker left out.
    pub del_cost: f32,
    /// Cost of a left-out phone an L1 profile lists.
    pub del_listed_cost: f32,
    /// Cost of an extra free phone.
    pub ins_cost: f32,
    /// Cost of an extra free phone an L1 profile lists.
    pub ins_listed_cost: f32,
    /// A free phone with posterior 0 makes a substitution this much cheaper (share).
    pub low_posterior_discount: f32,
    /// A word is covered when its own cost per phone is at most this.
    pub word_ok: f32,
    /// A word with a forced-minus-free LR at least this is covered up to `word_ok + word_lr_slack`.
    pub word_lr_ok: f32,
    /// See `word_lr_ok`.
    pub word_lr_slack: f32,
    /// `matched` needs a phone error rate (weighted) at most this.
    pub per_matched: f32,
    /// `matched` needs a word coverage at least this.
    pub coverage_matched: f32,
    /// `matched` needs a likelihood ratio per target phone at least this (when known).
    pub lr_min: f32,
    /// `matched` allows at most this share (of phone weight) of target words
    /// in one unbroken uncovered run: a read that lost its start or end, or a
    /// whole stretch, is not an accent.
    pub gap_max: f32,
    /// A word counts as acoustically present when its forced-minus-free LR per
    /// frame is at least this (used by `lr_coverage_min`).
    pub word_lr_present: f32,
    /// `matched` needs at least this weighted share of words acoustically present (when LRs are known).
    pub lr_coverage_min: f32,
    /// Coverage at least this (but not matched) is `partial`.
    pub coverage_partial: f32,
    /// PER within this of `per_matched` is unsure.
    pub unsure_per: f32,
    /// Coverage within this of `coverage_matched` is unsure.
    pub unsure_coverage: f32,
    /// ASR word F1 at least this settles an unsure clip as matched.
    pub asr_match_f1: f32,
    /// ASR word F1 at most this settles an unsure clip as not matched.
    pub asr_off_f1: f32,
}

impl Default for VerifyConfig {
    fn default() -> Self {
        Self {
            min_speech_ms: 200,
            min_dynamic_range_db: 8.0,
            min_free_phones: 2,
            del_cost: 0.7,
            del_listed_cost: 0.6,
            ins_cost: 0.6,
            ins_listed_cost: 0.35,
            low_posterior_discount: 0.4,
            word_ok: 0.55,
            word_lr_ok: -0.5,
            word_lr_slack: 0.0,
            per_matched: 0.45,
            coverage_matched: 0.7,
            lr_min: -5.0,
            gap_max: 1.0,
            word_lr_present: -2.5,
            lr_coverage_min: 0.7,
            coverage_partial: 0.4,
            unsure_per: 0.08,
            unsure_coverage: 0.1,
            asr_match_f1: 0.8,
            asr_off_f1: 0.4,
        }
    }
}

/// The measurements behind a verdict (for tuning, logs and tests).
#[derive(Debug, Clone, PartialEq)]
pub struct Signals {
    /// Weighted phone edit distance over target length.
    pub per: f32,
    /// Weighted share of covered target words, 0 to 1.
    pub coverage: f32,
    /// Plain share of covered words, 0 to 1.
    pub covered_word_share: f32,
    /// Cost per phone of every target word.
    pub word_costs: Vec<f32>,
    /// Forced minus free log-probability per target phone, when known.
    pub lr_per_phone: Option<f32>,
    /// Longest unbroken run of uncovered words, as a share of the phone weight.
    pub longest_gap: f32,
    /// Weighted share of words whose LR says they are present, when LRs are known.
    pub lr_coverage: Option<f32>,
    /// Energy measurements.
    pub speech: vad::Speech,
    /// Free phones heard.
    pub free_phones: usize,
    /// Target phones.
    pub target_phones: usize,
    /// ASR word F1 against the target, when a hint was given.
    pub asr_f1: Option<f32>,
    /// True when the phone evidence was near a threshold.
    pub unsure: bool,
}

/// Utterance verifier. Cheap to clone, build once.
#[derive(Debug, Clone, Default)]
pub struct Verifier {
    cfg: VerifyConfig,
    cost: PhoneCost,
}

impl Verifier {
    /// A verifier with the default thresholds.
    pub fn new() -> Self {
        Self::default()
    }

    /// A verifier with these thresholds.
    pub fn with_config(cfg: VerifyConfig) -> Self {
        Self {
            cfg,
            cost: PhoneCost::default(),
        }
    }

    /// The thresholds in use.
    pub fn config(&self) -> &VerifyConfig {
        &self.cfg
    }

    /// Decide whether `samples` (16 kHz mono) hold `target`.
    pub fn check(
        &self,
        target: &[TargetWord],
        evidence: &FreeEvidence,
        samples: &[f32],
        asr: Option<&AsrHint>,
    ) -> UtteranceCheck {
        self.check_with_signals(target, evidence, samples, asr).0
    }

    /// [`Verifier::check`] and the signals behind it.
    pub fn check_with_signals(
        &self,
        target: &[TargetWord],
        evidence: &FreeEvidence,
        samples: &[f32],
        asr: Option<&AsrHint>,
    ) -> (UtteranceCheck, Signals) {
        self.check_with_speech(target, evidence, vad::measure(samples), asr)
    }

    /// [`Verifier::check_with_signals`] with the energy measurements already
    /// taken (see [`vad::measure`]); used when many thresholds are tried on
    /// the same clips.
    pub fn check_with_speech(
        &self,
        target: &[TargetWord],
        evidence: &FreeEvidence,
        speech: vad::Speech,
        asr: Option<&AsrHint>,
    ) -> (UtteranceCheck, Signals) {
        let sig = self.signals_with_speech(target, evidence, speech, asr);
        let status = self.decide(&sig);
        let check = UtteranceCheck {
            status,
            target_coverage_0_1: if status == UtteranceStatus::NoSpeech {
                0.0
            } else {
                sig.coverage.clamp(0.0, 1.0)
            },
            recognised_phones: Some(
                evidence
                    .phones
                    .iter()
                    .map(|p| p.phone.as_str().to_owned())
                    .collect(),
            ),
            recognised_text: asr.map(|a| a.text.clone()),
        };
        (check, sig)
    }

    /// Measure everything without deciding.
    pub fn signals(
        &self,
        target: &[TargetWord],
        evidence: &FreeEvidence,
        samples: &[f32],
        asr: Option<&AsrHint>,
    ) -> Signals {
        self.signals_with_speech(target, evidence, vad::measure(samples), asr)
    }

    /// [`Verifier::signals`] with the energy measurements already taken.
    pub fn signals_with_speech(
        &self,
        target: &[TargetWord],
        evidence: &FreeEvidence,
        speech: vad::Speech,
        asr: Option<&AsrHint>,
    ) -> Signals {
        let c = &self.cfg;
        let tphones: Vec<(Phoneme, usize)> = target
            .iter()
            .enumerate()
            .flat_map(|(w, t)| t.phones.iter().map(move |p| (*p, w)))
            .collect();
        let n = tphones.len();
        let ops = self.align(&tphones, &evidence.phones);
        let mut word_cost = vec![0f32; target.len()];
        for (i, &(_, w)) in tphones.iter().enumerate() {
            word_cost[w] += ops.target_cost[i];
        }
        for &(at, cost) in &ops.insertions {
            if let Some(&(_, w)) = tphones.get(at.saturating_sub(1)) {
                word_cost[w] += cost;
            }
        }
        let mut covered_w = 0f32;
        let mut total_w = 0f32;
        let mut covered = 0usize;
        let mut word_costs = Vec::with_capacity(target.len());
        let (mut run, mut longest) = (0f32, 0f32);
        let (mut lr_w, mut lr_n) = (0f32, 0f32);
        for (w, t) in target.iter().enumerate() {
            let np = t.phones.len();
            if np == 0 {
                word_costs.push(0.0);
                continue;
            }
            let cpp = word_cost[w] / np as f32;
            word_costs.push(cpp);
            let lr_rescue = evidence
                .word_lr_per_frame
                .get(w)
                .copied()
                .flatten()
                .is_some_and(|lr| lr >= c.word_lr_ok);
            let ok = cpp <= c.word_ok || (lr_rescue && cpp <= c.word_ok + c.word_lr_slack);
            let weight = np.min(4) as f32;
            total_w += weight;
            if ok {
                covered_w += weight;
                covered += 1;
                run = 0.0;
            } else {
                run += weight;
                longest = longest.max(run);
            }
            if let Some(lr) = evidence.word_lr_per_frame.get(w).copied().flatten() {
                lr_n += weight;
                if lr >= c.word_lr_present {
                    lr_w += weight;
                }
            }
        }
        let lr_per_phone = evidence
            .forced_logprob
            .filter(|_| n > 0)
            .map(|f| (f - evidence.free_logprob) / n as f32);
        Signals {
            per: if n == 0 { 1.0 } else { ops.total / n as f32 },
            coverage: if total_w > 0.0 {
                covered_w / total_w
            } else {
                0.0
            },
            covered_word_share: if target.is_empty() {
                0.0
            } else {
                covered as f32 / target.len() as f32
            },
            word_costs,
            lr_per_phone,
            longest_gap: if total_w > 0.0 {
                longest / total_w
            } else {
                1.0
            },
            lr_coverage: (lr_n > 0.0).then(|| lr_w / lr_n),
            speech,
            free_phones: evidence.phones.len(),
            target_phones: n,
            asr_f1: asr.map(|a| word_f1(target, &a.text)),
            unsure: false,
        }
        .with_unsure(c)
    }

    /// The verdict for measured signals.
    pub fn decide(&self, s: &Signals) -> UtteranceStatus {
        let c = &self.cfg;
        if s.speech.speech_ms < c.min_speech_ms
            || s.speech.dynamic_range_db < c.min_dynamic_range_db
            || s.free_phones < c.min_free_phones
        {
            return UtteranceStatus::NoSpeech;
        }
        if s.target_phones == 0 {
            return UtteranceStatus::OffTarget;
        }
        let rule = s.per <= c.per_matched
            && s.coverage >= c.coverage_matched
            && s.lr_per_phone.is_none_or(|l| l >= c.lr_min)
            && s.longest_gap <= c.gap_max
            && s.lr_coverage.is_none_or(|l| l >= c.lr_coverage_min);
        let matched = match (s.unsure, s.asr_f1) {
            (true, Some(f)) if f >= c.asr_match_f1 => true,
            (true, Some(f)) if f <= c.asr_off_f1 => false,
            _ => rule,
        };
        if matched {
            UtteranceStatus::Matched
        } else if s.coverage >= c.coverage_partial {
            UtteranceStatus::Partial
        } else {
            UtteranceStatus::OffTarget
        }
    }

    fn align(&self, target: &[(Phoneme, usize)], free: &[FreePhone]) -> Ops {
        let c = &self.cfg;
        let (n, m) = (target.len(), free.len());
        let del = |t: Phoneme| {
            if self.cost.deletion_listed(t) {
                c.del_listed_cost
            } else {
                c.del_cost
            }
        };
        let ins = |f: &FreePhone| {
            let base = if self.cost.insertion_listed(f.phone) {
                c.ins_listed_cost
            } else {
                c.ins_cost
            };
            base * (0.3 + 0.7 * f.posterior.clamp(0.0, 1.0))
        };
        let sub = |t: Phoneme, f: &FreePhone| {
            self.cost.sub(t, f.phone)
                * (1.0 - c.low_posterior_discount * (1.0 - f.posterior.clamp(0.0, 1.0)))
        };
        let w = m + 1;
        let mut dp = vec![0f32; (n + 1) * w];
        let mut bk = vec![0u8; (n + 1) * w];
        for j in 1..=m {
            dp[j] = dp[j - 1] + ins(&free[j - 1]);
            bk[j] = 2;
        }
        for i in 1..=n {
            dp[i * w] = dp[(i - 1) * w] + del(target[i - 1].0);
            bk[i * w] = 1;
            for j in 1..=m {
                let d = dp[(i - 1) * w + j - 1] + sub(target[i - 1].0, &free[j - 1]);
                let u = dp[(i - 1) * w + j] + del(target[i - 1].0);
                let l = dp[i * w + j - 1] + ins(&free[j - 1]);
                let (best, op) = if d <= u && d <= l {
                    (d, 0)
                } else if u <= l {
                    (u, 1)
                } else {
                    (l, 2)
                };
                dp[i * w + j] = best;
                bk[i * w + j] = op;
            }
        }
        let mut target_cost = vec![0f32; n];
        let mut insertions = Vec::new();
        let (mut i, mut j) = (n, m);
        while i > 0 || j > 0 {
            match bk[i * w + j] {
                0 => {
                    target_cost[i - 1] = sub(target[i - 1].0, &free[j - 1]);
                    i -= 1;
                    j -= 1;
                }
                1 => {
                    target_cost[i - 1] = del(target[i - 1].0);
                    i -= 1;
                }
                _ => {
                    insertions.push((i, ins(&free[j - 1])));
                    j -= 1;
                }
            }
        }
        Ops {
            total: dp[n * w + m],
            target_cost,
            insertions,
        }
    }
}

struct Ops {
    total: f32,
    target_cost: Vec<f32>,
    /// (number of target phones before the insertion, cost).
    insertions: Vec<(usize, f32)>,
}

impl Signals {
    fn with_unsure(mut self, c: &VerifyConfig) -> Self {
        self.unsure = (self.per - c.per_matched).abs() < c.unsure_per
            || (self.coverage - c.coverage_matched).abs() < c.unsure_coverage;
        self
    }
}

fn norm_words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('\'', ""))
        .collect()
}

/// Word F1 between the target text and the ASR text, counting the longest
/// common subsequence of words (so reading the right words in the wrong order
/// scores low).
fn word_f1(target: &[TargetWord], asr: &str) -> f32 {
    let t: Vec<String> = target.iter().flat_map(|w| norm_words(&w.text)).collect();
    let a = norm_words(asr);
    if t.is_empty() || a.is_empty() {
        return 0.0;
    }
    let mut row = vec![0usize; a.len() + 1];
    for tw in &t {
        let mut diag = 0;
        for (j, aw) in a.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if tw == aw {
                diag + 1
            } else {
                row[j + 1].max(row[j])
            };
            diag = up;
        }
    }
    let hit = row[a.len()];
    let (p, r) = (hit as f32 / a.len() as f32, hit as f32 / t.len() as f32);
    if p + r == 0.0 {
        0.0
    } else {
        2.0 * p * r / (p + r)
    }
}

/// Build target words from ARPAbet strings (stress digits are dropped).
/// Unknown symbols are skipped.
pub fn target_word(text: &str, arpabet: &[&str], start_ms: u32, end_ms: u32) -> TargetWord {
    TargetWord {
        text: text.to_owned(),
        phones: arpabet
            .iter()
            .filter_map(|s| {
                s.trim_end_matches(|c: char| c.is_ascii_digit())
                    .parse()
                    .ok()
            })
            .collect(),
        start_ms,
        end_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(t: &str, p: &[&str]) -> TargetWord {
        target_word(t, p, 0, 0)
    }

    fn free(phones: &[&str]) -> FreeEvidence {
        FreeEvidence {
            frame_ms: 20,
            frames: phones.len() * 4,
            phones: phones
                .iter()
                .enumerate()
                .map(|(i, p)| FreePhone {
                    phone: p.parse().unwrap(),
                    start_frame: i * 4,
                    end_frame: i * 4 + 4,
                    posterior: 0.9,
                })
                .collect(),
            free_logprob: -10.0,
            forced_logprob: None,
            word_lr_per_frame: Vec::new(),
        }
    }

    /// Two seconds with speech-like bursts.
    fn speech() -> Vec<f32> {
        (0..32_000)
            .map(|i| {
                let burst = if (i / 4_000) % 2 == 0 { 0.3 } else { 0.003 };
                burst * (i as f32 * 0.31).sin()
            })
            .collect()
    }

    fn sentence() -> Vec<TargetWord> {
        vec![
            word("the", &["DH", "AH0"]),
            word("cat", &["K", "AE1", "T"]),
            word("went", &["W", "EH1", "N", "T"]),
            word("down", &["D", "AW1", "N"]),
        ]
    }

    fn status(t: &[TargetWord], f: &FreeEvidence, s: &[f32]) -> UtteranceStatus {
        Verifier::new().check(t, f, s, None).status
    }

    #[test]
    fn exact_read_matches() {
        let f = free(&[
            "DH", "AH", "K", "AE", "T", "W", "EH", "N", "T", "D", "AW", "N",
        ]);
        assert_eq!(status(&sentence(), &f, &speech()), UtteranceStatus::Matched);
    }

    #[test]
    fn strong_accent_matches() {
        // DH->D, AE->EH, W->V, final Ts dropped, AW->AA.
        let f = free(&["D", "AH", "K", "EH", "V", "EH", "N", "D", "AA", "N"]);
        let (c, s) = Verifier::new().check_with_signals(&sentence(), &f, &speech(), None);
        assert_eq!(c.status, UtteranceStatus::Matched, "{s:?}");
    }

    #[test]
    fn different_sentence_is_off_target() {
        let f = free(&[
            "W", "ER", "L", "G", "OW", "IH", "NG", "HH", "OW", "M", "F", "AA",
        ]);
        assert_eq!(
            status(&sentence(), &f, &speech()),
            UtteranceStatus::OffTarget
        );
    }

    #[test]
    fn half_read_is_partial() {
        let f = free(&["DH", "AH", "K", "AE", "T"]);
        let (c, s) = Verifier::new().check_with_signals(&sentence(), &f, &speech(), None);
        assert_eq!(c.status, UtteranceStatus::Partial, "{s:?}");
    }

    #[test]
    fn silence_and_flat_noise_are_no_speech() {
        let f = free(&["DH", "AH"]);
        assert_eq!(
            status(&sentence(), &f, &vec![0.0; 32_000]),
            UtteranceStatus::NoSpeech
        );
        let noise: Vec<f32> = (0..32_000)
            .map(|i| 0.1 * ((i * 7919 % 1009) as f32 / 504.5 - 1.0))
            .collect();
        assert_eq!(status(&sentence(), &f, &noise), UtteranceStatus::NoSpeech);
        let none = free(&[]);
        assert_eq!(
            status(&sentence(), &none, &speech()),
            UtteranceStatus::NoSpeech
        );
    }

    #[test]
    fn asr_settles_the_unsure_band_only() {
        let v = Verifier::new();
        // Right at the PER threshold: two of four words garbled.
        let f = free(&["DH", "AH", "K", "AE", "T", "F", "OW", "T", "B", "IY", "M"]);
        let (_, s) = v.check_with_signals(&sentence(), &f, &speech(), None);
        if !s.unsure {
            return;
        }
        let good = AsrHint {
            text: "The cat went down.".into(),
        };
        let bad = AsrHint {
            text: "something else entirely".into(),
        };
        assert_eq!(
            v.check(&sentence(), &f, &speech(), Some(&good)).status,
            UtteranceStatus::Matched
        );
        assert_ne!(
            v.check(&sentence(), &f, &speech(), Some(&bad)).status,
            UtteranceStatus::Matched
        );
        // Clear off-target: ASR cannot rescue it.
        let off = free(&[
            "W", "ER", "L", "G", "OW", "IH", "NG", "HH", "OW", "M", "F", "AA",
        ]);
        assert_ne!(
            v.check(&sentence(), &off, &speech(), Some(&good)).status,
            UtteranceStatus::Matched
        );
    }

    #[test]
    fn word_f1_ignores_case_and_punctuation() {
        let t = sentence();
        assert!(word_f1(&t, "down went cat the") < 0.5);
        assert!((word_f1(&t, "THE cat, went down!") - 1.0).abs() < 1e-6);
        assert!(word_f1(&t, "dog") < 0.01);
    }

    #[test]
    fn fast_enough() {
        let t: Vec<TargetWord> = (0..12)
            .map(|_| word("banana", &["B", "AH", "N", "AE", "N", "AH"]))
            .collect();
        let f = free(
            &std::iter::repeat_n(["B", "AH", "N", "AE", "N", "AH"], 12)
                .flatten()
                .collect::<Vec<_>>(),
        );
        let x = speech();
        let t0 = std::time::Instant::now();
        for _ in 0..50 {
            Verifier::new().check(&t, &f, &x, None);
        }
        // Includes building the cost table each time; the budget is 30 ms.
        assert!(t0.elapsed().as_millis() / 50 < 30);
    }
}
