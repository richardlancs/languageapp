//! The free-speech pipeline: VAD chunks -> ASR per chunk -> word triage ->
//! segments -> runs of scorable words scored as read speech -> merge.
//!
//! # Word triage (no verdict inside a low-confidence region)
//!
//! Every recognised word (fillers aside, which only count as filled pauses)
//! ends up either scored or with exactly one reason:
//! 1. `no_speech`: the VAD finds speech in under 20 % of the word's span (a
//!    Whisper hallucination over silence).
//! 2. `asr_confidence`: mean token probability below `min_asr_confidence`.
//! 3. `out_of_vocabulary`: the lexicon has no pronunciation.
//! 4. `audio_quality`: its run's speech is under [`MIN_SEGMENT_SNR_DB`] above
//!    the answer's noise floor, or clips.
//! 5. `alignment_failed`: the scorer rejected the run, returned the wrong
//!    number of words, aligned a word to no phones or more than
//!    [`ALIGN_TOLERANCE_MS`] outside its ASR span, or scored every word of a
//!    run of three or more under [`IMPLAUSIBLE_RUN_SCORE`] (the words the ASR
//!    heard are not what the audio holds).
//!
//! Words with a reason are cut out of the audio: a segment is split into runs
//! of consecutive scorable words, and each run is scored alone over its own
//! slice (its ASR span plus [`SEGMENT_PAD_MS`], never reaching into an
//! excluded neighbour), so an unscored word never distorts its neighbours'
//! alignment. A stretch of at least [`UNRECOGNISED_SPEECH_MS`] where the VAD
//! hears speech but the ASR returned no word gets an `asr_confidence` region
//! with no words (`word_start == word_end`).
//!
//! # Strict phone check
//!
//! With a [`FreePhoneSource`] (`with_phone_source`), every scored word is also
//! compared with the free phone decode of its span ([`strict`]): where Whisper's
//! word and the phones disagree strongly, the phones the scorer called fine are
//! marked `Wrong` or `Accented`. Whisper sees no earlier transcript as a prompt
//! unless `with_previous_text_prompt(true)`; it only gets the request hint.
//!
//! # Confidence merge
//!
//! A scored phone's `confidence` is the minimum of the classifier's confidence
//! and its word's ASR confidence, so downstream consumers (UI verdict
//! threshold, learner-model evidence weights) treat an uncertain transcript as
//! uncertain evidence.

use std::sync::Arc;

use clearspeak_asr::{Asr, AsrRequest, is_filler, normalise_word};
use clearspeak_domain::{
    Accent, AsrWord, AudioQuality, FreeSpeechResult, FreeSpeechTask, FreeSpeechWord,
    LowConfidenceReason, LowConfidenceRegion, MAX_FREE_SPEECH_MS, ProsodyScore, WordScore,
};
use uuid::Uuid;

use crate::backend::{IntelligibilityHook, SegmentError, SegmentRequest, SegmentScorer};
use crate::strict::{self, FreePhoneSource, StrictConfig};
use crate::vad::{FRAME, Vad, VadConfig};
use crate::{
    FreeSpeechConfig, FreeSpeechError, FreeSpeechInput, FreeSpeechScorer, fluency,
    low_confidence_regions, segment,
};

/// Audio kept around a run of words when it is sliced out, milliseconds.
pub const SEGMENT_PAD_MS: u32 = 150;
/// How far an aligned word may sit outside its ASR span, milliseconds.
pub const ALIGN_TOLERANCE_MS: u32 = 300;
/// Minimum speech-over-noise ratio of a run, dB.
pub const MIN_SEGMENT_SNR_DB: f32 = 10.0;
/// Words with less VAD speech than this share of their span are `no_speech`.
pub const MIN_WORD_SPEECH_RATIO: f32 = 0.2;
/// A run of 3+ words all scoring below this is an alignment failure.
pub const IMPLAUSIBLE_RUN_SCORE: u8 = 10;
/// Speech outside every recognised word longer than this becomes a region, milliseconds.
pub const UNRECOGNISED_SPEECH_MS: u32 = 1_000;
/// Pipeline version (prefix of `FreeSpeechResult.model_version`).
pub const PIPELINE_VERSION: &str = "freespeech-1";
/// Default ASR deadline per chunk, milliseconds.
pub const DEFAULT_ASR_TIMEOUT_MS: u64 = 20_000;
/// Words of the previous chunk passed to the ASR as context.
const PROMPT_CONTEXT_WORDS: usize = 24;

