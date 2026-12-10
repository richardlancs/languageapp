//! The scoring pipeline: text -> expected phones -> acoustic model -> CTC
//! alignment -> GOP features -> classifier -> [`ScoringResult`].
//!
//! # Score mapping (Phase 5A, strict)
//!
//! The mapping and every threshold are in [`crate::strict`], one table per
//! [`Strictness`] (`ScoreInput.strictness`, default `clear`). In short: phone
//! levels native / accented / wrong (scores 90-100, 50-85, 0-40); word =
//! `round(0.7 * min + 0.3 * mean)`; overall = mean of word scores, capped at 55
//! when a word holds a wrong phone, 0 when the utterance check fails.
//!
//! * Utterance check: a free phone decode ([`recognise`]) and per-word
//!   forced-vs-free evidence ([`forced_vs_free_with`]) run once per clip. When
//!   the check is not `Matched`, `words` keeps only the covered words.
//! * Insertions found by the free decode are reported as extra `Wrong` phones
//!   with `error = Insertion`.
//! * Times: frame index * 20 ms. A phone spans the frames that the CTC path
//!   assigns to it; CTC posteriors are peaky, so spans are shorter than the
//!   acoustic phone and gaps between phones belong to blank. A word runs from
//!   its first phone's start to its last phone's end.
//! * Audio under 200 ms, or too short to align the expected phones, gives
//!   `audio_quality.too_short = true`, no words, an overall score of 0 and
//!   `utterance_check.status = no_speech`.

use std::time::{Duration, Instant};

use clearspeak_domain::{
    AudioQuality, PhoneScore, PhoneToken, Phoneme, ProsodyDetail, ScoringResult, Strictness,
    WordScore,
};
use clearspeak_inference::{AcousticModel, InferenceError, LogPosteriors, MIN_SAMPLES, Vocab};
use clearspeak_mdd::{Classifier, SegmentFeatures, Verdict};
use clearspeak_speech::align::Emission;
use clearspeak_speech::gop::{AlignedPhone, align_utterance};
use clearspeak_speech::lexicon::{Lexicon, parse_phones};
use clearspeak_speech::recognise::{FreeDecode, WordEvidence, forced_vs_free_with, recognise};
use clearspeak_speech::text::{TextWord, lexicon_key, pronounce, tokenize};
use clearspeak_speech::tokens::PhoneVocab;
use clearspeak_speech::variants::segment_features;
use clearspeak_speech::{SpeechError, audio};
use uuid::Uuid;

use crate::prosody::{self, ProsodyInput, ProsodyModel, ProsodyOutput};
use crate::quality;
use crate::strict::{self, LevelVerdict};

/// Something that turns 16 kHz audio into frame log-posteriors. Implemented by
/// [`AcousticModel`]; tests use a fake.
pub trait AcousticBackend: Send + Sync {
    /// Model vocabulary.
    fn vocab(&self) -> &Vocab;
    /// Version string for `ScoringResult.model_version`.
    fn version(&self) -> &str;
    /// Frame-level `log_softmax` for raw samples in -1..1.
    fn log_posteriors(&self, samples: &[f32]) -> Result<LogPosteriors, InferenceError>;
}

impl AcousticBackend for AcousticModel {
    fn vocab(&self) -> &Vocab {
        AcousticModel::vocab(self)
    }
    fn version(&self) -> &str {
        AcousticModel::version(self)
    }
    fn log_posteriors(&self, samples: &[f32]) -> Result<LogPosteriors, InferenceError> {
        AcousticModel::log_posteriors(self, samples)
    }
}

/// Errors from [`Scorer::score`], each mapped to one gRPC status code.
#[derive(Debug, thiserror::Error)]
pub enum ScoreError {
    /// Bad request: empty text, unknown word, invalid phones, undecodable audio.
    #[error("{0}")]
    InvalidArgument(String),
    /// The model failed.
    #[error("inference failed: {0}")]
    Internal(String),
}

impl From<SpeechError> for ScoreError {
    fn from(e: SpeechError) -> Self {
        match e {
            SpeechError::MissingToken(_) | SpeechError::Lexicon { .. } => {
                ScoreError::Internal(e.to_string())
            }
            other => ScoreError::InvalidArgument(other.to_string()),
        }
    }
}

/// Caller-supplied phones for one word (`ScoreRequest.expected`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedPhones {
    /// The word as written.
    pub text: String,
    /// ARPAbet phones, vowels may carry a stress digit.
    pub phones: Vec<String>,
}

/// One scoring request in domain terms.
#[derive(Debug, Clone, Default)]
pub struct ScoreInput {
    /// Attempt id echoed into the result.
    pub attempt_id: Uuid,
    /// 16 kHz mono samples in -1..1.
    pub samples: Vec<f32>,
    /// Item text.
    pub text: String,
    /// Per-word phone overrides.
    pub expected: Vec<ExpectedPhones>,
    /// Learner L1 code, if known.
    pub l1: Option<String>,
    /// 16 kHz reference audio of the item (TTS or human), for intonation.
    pub reference: Option<Vec<f32>>,
    /// Word indices the item marks as carrying sentence (nuclear) stress.
    pub sentence_stress: Vec<u32>,
    /// Phase 5A verdict thresholds; `None` = [`Strictness::Clear`].
    pub strictness: Option<Strictness>,
}

/// A word ready for alignment.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedWord {
    /// The word as written.
    pub text: String,
    /// Pronunciation variants to align against.
    pub variants: Vec<Vec<PhoneToken>>,
}