fn ms_of(samples: usize) -> u32 {
    u32::try_from(samples as u64 * 1000 / 16_000).unwrap_or(u32::MAX)
}

fn samples_of(ms: u32) -> usize {
    ms as usize * 16
}

/// What a session or a whole answer is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Task.
    pub task: FreeSpeechTask,
    /// Learner L1.
    pub l1: Option<String>,
    /// Target accent (the read-speech scorer aligns US and UK variants).
    pub target_accent: Accent,
    /// Prompt words to bias the ASR.
    pub hint: Option<String>,
    /// Audio quality measured at ingest.
    pub audio_quality: AudioQuality,
}

impl Meta {
    /// Meta of a whole-answer input.
    pub fn of(input: &FreeSpeechInput) -> Self {
        Self {
            attempt_id: input.attempt_id,
            task: input.task,
            l1: input.l1.clone(),
            target_accent: input.target_accent,
            hint: input.hint.clone(),
            audio_quality: input.audio_quality,
        }
    }
}

/// A recognised word before scoring.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub(crate) word: FreeSpeechWord,
    pub(crate) key: String,
    pub(crate) reason: Option<LowConfidenceReason>,
    /// Lowest Whisper token probability of the word (1.0 when unknown).
    pub(crate) min_token_prob: f32,
}

/// One chunk after ASR.
#[derive(Debug, Clone)]
pub(crate) struct AsrChunk {
    pub(crate) start_ms: u32,
    pub(crate) end_ms: u32,
    pub(crate) samples: Vec<f32>,
    pub(crate) words: Vec<Candidate>,
    pub(crate) fillers: u32,
    /// Unrecognised speech `(start, end, index of the next word in the chunk)`.
    pub(crate) unrecognised: Vec<(u32, u32, usize)>,
    pub(crate) text: String,
}

/// One chunk after scoring.
#[derive(Debug, Clone, Default)]
pub(crate) struct ChunkOut {
    pub(crate) words: Vec<FreeSpeechWord>,
    pub(crate) reasons: Vec<Option<LowConfidenceReason>>,
    pub(crate) fillers: u32,
    pub(crate) prosody: Vec<(ProsodyScore, u32)>,
    pub(crate) unrecognised: Vec<(u32, u32, usize)>,
    pub(crate) text: String,
}

/// The pipeline. Cheap to share behind an `Arc`.
pub struct Pipeline {
    asr: Arc<dyn Asr>,
    scorer: Arc<dyn SegmentScorer>,
    cfg: FreeSpeechConfig,
    vad: VadConfig,
    intelligibility: Option<Arc<dyn IntelligibilityHook>>,
    asr_timeout_ms: u64,
    phones: Option<(Arc<dyn FreePhoneSource>, StrictConfig)>,
    previous_text_prompt: bool,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipeline")
            .field("asr", &self.asr.model_version())
            .field("scorer", &self.scorer.model_version())
            .field("cfg", &self.cfg)
            .field("vad", &self.vad)
            .finish()
    }
}

impl Pipeline {
    /// Pipeline over `asr` and the read-speech `scorer`, default tunables.
    pub fn new(asr: Arc<dyn Asr>, scorer: Arc<dyn SegmentScorer>) -> Self {
        Self {
            asr,
            scorer,
            cfg: FreeSpeechConfig::default(),
            vad: VadConfig::default(),
            intelligibility: None,
            asr_timeout_ms: DEFAULT_ASR_TIMEOUT_MS,
            phones: None,
            previous_text_prompt: false,
        }
    }

    /// Turn on the strict phone check (see the module docs).
    pub fn with_phone_source(
        mut self,
        source: Option<Arc<dyn FreePhoneSource>>,
        cfg: StrictConfig,
    ) -> Self {
        self.phones = source.map(|s| (s, cfg));
        self
    }

    /// Feed each chunk's transcript to the next chunk's Whisper as a prompt
    /// (off by default: Whisper then repeats and "corrects" towards what it
    /// wrote before).
    pub fn with_previous_text_prompt(mut self, on: bool) -> Self {
        self.previous_text_prompt = on;
        self
    }

    /// Replace the tunables.
    pub fn with_config(mut self, cfg: FreeSpeechConfig) -> Self {
        self.cfg = cfg;
        self
    }

    /// Replace the VAD / chunking tunables.
    pub fn with_vad(mut self, vad: VadConfig) -> Self {
        self.vad = vad;
        self
    }

    /// Score intelligibility on final results.
    pub fn with_intelligibility(mut self, hook: Option<Arc<dyn IntelligibilityHook>>) -> Self {
        self.intelligibility = hook;
        self
    }

    /// The tunables.
    pub fn config(&self) -> FreeSpeechConfig {
        self.cfg
    }

    /// VAD tunables.
    pub fn vad_config(&self) -> VadConfig {
        self.vad
    }

    /// `FreeSpeechResult.model_version`.
    pub fn model_version(&self) -> String {
        format!("{PIPELINE_VERSION}+{}", self.scorer.model_version())
    }

    /// ASR model version.
    pub fn asr_model_version(&self) -> String {
        self.asr.model_version().to_string()
    }

    /// The prompt for the chunk after one whose transcript was `prev`.
    pub(crate) fn next_prompt(&self, hint: Option<&str>, prev: &str) -> Option<String> {
        let prev = if self.previous_text_prompt { prev } else { "" };
        let tail: Vec<&str> = prev.split_whitespace().collect();
        let tail = tail[tail.len().saturating_sub(PROMPT_CONTEXT_WORDS)..].join(" ");
        let p = match hint.filter(|h| !h.trim().is_empty()) {
            Some(h) if !tail.is_empty() => format!("{h} {tail}"),
            Some(h) => h.to_string(),
            None => tail,
        };
        (!p.is_empty()).then_some(p)
    }

    /// Transcribe and triage one chunk (`samples` start at `start_sample` of the answer).
    pub(crate) async fn asr_chunk(
        &self,
        vad: &Vad,
        start_sample: usize,
        samples: Vec<f32>,
        prompt: Option<String>,
    ) -> Result<AsrChunk, FreeSpeechError> {
        let start_ms = ms_of(start_sample);
        let end_ms = ms_of(start_sample + samples.len());
        let mut chunk = AsrChunk {
            start_ms,
            end_ms,
            samples,
            words: Vec::new(),
            fillers: 0,
            unrecognised: Vec::new(),
            text: String::new(),
        };
        let speech_ms = vad.speech_ms(start_ms, end_ms);
        if speech_ms < 100 {
            return Ok(chunk);
        }
        let req = AsrRequest {
            samples_16k: chunk.samples.clone(),
            language: Some("en".into()),
            hint: prompt,
            timeout_ms: self.asr_timeout_ms,
        };
        let detailed = self.asr.transcribe_detailed_at(&req, start_ms).await?;
        let t = detailed.transcript;
        let mut probs = detailed.token_probs.into_iter();
        chunk.text = t.text.trim().to_string();
        let covered: Vec<(u32, u32)> = t
            .words
            .iter()
            .map(|w| {
                (
                    w.start_ms.saturating_sub(100),
                    w.end_ms.max(w.start_ms) + 100,
                )
            })
            .collect();
        for w in t.words {
            let min_token_prob = probs
                .next()
                .and_then(|p| p.into_iter().reduce(f32::min))
                .unwrap_or(1.0);
            let key = normalise_word(&w.text);
            if key.is_empty() {
                continue;
            }
            if is_filler(&key) {
                chunk.fillers += 1;
                continue;
            }
            chunk.words.push(self.triage(vad, w, key, min_token_prob));
        }
        for (s, e) in vad.uncovered_speech(start_ms, end_ms, &covered, 300) {
            if e - s >= UNRECOGNISED_SPEECH_MS {
                let next = chunk.words.partition_point(|c| c.word.start_ms < s);
                chunk.unrecognised.push((s, e, next));
            }
        }
        Ok(chunk)
    }