/// Wall-clock split of one [`Scorer::score_timed`] call.
#[derive(Debug, Clone, Copy, Default)]
pub struct Timings {
    /// Text planning (lexicon lookups).
    pub plan: Duration,
    /// Acoustic model.
    pub inference: Duration,
    /// Alignment, GOP, classification, free decode and the strict mapping.
    pub align: Duration,
    /// Free phone decode and forced-vs-free evidence (part of `align`).
    pub recognise: Duration,
    /// Prosody (pitch tracking, syllables, stress, rhythm, intonation).
    pub prosody: Duration,
}

/// The scoring pipeline.
pub struct Scorer {
    model: Box<dyn AcousticBackend>,
    vocab: PhoneVocab,
    lexicon: Lexicon,
    classifier: Classifier,
    prosody: Option<ProsodyModel>,
    /// `SCORING_QUALITY_GATE` (see [`crate::quality`]); off by default.
    quality_gate: bool,
}

impl std::fmt::Debug for Scorer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scorer")
            .field("model", &self.model.version())
            .field("lexicon_words", &self.lexicon.len())
            .field("classifier", &self.classifier.version())
            .field(
                "prosody",
                &self.prosody.as_ref().map(|m| m.version.as_str()),
            )
            .finish()
    }
}

impl Scorer {
    /// Build a scorer with the committed prosody model. Fails if the model
    /// vocabulary lacks a token the phone mapping needs.
    pub fn new(
        model: Box<dyn AcousticBackend>,
        lexicon: Lexicon,
        classifier: Classifier,
    ) -> Result<Self, SpeechError> {
        let v = model.vocab();
        let vocab = PhoneVocab::new(v.blank_id, &v.labels)?;
        Ok(Self {
            model,
            vocab,
            lexicon,
            classifier,
            prosody: Some(ProsodyModel::builtin()),
            quality_gate: false,
        })
    }

    /// Turn the recording-quality gate ([`crate::quality`]) on or off.
    pub fn with_quality_gate(mut self, on: bool) -> Self {
        self.quality_gate = on;
        self
    }

    /// Whether the recording-quality gate is on.
    pub fn quality_gate(&self) -> bool {
        self.quality_gate
    }

    /// Replace the prosody model (`None` turns prosody off: no stress, no
    /// `ProsodyScore`, no `ProsodyDetail`).
    pub fn with_prosody(mut self, model: Option<ProsodyModel>) -> Self {
        self.prosody = model;
        self
    }

    /// The prosody model, if prosody is on.
    pub fn prosody_model(&self) -> Option<&ProsodyModel> {
        self.prosody.as_ref()
    }

    /// The phone classifier.
    pub fn classifier(&self) -> &Classifier {
        &self.classifier
    }

    /// `ScoringResult.model_version`: acoustic model and classifier versions.
    pub fn model_version(&self) -> String {
        format!("{}+{}", self.model.version(), self.classifier.version())
    }

    /// Turn the item text and overrides into words with pronunciation variants.
    /// Words come from `text`; an override replaces the lexicon for the first
    /// unused text word with the same lexicon key. With empty `text`, the
    /// override words themselves are the utterance.
    pub fn plan(
        &self,
        text: &str,
        expected: &[ExpectedPhones],
    ) -> Result<Vec<PlannedWord>, ScoreError> {
        let mut overrides: Vec<(String, &ExpectedPhones, bool)> = expected
            .iter()
            .map(|e| (lexicon_key(&e.text), e, false))
            .collect();
        let parse = |e: &ExpectedPhones| -> Result<Vec<PhoneToken>, ScoreError> {
            parse_phones(&e.phones.join(" ")).map_err(|reason| {
                ScoreError::InvalidArgument(
                    SpeechError::InvalidPhones {
                        word: e.text.clone(),
                        reason,
                    }
                    .to_string(),
                )
            })
        };
        let words: Vec<TextWord> = tokenize(text);
        if words.is_empty() {
            if expected.is_empty() {
                return Err(SpeechError::EmptyText.into());
            }
            return expected
                .iter()
                .map(|e| {
                    Ok(PlannedWord {
                        text: e.text.clone(),
                        variants: vec![parse(e)?],
                    })
                })
                .collect();
        }
        let mut out = Vec::with_capacity(words.len());
        for w in &words {
            let hit = overrides
                .iter_mut()
                .find(|(k, _, used)| !used && *k == w.key);
            let variants = match hit {
                Some((_, e, used)) => {
                    *used = true;
                    vec![parse(e)?]
                }
                None => pronounce(&self.lexicon, w)?,
            };
            out.push(PlannedWord {
                text: w.text.clone(),
                variants,
            });
        }
        if let Some((_, e, _)) = overrides.iter().find(|(_, _, used)| !used) {
            return Err(ScoreError::InvalidArgument(format!(
                "expected word {:?} does not match any word of target_text",
                e.text
            )));
        }
        Ok(out)
    }

    /// Syllables of `text` (usually one word) from the lexicon: the vowels of
    /// the first pronunciation of every word it plans to (numbers and
    /// hyphenated words included). `None` when a word has no pronunciation.
    pub fn syllables(&self, text: &str) -> Option<u32> {
        let words = self.plan(text, &[]).ok()?;
        words
            .iter()
            .map(|w| {
                w.variants
                    .first()
                    .map(|p| p.iter().filter(|t| t.stress.is_some()).count() as u32)
            })
            .sum()
    }

    /// Score one attempt.
    pub fn score(&self, input: &ScoreInput) -> Result<ScoringResult, ScoreError> {
        self.score_timed(input).map(|(r, _)| r)
    }

    /// Score one attempt and report where the time went.
    pub fn score_timed(&self, input: &ScoreInput) -> Result<(ScoringResult, Timings), ScoreError> {
        self.score_detailed(input).map(|d| (d.result, d.timings))
    }

    /// Score one attempt and also return its prosody detail (contour and
    /// syllables), when prosody is on and the audio could be aligned.
    pub fn score_with_detail(
        &self,
        input: &ScoreInput,
    ) -> Result<(ScoringResult, Option<ProsodyDetail>), ScoreError> {
        self.score_detailed(input)
            .map(|d| (d.result, d.prosody.map(|p| p.detail)))
    }

    /// Score one attempt and also return every phone's alignment and
    /// classifier features (for evaluation and parity tools).
    pub fn score_detailed(&self, input: &ScoreInput) -> Result<Detailed, ScoreError> {
        let mut timings = Timings::default();
        let t0 = Instant::now();
        let words = self.plan(&input.text, &input.expected)?;
        timings.plan = t0.elapsed();

        let strictness = input.strictness.unwrap_or_default();
        let table = strict::table(strictness);
        let mut quality = audio::quality(&input.samples);
        let empty = |quality: AudioQuality| ScoringResult {
            attempt_id: input.attempt_id,
            model_version: self.model_version(),
            audio_quality: AudioQuality {
                too_short: true,
                ..quality
            },
            words: Vec::new(),
            prosody: None,
            overall_0_100: 0,
            utterance_check: Some(strict::no_speech(words.len()).check),
            strictness: Some(strictness),
        };
        let done = |result, timings, phones| Detailed {
            result,
            timings,
            phones,
            segment: Vec::new(),
            verdicts: Vec::new(),
            levels: Vec::new(),
            evidence: Vec::new(),
            free: None,
            prosody: None,
            frames: 0,
        };
        if quality.too_short || input.samples.len() < MIN_SAMPLES {
            return Ok(done(empty(quality), timings, Vec::new()));
        }

        let t1 = Instant::now();
        let lp = self
            .model
            .log_posteriors(&input.samples)
            .map_err(|e| match e {
                InferenceError::TooShort(_) => ScoreError::InvalidArgument(e.to_string()),
                other => ScoreError::Internal(other.to_string()),
            })?;
        timings.inference = t1.elapsed();

        let t2 = Instant::now();
        let em = Emission::new(&lp.data, lp.frames, lp.vocab);
        let variants: Vec<Vec<Vec<PhoneToken>>> =
            words.iter().map(|w| w.variants.clone()).collect();
        let aligned = match align_utterance(&em, &self.vocab, &variants) {
            Ok(a) => a,
            Err(SpeechError::TooShort { .. }) => {
                quality.too_short = true;
                return Ok(done(empty(quality), timings, Vec::new()));
            }
            Err(e) => return Err(e.into()),
        };

        let l1 = input.l1.as_deref().filter(|s| !s.is_empty());
        let mut out_words: Vec<WordScore> = words
            .iter()
            .map(|w| WordScore {
                text: w.text.clone(),
                start_ms: 0,
                end_ms: 0,
                score_0_100: 0,
                stress: None,
                phones: Vec::new(),
            })
            .collect();
        let features: Vec<_> = aligned.phones.iter().map(|p| p.features.clone()).collect();
        let segment = if self.classifier.uses_segment_features() {
            let tokens: Vec<PhoneToken> = aligned.phones.iter().map(|p| p.token).collect();
            let spans: Vec<(usize, usize)> = aligned
                .phones
                .iter()
                .map(|p| (p.start_frame, p.end_frame))
                .collect();
            segment_features(&em, &self.vocab, &tokens, &spans)
        } else {
            Vec::new()
        };
        let seg = (!segment.is_empty()).then_some(segment.as_slice());
        let three_level = self.classifier.is_three_level();
        let verdicts = if three_level {
            Vec::new()
        } else {
            self.classifier.classify_utterance(&features, seg, l1)
        };
        let tr = Instant::now();
        let free = recognise(&em, &self.vocab);
        let evidence =
            forced_vs_free_with(&aligned, &free, &em, &self.vocab, &table.evidence_config());
        timings.recognise = tr.elapsed();
        let standin = || strict::check_utterance(aligned.phones.len(), &free, &evidence, table);
        let with_crate = || {
            let spans: Vec<(String, Vec<Phoneme>, u32, u32)> = words
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    let ps: Vec<_> = aligned.phones.iter().filter(|p| p.word == i).collect();
                    (
                        w.text.clone(),
                        ps.iter().map(|p| p.token.phoneme).collect(),
                        ps.first().map_or(0, |p| p.start_ms()),
                        ps.last().map_or(0, |p| p.end_ms()),
                    )
                })
                .collect();
            strict::check_with_crate(&spans, &free, &evidence, em.frames, &input.samples)
        };
        let outcome = match strict::verify_mode() {
            strict::VerifyMode::Standin => standin(),
            strict::VerifyMode::Crate => with_crate(),
            strict::VerifyMode::Both => strict::combine(standin(), with_crate()),
        };
        let levels = if three_level {
            strict::levels_v3(&self.classifier, &features, seg, l1, strictness, table)
        } else {
            strict::levels_for(&self.classifier, &verdicts, &features, table)
        };
        for (p, lv) in aligned.phones.iter().zip(&levels) {
            out_words[p.word].phones.push(PhoneScore {
                expected: p.token.phoneme,
                recognized: lv.recognized,
                start_ms: p.start_ms(),
                end_ms: p.end_ms(),
                gop: p.features.gop,
                score_0_100: lv.score,
                error: lv.error,
                confidence: lv.confidence.clamp(0.0, 1.0),
                level: Some(lv.level),
                p_accented: Some(lv.p_accented),
                p_wrong: Some(lv.p_wrong),
            });
        }
        for (w, e) in out_words.iter_mut().zip(&evidence) {
            strict::add_insertions(&mut w.phones, &e.insertions, table);
        }
        // Recording-quality gate: doubtful flags on a noisy recording become
        // `Unjudged`; scores may rise only boundedly toward the judged-only
        // score (`quality::lift`); a very noisy recording gets no score.
        let gp = &quality::PARAMS;
        let mut pre_gate: Option<Vec<WordScore>> = None;
        let gate = self.quality_gate.then(|| {
            let q = quality::estimate(&input.samples);
            if let Some(snr) = q.snr_db {
                quality.snr_db = snr.max(0.0);
            }
            let sev = quality::severity(&q, gp);
            pre_gate = (sev > 0.0).then(|| out_words.clone());
            (sev, quality::apply(&mut out_words, sev, gp))
        });
        if gate.as_ref().is_some_and(|(_, g)| g.hard) {
            let mut result = empty(quality);
            result.audio_quality.too_short = false;
            return Ok(done(result, timings, aligned.phones));
        }
        let severity = gate.as_ref().map_or(0.0, |(s, _)| *s);
        let mut gated: Vec<Vec<bool>> = match &gate {
            Some((_, g)) => g.gated.clone(),
            None => out_words
                .iter()
                .map(|w| vec![false; w.phones.len()])
                .collect(),
        };
        for (i, (w, g)) in out_words.iter_mut().zip(&gated).enumerate() {
            w.score_0_100 = strict::word_score(&w.phones, table);
            if let Some(pre) = pre_gate.as_ref().filter(|_| g.iter().any(|x| *x)) {
                let judged: Vec<_> = w
                    .phones
                    .iter()
                    .zip(g)
                    .filter(|(_, g)| !**g)
                    .map(|(p, _)| *p)
                    .collect();
                let ungated = strict::word_score(&pre[i].phones, table);
                let judged = if judged.is_empty() {
                    ungated
                } else {
                    strict::word_score(&judged, table)
                };
                let share = g.iter().filter(|x| **x).count() as f32 / g.len().max(1) as f32;
                w.score_0_100 = quality::lift(ungated, judged, share, severity, gp);
            }
            w.start_ms = w.phones.iter().map(|p| p.start_ms).min().unwrap_or(0);
            w.end_ms = w.phones.iter().map(|p| p.end_ms).max().unwrap_or(0);
        }
        timings.align = t2.elapsed();

        let t3 = Instant::now();
        let texts: Vec<String> = words.iter().map(|w| w.text.clone()).collect();
        let prosody = self.prosody.as_ref().map(|m| {
            let mut out = prosody::analyse(
                m,
                &ProsodyInput {
                    samples: &input.samples,
                    phones: &aligned.phones,
                    frames: em.frames,
                    words: &texts,
                    reference: input.reference.as_deref(),
                    sentence_stress: &input.sentence_stress,
                },
            );
            out.detail.attempt_id = input.attempt_id;
            out
        });
        if let Some(p) = &prosody {
            for (w, s) in out_words.iter_mut().zip(&p.word_stress) {
                w.stress = *s;
            }
        }
        timings.prosody = t3.elapsed();
        let status = outcome.check.status;
        if status != clearspeak_domain::UtteranceStatus::Matched {
            fn keep<T>(v: Vec<T>, covered: &[bool]) -> Vec<T> {
                v.into_iter()
                    .zip(covered)
                    .filter_map(|(x, c)| c.then_some(x))
                    .collect()
            }
            gated = keep(gated, &outcome.covered);
            pre_gate = pre_gate.map(|p| keep(p, &outcome.covered));
            out_words = keep(out_words, &outcome.covered);
        }
        let overall_0_100 = match (&gate, &pre_gate) {
            (Some((_, g)), Some(pre)) if g.n_gated > 0 => {
                let ungated = strict::overall(pre, status, table);
                let judged = quality::judged(&out_words, &gated);
                let judged = if judged.is_empty() {
                    ungated
                } else {
                    strict::overall(&judged, status, table)
                };
                let share = g.n_gated as f32 / g.n_target.max(1) as f32;
                quality::lift(ungated, judged, share, severity, gp)
            }
            _ => strict::overall(&out_words, status, table),
        };
        let result = ScoringResult {
            attempt_id: input.attempt_id,
            model_version: self.model_version(),
            audio_quality: quality,
            words: out_words,
            prosody: prosody.as_ref().and_then(|p| p.score),
            overall_0_100,
            utterance_check: Some(outcome.check),
            strictness: Some(strictness),
        };
        debug_assert!(result.validate().is_ok());
        Ok(Detailed {
            result,
            timings,
            phones: aligned.phones,
            segment,
            verdicts,
            levels,
            evidence,
            free: Some(free),
            prosody,
            frames: em.frames,
        })
    }
}