    fn triage(&self, vad: &Vad, w: AsrWord, key: String, min_token_prob: f32) -> Candidate {
        let start_ms = w.start_ms;
        let end_ms = w.end_ms.max(w.start_ms);
        let reason =
            if vad.speech_ratio(start_ms, end_ms.max(start_ms + 20)) < MIN_WORD_SPEECH_RATIO {
                Some(LowConfidenceReason::NoSpeech)
            } else if w.confidence.is_nan() || w.confidence < self.cfg.min_asr_confidence {
                Some(LowConfidenceReason::AsrConfidence)
            } else if !self.scorer.knows_word(&key) {
                Some(LowConfidenceReason::OutOfVocabulary)
            } else {
                None
            };
        let display = w
            .text
            .trim()
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string();
        Candidate {
            word: FreeSpeechWord {
                text: display,
                start_ms,
                end_ms,
                asr_confidence: w.confidence.clamp(0.0, 1.0),
                score: None,
            },
            key,
            reason,
            min_token_prob,
        }
    }

    /// Score one transcribed chunk (blocking: runs the acoustic model).
    pub(crate) fn score_chunk(
        &self,
        vad: &Vad,
        chunk: AsrChunk,
        attempt_id: Uuid,
        l1: Option<&str>,
    ) -> Result<ChunkOut, FreeSpeechError> {
        let n = chunk.words.len();
        let mut reasons: Vec<Option<LowConfidenceReason>> =
            chunk.words.iter().map(|c| c.reason).collect();
        let mut scores: Vec<Option<WordScore>> = vec![None; n];
        let mut prosody = Vec::new();
        let asr_words: Vec<AsrWord> = chunk
            .words
            .iter()
            .map(|c| AsrWord {
                text: c.key.clone(),
                start_ms: c.word.start_ms,
                end_ms: c.word.end_ms,
                confidence: c.word.asr_confidence,
            })
            .collect();
        for seg in segment(
            &asr_words,
            self.cfg.segment_pause_ms,
            self.cfg.segment_max_ms,
        ) {
            let mut i = seg.word_start;
            while i < seg.word_end {
                if reasons[i].is_some() {
                    i += 1;
                    continue;
                }
                let mut j = i;
                while j < seg.word_end && reasons[j].is_none() {
                    j += 1;
                }
                let run = Run { i, j };
                match self.score_run(vad, &chunk, run, attempt_id, l1)? {
                    RunOutcome::Scored(ws, p) => {
                        for (k, w) in ws.into_iter().enumerate() {
                            match w {
                                Ok(w) => scores[i + k] = Some(w),
                                Err(r) => reasons[i + k] = Some(r),
                            }
                        }
                        prosody.extend(p);
                    }
                    RunOutcome::Unscored(r) => {
                        for reason in &mut reasons[i..j] {
                            *reason = Some(r);
                        }
                    }
                }
                i = j;
            }
        }
        let words = chunk
            .words
            .into_iter()
            .zip(scores)
            .map(|(c, s)| FreeSpeechWord { score: s, ..c.word })
            .collect();
        Ok(ChunkOut {
            words,
            reasons,
            fillers: chunk.fillers,
            prosody,
            unrecognised: chunk.unrecognised,
            text: chunk.text,
        })
    }