/// Output of [`Scorer::score_detailed`].
#[derive(Debug, Clone)]
pub struct Detailed {
    /// The scoring result.
    pub result: ScoringResult,
    /// Where the time went.
    pub timings: Timings,
    /// Every expected phone in order, with its span and classifier features
    /// (empty when the audio was too short).
    pub phones: Vec<AlignedPhone>,
    /// Segment features per phone (empty unless the classifier uses them).
    pub segment: Vec<SegmentFeatures>,
    /// Classifier verdict per phone, at full precision.
    pub verdicts: Vec<Verdict>,
    /// Three-level verdict per expected phone (same order as `phones`; the
    /// result's words also hold inserted phones, which are not here).
    pub levels: Vec<LevelVerdict>,
    /// Forced-vs-free evidence per target word.
    pub evidence: Vec<WordEvidence>,
    /// The free phone decode (`None` when the audio was too short).
    pub free: Option<FreeDecode>,
    /// Prosody output (with per-word features), when prosody is on.
    pub prosody: Option<ProsodyOutput>,
    /// Acoustic frames (0 when the audio was too short).
    pub frames: usize,
}

/// The pre-5A phone score, `round(100 * (1 - p_error))`. Kept for tools that
/// compare against the v1 mapping; the scorer uses [`crate::strict`].
pub fn phone_score(p_error: f32) -> u8 {
    (100.0 * (1.0 - p_error.clamp(0.0, 1.0))).round() as u8
}

/// Rounded mean of 0-100 scores (0 for none).
pub fn mean_score(s: &[u8]) -> u8 {
    if s.is_empty() {
        return 0;
    }
    let sum: u32 = s.iter().map(|&v| v as u32).sum();
    ((sum as f32 / s.len() as f32).round() as u32).min(100) as u8
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use clearspeak_domain::{PhoneLevel, Phoneme, UtteranceStatus};

    /// A fake acoustic model: the vocabulary is blank plus every token the phone
    /// mapping needs; posteriors spell out `script` (one token per 20 ms frame,
    /// cycling) with probability 0.999. Optionally sleeps to test deadlines.
    pub(crate) struct FakeModel {
        vocab: Vocab,
        pub(crate) script: Vec<Option<&'static str>>,
        pub(crate) delay: Duration,
    }

    impl FakeModel {
        pub(crate) fn new(script: Vec<Option<&'static str>>) -> Self {
            let mut labels = vec!["<pad>".to_owned()];
            for p in Phoneme::ALL {
                for t in clearspeak_speech::tokens::posterior_tokens(p) {
                    labels.push(t.to_owned());
                }
            }
            Self {
                vocab: Vocab {
                    blank_id: 0,
                    labels,
                },
                script,
                delay: Duration::ZERO,
            }
        }
    }

    impl AcousticBackend for FakeModel {
        fn vocab(&self) -> &Vocab {
            &self.vocab
        }
        fn version(&self) -> &str {
            "fake"
        }
        fn log_posteriors(&self, samples: &[f32]) -> Result<LogPosteriors, InferenceError> {
            std::thread::sleep(self.delay);
            let frames = samples.len() / 320;
            let v = self.vocab.labels.len();
            let lo = (0.001f32 / (v - 1) as f32).ln();
            let mut data = vec![lo; frames * v];
            for t in 0..frames {
                let id = match self.script[t % self.script.len()] {
                    None => 0,
                    Some(tok) => self.vocab.labels.iter().position(|l| l == tok).unwrap(),
                };
                data[t * v + id] = 0.999f32.ln();
            }
            Ok(LogPosteriors {
                frames,
                vocab: v,
                data,
            })
        }
    }

    pub(crate) fn lexicon() -> Lexicon {
        Lexicon::parse_cmudict("cat K AE1 T\nthe DH AH0\nthe(2) DH IY0\ncar K AA1 R\n").unwrap()
    }

    pub(crate) fn speech(secs: f32) -> Vec<f32> {
        (0..(16000.0 * secs) as usize)
            .map(|i| (i as f32 * 0.05).sin() * 0.3)
            .collect()
    }

    pub(crate) fn scorer(script: Vec<Option<&'static str>>) -> Scorer {
        Scorer::new(
            Box::new(FakeModel::new(script)),
            lexicon(),
            Classifier::threshold_baseline(),
        )
        .unwrap()
    }

    fn input(text: &str, secs: f32) -> ScoreInput {
        ScoreInput {
            attempt_id: Uuid::nil(),
            samples: speech(secs),
            text: text.into(),
            expected: Vec::new(),
            l1: Some("zh".into()),
            ..Default::default()
        }
    }

    #[test]
    fn scores_a_clean_utterance_and_validates() {
        // "the cat": ð ə k æ t, then silence (10 frames, 0.2 s), over 0.4 s.
        let s = scorer(vec![
            None,
            Some("ð"),
            Some("ə"),
            None,
            Some("k"),
            Some("æ"),
            Some("æ"),
            Some("t"),
            None,
            None,
        ]);
        let r = s.score(&input("The cat.", 0.2)).unwrap();
        r.validate().unwrap();
        assert_eq!(r.model_version, "fake+mdd-threshold-p0");
        assert_eq!(r.words.len(), 2);
        assert_eq!(r.words[0].text, "The");
        assert_eq!(r.words[0].phones.len(), 2);
        assert_eq!(r.words[1].phones[0].expected, Phoneme::K);
        assert_eq!(r.words[1].start_ms, 80);
        assert_eq!(r.words[1].end_ms, 160);
        assert!(r.overall_0_100 >= 99, "{}", r.overall_0_100);
        assert!(
            r.words
                .iter()
                .flat_map(|w| &w.phones)
                .all(|p| p.error.is_none())
        );
    }

    #[test]
    fn flags_a_substituted_vowel() {
        // "cat" spoken with ɛ instead of æ.
        let mut script = vec![None, Some("k"), Some("ɛ"), Some("t")];
        script.extend([None; 6]);
        let s = scorer(script);
        let r = s.score(&input("cat", 0.2)).unwrap();
        let ae = &r.words[0].phones[1];
        assert_eq!(ae.expected, Phoneme::Ae);
        assert_eq!(ae.error, Some(clearspeak_domain::PhoneError::Substitution));
        assert_eq!(ae.recognized, Some(Phoneme::Eh));
        assert!(ae.score_0_100 < 50);
        assert!(r.words[0].score_0_100 < 100);
    }

    #[test]
    fn plan_errors_and_overrides() {
        let s = scorer(vec![None]);
        assert!(matches!(
            s.plan("  ", &[]),
            Err(ScoreError::InvalidArgument(_))
        ));
        let e = s.plan("the zorblat", &[]).unwrap_err();
        assert!(e.to_string().contains("zorblat"), "{e}");
        let ov = ExpectedPhones {
            text: "Zorblat".into(),
            phones: vec!["Z".into(), "AO1".into(), "R".into()],
        };
        let p = s.plan("the zorblat", std::slice::from_ref(&ov)).unwrap();
        assert_eq!(p[1].variants.len(), 1);
        assert_eq!(p[0].variants.len(), 2);
        let bad = ExpectedPhones {
            text: "cat".into(),
            phones: vec!["K".into(), "XX".into()],
        };
        assert!(matches!(
            s.plan("cat", &[bad]),
            Err(ScoreError::InvalidArgument(_))
        ));
        let stray = ExpectedPhones {
            text: "dog".into(),
            phones: vec!["D".into()],
        };
        assert!(s.plan("cat", std::slice::from_ref(&stray)).is_err());
        assert_eq!(s.plan("", &[stray]).unwrap()[0].text, "dog");
    }

    /// The words of `syllables_from_the_lexicon`, as CMUdict lists them.
    const SYLLABLE_DICT: &str = "every EH1 V ER0 IY0
every(2) EH1 V R IY0
fire F AY1 ER0
fire(2) F AY1 R
business B IH1 Z N AH0 S
business(2) B IH1 Z N IH0 S
created K R IY0 EY1 T AH0 D
people P IY1 P AH0 L
rhythm R IH1 DH AH0 M
queue K Y UW1
asked AE1 S K T
well W EH1 L
known N OW1 N
";

    fn expect_syllables(s: &Scorer) {
        for (w, n) in [
            ("every", 3),
            ("fire", 2),
            ("business", 2),
            ("created", 3),
            ("people", 2),
            ("rhythm", 2),
            ("queue", 1),
            ("Asked,", 1),
            ("well-known", 2),
        ] {
            assert_eq!(s.syllables(w), Some(n), "{w}");
        }
    }

    #[test]
    fn syllables_from_the_lexicon() {
        let s = Scorer::new(
            Box::new(FakeModel::new(vec![None])),
            Lexicon::parse_cmudict(SYLLABLE_DICT).unwrap(),
            Classifier::threshold_baseline(),
        )
        .unwrap();
        expect_syllables(&s);
        // Unknown words: no lexicon count (fluency falls back to spelling).
        assert_eq!(s.syllables("zorblat"), None);
        assert_eq!(s.syllables(""), None);
        // The real CMUdict, when the environment points at it.
        if let Ok(p) = std::env::var("LEXICON_PATH") {
            let full = Scorer::new(
                Box::new(FakeModel::new(vec![None])),
                Lexicon::load_cmudict(std::path::Path::new(&p)).unwrap(),
                Classifier::threshold_baseline(),
            )
            .unwrap();
            expect_syllables(&full);
            // Numbers go through the planner's number reading: 42 = "forty two".
            assert_eq!(full.syllables("42"), Some(3), "forty two");
        }
    }

    #[test]
    fn quality_gate_is_off_by_default_and_inert_on_clean_audio() {
        let mut script = vec![None, Some("k"), Some("ɛ"), Some("t")];
        script.resize(20, None);
        // 0.1 s of signal, then 0.3 s of near silence: a high SNR.
        let mut samples = speech(0.1);
        samples.extend(vec![1e-4; 4_800]);
        let inp = ScoreInput {
            samples,
            ..input("cat", 0.4)
        };
        let off = scorer(script.clone());
        assert!(!off.quality_gate());
        let a = off.score(&inp).unwrap();
        let b = scorer(script).with_quality_gate(true).score(&inp).unwrap();
        b.validate().unwrap();
        assert_eq!(a.words, b.words);
        assert_eq!(a.overall_0_100, b.overall_0_100);
        assert_eq!(a.utterance_check, b.utterance_check);
        assert!(b.audio_quality.snr_db > 40.0, "{}", b.audio_quality.snr_db);
    }

    #[test]
    fn quality_gate_withholds_the_score_on_unusable_audio() {
        // A steady signal with no pause reads as noise (SNR about 0 dB, severity 1):
        // no score, the learner is asked to record again.
        let mut script = vec![None, Some("k"), Some("ɛ"), Some("t")];
        script.resize(20, None);
        let inp = input("cat", 0.4);
        let r = scorer(script.clone())
            .with_quality_gate(true)
            .score(&inp)
            .unwrap();
        r.validate().unwrap();
        assert!(r.audio_quality.snr_db < 1.0, "{}", r.audio_quality.snr_db);
        assert!(!r.audio_quality.too_short);
        assert_eq!(r.overall_0_100, 0);
        assert!(r.words.is_empty());
        assert_eq!(
            r.utterance_check.as_ref().map(|c| c.status),
            Some(UtteranceStatus::NoSpeech)
        );
        // Gate off: the same clip is scored as before.
        let off = scorer(script).score(&inp).unwrap();
        assert!(!off.words.is_empty());
    }

    #[test]
    fn quality_gate_never_scores_above_the_ungated_score_plus_its_cap() {
        // Moderate noise (severity strictly between 0 and the withholding
        // threshold): every word and the overall stay within the bounded lift.
        let mut script = vec![None, Some("k"), Some("ɛ"), Some("t")];
        script.resize(20, None);
        // 0.2 s of signal, 0.2 s at 0.15 x the amplitude: about 13 dB, in the ramp.
        let mut samples = speech(0.2);
        samples.extend(speech(0.2).iter().map(|v| v * 0.15));
        let inp = ScoreInput {
            samples,
            ..input("cat", 0.4)
        };
        let q = crate::quality::estimate(&inp.samples);
        let sev = crate::quality::severity(&q, &crate::quality::PARAMS);
        assert!(
            sev > 0.0 && sev < crate::quality::PARAMS.withhold_severity,
            "moderate severity expected, got {sev} ({q:?})"
        );
        let off = scorer(script.clone()).score(&inp).unwrap();
        let on = scorer(script).with_quality_gate(true).score(&inp).unwrap();
        on.validate().unwrap();
        let cap = crate::quality::PARAMS.lift_cap_per_severity * sev + 0.5;
        assert!(f32::from(on.overall_0_100) <= f32::from(off.overall_0_100) + cap);
        assert!(
            on.overall_0_100 >= off.overall_0_100,
            "never below the ungated score"
        );
        assert_eq!(on.words.len(), off.words.len());
        for (a, b) in on.words.iter().zip(&off.words) {
            assert!(f32::from(a.score_0_100) <= f32::from(b.score_0_100) + cap);
        }
    }

    #[test]
    fn short_audio_is_too_short_not_an_error() {
        let s = scorer(vec![None]);
        let r = s.score(&input("cat", 0.1)).unwrap();
        assert!(r.audio_quality.too_short);
        assert!(r.words.is_empty());
        r.validate().unwrap();
    }

    fn all_phones(r: &ScoringResult) -> Vec<&PhoneScore> {
        r.words.iter().flat_map(|w| &w.phones).collect()
    }

    #[test]
    fn clean_read_is_native_matched_and_echoes_strictness() {
        let mut script = vec![None, Some("k"), Some("æ"), Some("t")];
        script.resize(10, None);
        let s = scorer(script);
        let r = s.score(&input("cat", 0.2)).unwrap();
        r.validate().unwrap();
        let check = r.utterance_check.as_ref().unwrap();
        assert_eq!(check.status, UtteranceStatus::Matched);
        assert_eq!(check.target_coverage_0_1, 1.0);
        assert_eq!(
            check.recognised_phones.as_deref().unwrap(),
            ["K".to_owned(), "AE".into(), "T".into()]
        );
        assert_eq!(r.strictness, Some(Strictness::Clear));
        for p in all_phones(&r) {
            assert_eq!(p.level, Some(PhoneLevel::Native));
            assert!(p.error.is_none());
            assert!(p.p_accented.is_some() && p.p_wrong.is_some());
            assert!((90..=100).contains(&p.score_0_100));
            assert!(p.confidence >= 0.5, "judged phones are shown");
        }
        assert!(r.overall_0_100 >= 90, "{}", r.overall_0_100);

        let mut near = input("cat", 0.2);
        near.strictness = Some(Strictness::NearNative);
        let r = s.score(&near).unwrap();
        assert_eq!(r.strictness, Some(Strictness::NearNative));
        r.validate().unwrap();
    }

    #[test]
    fn a_wrong_phone_caps_the_overall_score() {
        let mut script = vec![None, Some("k"), Some("ɛ"), Some("t")];
        script.resize(10, None);
        let r = scorer(script).score(&input("cat", 0.2)).unwrap();
        r.validate().unwrap();
        let ae = &r.words[0].phones[1];
        assert_eq!(ae.level, Some(PhoneLevel::Wrong));
        assert!(ae.score_0_100 <= 40);
        assert!(ae.error.is_some());
        // Native phones keep error = None.
        assert!(r.words[0].phones[0].error.is_none());
        // Word: 0.7 * min + 0.3 * mean, far below the old mean.
        assert!(r.words[0].score_0_100 <= 55, "{}", r.words[0].score_0_100);
        assert!(r.overall_0_100 <= 55, "{}", r.overall_0_100);
    }

    #[test]
    fn off_target_audio_scores_zero_with_no_words() {
        // The audio says "the", the target is "cat".
        let mut script = vec![None, Some("ð"), Some("ə"), Some("ð"), Some("ə")];
        script.resize(10, None);
        let r = scorer(script).score(&input("cat", 0.2)).unwrap();
        r.validate().unwrap();
        let check = r.utterance_check.as_ref().unwrap();
        assert_eq!(check.status, UtteranceStatus::OffTarget, "{check:?}");
        assert_eq!(r.overall_0_100, 0);
        assert!(r.words.is_empty());
    }

    #[test]
    fn partial_read_keeps_only_covered_words() {
        // "the cat" expected, only "the" said.
        let mut script = vec![None, Some("ð"), Some("ə")];
        script.resize(10, None);
        let r = scorer(script).score(&input("the cat", 0.2)).unwrap();
        r.validate().unwrap();
        let check = r.utterance_check.as_ref().unwrap();
        assert_eq!(check.status, UtteranceStatus::Partial, "{check:?}");
        assert_eq!(check.target_coverage_0_1, 0.5);
        assert_eq!(r.overall_0_100, 0);
        assert_eq!(r.words.len(), 1);
        assert_eq!(r.words[0].text, "the");
    }

    #[test]
    fn silence_is_no_speech() {
        let r = scorer(vec![None]).score(&input("cat", 0.4)).unwrap();
        r.validate().unwrap();
        let status = r.utterance_check.as_ref().unwrap().status;
        assert_eq!(status, UtteranceStatus::NoSpeech);
        assert_eq!(r.overall_0_100, 0);
        // Too-short audio is no speech too.
        let r = scorer(vec![None]).score(&input("cat", 0.1)).unwrap();
        assert_eq!(r.utterance_check.unwrap().status, UtteranceStatus::NoSpeech);
        assert_eq!(r.strictness, Some(Strictness::Clear));
    }

    #[test]
    fn an_added_vowel_is_an_insertion() {
        // "cat" said as "k æ t t ə": a vowel added after the final consonant.
        let mut script = vec![None, Some("k"), Some("æ"), Some("t"), Some("t"), Some("ə")];
        script.resize(10, None);
        let r = scorer(script).score(&input("cat", 0.2)).unwrap();
        r.validate().unwrap();
        assert_eq!(
            r.utterance_check.as_ref().unwrap().status,
            UtteranceStatus::Matched
        );
        let w = &r.words[0];
        assert_eq!(w.phones.len(), 4, "{:?}", w.phones);
        let ins = &w.phones[3];
        assert_eq!(ins.error, Some(clearspeak_domain::PhoneError::Insertion));
        assert_eq!(ins.level, Some(PhoneLevel::Wrong));
        assert_eq!(ins.expected, Phoneme::Ah);
        assert!(ins.start_ms >= w.phones[2].start_ms);
        assert!(r.overall_0_100 <= 55);
        // The three expected phones are still native.
        assert!(
            w.phones[..3]
                .iter()
                .all(|p| p.level == Some(PhoneLevel::Native))
        );
    }

    #[test]
    fn strictness_moves_the_stand_in_levels() {
        let f = clearspeak_mdd::PhoneFeatures {
            expected: Phoneme::Ae,
            prev: None,
            next: None,
            gop: -5.0,
            mean_log_posteriors: {
                let mut m = [-10.0; 39];
                m[Phoneme::ALL.iter().position(|p| *p == Phoneme::Eh).unwrap()] = -0.1;
                m
            },
            duration_ms: 60,
            frames: 3,
            index_in_word: 1,
            word_len: 3,
            stress: Some(1),
        };
        let c = Classifier::threshold_baseline();
        let flagged = Verdict {
            error: Some(clearspeak_domain::PhoneError::Substitution),
            recognized: Some(Phoneme::Eh),
            p_error: 0.1,
            confidence: 0.1,
        };
        // Baseline threshold 0.5. Clear (wrong at 0.075): wrong, as the classifier said.
        let clear = strict::levels_for(
            &c,
            &[flagged],
            std::slice::from_ref(&f),
            strict::table(Strictness::Clear),
        );
        assert_eq!(clear[0].level, PhoneLevel::Wrong);
        // Old confidence 0.1 would hide it; the new one shows it.
        assert!(clear[0].confidence >= 0.5);
        // Intelligible (wrong at 0.15): only accented, no error.
        let int = strict::levels_for(
            &c,
            &[flagged],
            std::slice::from_ref(&f),
            strict::table(Strictness::Intelligible),
        );
        assert_eq!(int[0].level, PhoneLevel::Accented);
        assert_eq!(int[0].error, None);
        assert_eq!(int[0].recognized, Some(Phoneme::Ae));
        // Near native (wrong at 0.06): an unflagged 0.065 is wrong, typed
        // from the best competing phone.
        let passed = Verdict {
            error: None,
            recognized: Some(Phoneme::Ae),
            p_error: 0.065,
            confidence: 0.1,
        };
        let nn = strict::levels_for(
            &c,
            &[passed],
            std::slice::from_ref(&f),
            strict::table(Strictness::NearNative),
        );
        assert_eq!(nn[0].level, PhoneLevel::Wrong);
        assert_eq!(
            nn[0].error,
            Some(clearspeak_domain::PhoneError::Substitution)
        );
        assert_eq!(nn[0].recognized, Some(Phoneme::Eh));
    }

    #[test]
    fn score_mapping() {
        assert_eq!(phone_score(0.0), 100);
        assert_eq!(phone_score(0.5), 50);
        assert_eq!(phone_score(1.0), 0);
        assert_eq!(mean_score(&[100, 50]), 75);
        assert_eq!(mean_score(&[]), 0);
    }
}