    fn score_run(
        &self,
        vad: &Vad,
        chunk: &AsrChunk,
        run: Run,
        attempt_id: Uuid,
        l1: Option<&str>,
    ) -> Result<RunOutcome, FreeSpeechError> {
        let words = &chunk.words;
        let (first, last) = (&words[run.i].word, &words[run.j - 1].word);
        let prev_end = if run.i > 0 {
            words[run.i - 1].word.end_ms
        } else {
            chunk.start_ms
        };
        let next_start = words.get(run.j).map_or(chunk.end_ms, |w| w.word.start_ms);
        let lo = first
            .start_ms
            .saturating_sub(SEGMENT_PAD_MS)
            .max(prev_end)
            .max(chunk.start_ms)
            .min(first.start_ms);
        let hi = (last.end_ms + SEGMENT_PAD_MS)
            .min(next_start)
            .min(chunk.end_ms)
            .max(last.end_ms.min(chunk.end_ms));
        let a = samples_of(lo - chunk.start_ms).min(chunk.samples.len());
        let b = samples_of(hi.saturating_sub(chunk.start_ms)).clamp(a, chunk.samples.len());
        let slice = &chunk.samples[a..b];

        // Noisy or clipped stretch: no verdict.
        let full_scale = slice.iter().filter(|v| v.abs() >= 0.999).count();
        let clipped = !slice.is_empty() && full_scale * 1000 > slice.len();
        match vad.snr_db(lo, hi) {
            None => return Ok(RunOutcome::Unscored(LowConfidenceReason::NoSpeech)),
            Some(snr) if snr < MIN_SEGMENT_SNR_DB || clipped => {
                return Ok(RunOutcome::Unscored(LowConfidenceReason::AudioQuality));
            }
            Some(_) => {}
        }

        let text = words[run.i..run.j]
            .iter()
            .map(|c| c.key.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let req = SegmentRequest {
            attempt_id,
            samples: slice,
            text: &text,
            l1,
        };
        let mut result = match self.scorer.score_segment(&req) {
            Ok(r) => r,
            Err(SegmentError::Rejected(m)) => {
                tracing::debug!(reason = %m, "segment rejected");
                return Ok(RunOutcome::Unscored(LowConfidenceReason::AlignmentFailed));
            }
            Err(SegmentError::Failed(m)) => return Err(FreeSpeechError::Scoring(m)),
        };
        let len = run.j - run.i;
        if result.audio_quality.too_short || result.words.len() != len {
            return Ok(RunOutcome::Unscored(LowConfidenceReason::AlignmentFailed));
        }
        if len >= 3
            && result
                .words
                .iter()
                .all(|w| w.score_0_100 < IMPLAUSIBLE_RUN_SCORE)
        {
            return Ok(RunOutcome::Unscored(LowConfidenceReason::AlignmentFailed));
        }
        if let Some((source, cfg)) = &self.phones {
            self.strict_check(
                source.as_ref(),
                cfg,
                slice,
                &mut result.words,
                &words[run.i..run.j],
            );
        }
        let mut out = Vec::with_capacity(len);
        for (k, mut ws) in result.words.into_iter().enumerate() {
            let c = &words[run.i + k];
            ws.start_ms += lo;
            ws.end_ms += lo;
            for p in &mut ws.phones {
                p.start_ms += lo;
                p.end_ms += lo;
                p.confidence = p.confidence.min(c.word.asr_confidence);
            }
            let mid = ws.start_ms / 2 + ws.end_ms / 2;
            let ok = !ws.phones.is_empty()
                && ws.end_ms > ws.start_ms
                && mid + ALIGN_TOLERANCE_MS >= c.word.start_ms
                && mid <= c.word.end_ms + ALIGN_TOLERANCE_MS;
            if ok {
                ws.text = c.word.text.clone();
                out.push(Ok(ws));
            } else {
                out.push(Err(LowConfidenceReason::AlignmentFailed));
            }
        }
        let prosody = result.prosody.map(|p| (p, hi - lo));
        Ok(RunOutcome::Scored(out, prosody))
    }

    /// Compare each word of a scored run with the free phones of its span and
    /// mark the phones the two disagree on (see [`strict`]).
    fn strict_check(
        &self,
        source: &dyn FreePhoneSource,
        cfg: &StrictConfig,
        slice: &[f32],
        scored: &mut [WordScore],
        cands: &[Candidate],
    ) {
        let keys: Vec<String> = cands.iter().map(|c| c.key.clone()).collect();
        let Some(probes) = source.probe(slice, &keys) else {
            return;
        };
        if probes.len() != scored.len() {
            return;
        }
        for ((ws, c), probe) in scored.iter_mut().zip(cands).zip(&probes) {
            // Only where the probe aligned the pronunciation the scorer scored,
            // so the evidence indexes the word's own phones.
            let same = probe.expected.len() == ws.phones.len()
                && probe
                    .expected
                    .iter()
                    .zip(&ws.phones)
                    .all(|(e, p)| *e == p.expected);
            if !same {
                continue;
            }
            if let Some(check) = strict::check_probe(probe, c.min_token_prob, cfg) {
                strict::apply(ws, &check, 1.0);
            }
        }
    }

    /// Merge chunk outputs into a result covering `duration_ms`.
    pub(crate) fn assemble(
        &self,
        meta: &Meta,
        outs: &[ChunkOut],
        duration_ms: u32,
        is_partial: bool,
    ) -> FreeSpeechResult {
        let mut words: Vec<FreeSpeechWord> = Vec::new();
        let mut reasons: Vec<Option<LowConfidenceReason>> = Vec::new();
        let mut extra: Vec<LowConfidenceRegion> = Vec::new();
        let mut fillers = 0;
        let mut prosody: Vec<(ProsodyScore, u32)> = Vec::new();
        let mut text: Vec<&str> = Vec::new();
        for o in outs {
            for &(s, e, next) in &o.unrecognised {
                let idx = u32::try_from(words.len() + next).unwrap_or(u32::MAX);
                extra.push(LowConfidenceRegion {
                    start_ms: s,
                    end_ms: e,
                    word_start: idx,
                    word_end: idx,
                    reason: LowConfidenceReason::AsrConfidence,
                });
            }
            words.extend(o.words.iter().cloned());
            reasons.extend(o.reasons.iter().copied());
            fillers += o.fillers;
            prosody.extend(o.prosody.iter().copied());
            if !o.text.is_empty() {
                text.push(&o.text);
            }
        }
        let mut regions = low_confidence_regions(&words, |i, _| {
            reasons[i].unwrap_or(LowConfidenceReason::AlignmentFailed)
        });
        regions.extend(extra);
        regions.sort_by_key(|r| (r.start_ms, r.word_start));

        let scored: Vec<u8> = words
            .iter()
            .filter_map(|w| w.score.as_ref().map(|s| s.score_0_100))
            .collect();
        let ratio = if words.is_empty() {
            0.0
        } else {
            scored.len() as f32 / words.len() as f32
        };
        let overall = (!scored.is_empty() && ratio >= self.cfg.min_scored_ratio).then(|| {
            let sum: u32 = scored.iter().map(|&s| u32::from(s)).sum();
            ((sum as f32 / scored.len() as f32).round() as u32).min(100) as u8
        });
        let mut result = FreeSpeechResult {
            attempt_id: meta.attempt_id,
            model_version: self.model_version(),
            asr_model_version: self.asr_model_version(),
            task: meta.task,
            audio_quality: meta.audio_quality,
            duration_ms,
            transcript: text.join(" "),
            fluency: fluency::compute_with(&words, fillers, |w| self.scorer.syllables(w)),
            words,
            low_confidence_regions: regions,
            prosody: merge_prosody(&prosody),
            scored_word_ratio: ratio,
            overall_0_100: overall,
            intelligibility: None,
            is_partial,
        };
        if !is_partial && overall.is_some() {
            result.intelligibility = self.intelligibility.as_ref().and_then(|h| h.score(&result));
        }
        result
    }

    /// Score a whole answer. ASR runs chunk by chunk (each chunk's transcript
    /// is the next one's prompt) while earlier chunks are scored on the
    /// blocking pool.
    pub async fn score_answer(
        self: &Arc<Self>,
        meta: Meta,
        mut samples: Vec<f32>,
    ) -> Result<FreeSpeechResult, FreeSpeechError> {
        samples.truncate(samples_of(MAX_FREE_SPEECH_MS));
        let vad = Arc::new(Vad::over(&samples, self.vad));
        let ranges = vad.chunks(samples.len());
        let mut handles = Vec::with_capacity(ranges.len());
        let mut prompt = meta.hint.clone();
        for (a, b) in ranges {
            let chunk = self
                .asr_chunk(&vad, a, samples[a..b].to_vec(), prompt.clone())
                .await?;
            prompt = self.next_prompt(meta.hint.as_deref(), &chunk.text);
            let (me, vad, l1) = (self.clone(), vad.clone(), meta.l1.clone());
            let attempt = meta.attempt_id;
            handles.push(tokio::task::spawn_blocking(move || {
                me.score_chunk(&vad, chunk, attempt, l1.as_deref())
            }));
        }
        let mut outs = Vec::with_capacity(handles.len());
        for h in handles {
            outs.push(
                h.await
                    .map_err(|e| FreeSpeechError::Scoring(format!("scoring task failed: {e}")))??,
            );
        }
        Ok(self.assemble(&meta, &outs, ms_of(samples.len()), false))
    }
}

#[derive(Debug, Clone, Copy)]
struct Run {
    i: usize,
    j: usize,
}

enum RunOutcome {
    Scored(
        Vec<Result<WordScore, LowConfidenceReason>>,
        Option<(ProsodyScore, u32)>,
    ),
    Unscored(LowConfidenceReason),
}

/// Duration-weighted mean of the runs' prosody scores.
fn merge_prosody(parts: &[(ProsodyScore, u32)]) -> Option<ProsodyScore> {
    if parts.is_empty() {
        return None;
    }
    fn wmean(
        parts: &[(ProsodyScore, u32)],
        f: impl Fn(&ProsodyScore) -> Option<f32>,
    ) -> Option<f32> {
        let (mut s, mut w) = (0.0f64, 0.0f64);
        for (p, ms) in parts {
            if let Some(v) = f(p) {
                s += f64::from(v) * f64::from(*ms).max(1.0);
                w += f64::from(*ms).max(1.0);
            }
        }
        (w > 0.0).then(|| (s / w) as f32)
    }
    let u8of = |v: f32| v.round().clamp(0.0, 100.0) as u8;
    Some(ProsodyScore {
        score_0_100: u8of(wmean(parts, |p| Some(f32::from(p.score_0_100)))?),
        rhythm_npvi: wmean(parts, |p| p.rhythm_npvi),
        intonation_0_100: wmean(parts, |p| p.intonation_0_100.map(f32::from)).map(u8of),
        lexical_stress_0_100: wmean(parts, |p| p.lexical_stress_0_100.map(f32::from)).map(u8of),
        sentence_stress_0_100: None,
        rhythm_0_100: wmean(parts, |p| p.rhythm_0_100.map(f32::from)).map(u8of),
        reference_npvi: None,
    })
}

#[async_trait::async_trait]
impl FreeSpeechScorer for Arc<Pipeline> {
    async fn score(&self, input: FreeSpeechInput) -> Result<FreeSpeechResult, FreeSpeechError> {
        let meta = Meta::of(&input);
        self.score_answer(meta, input.samples_16k).await
    }
}

/// Samples per VAD frame (re-exported for the stream session).
pub(crate) const FRAME_SAMPLES: usize = FRAME;
