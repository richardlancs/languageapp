//! Free-speech pipeline (P3-ML-1).
//!
//! `audio -> Asr -> segment at pauses -> per segment: the recognised words become
//! the target text for the read-speech scorer (G2P, alignment, phone scoring,
//! prosody) -> merge -> mark low-confidence regions -> fluency ->
//! intelligibility`. Whisper normalises accented speech toward the intended
//! words, which is what we want as the target. Words the pipeline cannot
//! score confidently get no verdict ([`low_confidence_regions`]).
//!
//! The gRPC surface is `clearspeak.freespeech.v1.FreeSpeech`
//! (`proto/freespeech.proto`), served by the scoring binary.

#![forbid(unsafe_code)]

pub mod audio_source;
pub mod backend;
pub mod fluency;
pub mod grpc;
pub mod pipeline;
pub mod proto;
pub mod stream;
pub mod strict;
pub mod vad;

#[cfg(test)]
mod grpc_tests;
#[cfg(test)]
mod pipeline_tests;

pub use backend::{IntelligibilityHook, SegmentError, SegmentRequest, SegmentScorer};
pub use grpc::FreeSpeechService;
pub use pipeline::{Meta, Pipeline};
pub use stream::StreamSession;
pub use strict::{FreePhoneSource, FreeSpan, StrictConfig};

use clearspeak_asr::AsrError;
use clearspeak_domain::{
    Accent, AsrWord, AudioQuality, FreeSpeechResult, FreeSpeechTask, FreeSpeechWord,
    LowConfidenceReason, LowConfidenceRegion, MIN_ASR_CONFIDENCE,
};
use uuid::Uuid;

/// Silence between words that ends a segment, milliseconds.
pub const SEGMENT_PAUSE_MS: u32 = 400;
/// Longest segment sent to the read-speech scorer, milliseconds.
pub const SEGMENT_MAX_MS: u32 = 12_000;
/// Budget from end of speech to final result for a 60 s answer, milliseconds.
pub const FINAL_RESULT_BUDGET_MS: u32 = 3_000;

/// Tunables.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreeSpeechConfig {
    /// Words below this ASR confidence are not scored.
    pub min_asr_confidence: f32,
    /// See [`SEGMENT_PAUSE_MS`].
    pub segment_pause_ms: u32,
    /// See [`SEGMENT_MAX_MS`].
    pub segment_max_ms: u32,
    /// Below this scored-word ratio, `overall_0_100` and intelligibility are `None`.
    pub min_scored_ratio: f32,
}

impl Default for FreeSpeechConfig {
    fn default() -> Self {
        Self {
            min_asr_confidence: MIN_ASR_CONFIDENCE,
            segment_pause_ms: SEGMENT_PAUSE_MS,
            segment_max_ms: SEGMENT_MAX_MS,
            min_scored_ratio: 0.5,
        }
    }
}

/// One answer to score.
#[derive(Debug, Clone, PartialEq)]
pub struct FreeSpeechInput {
    /// Attempt (idempotency key).
    pub attempt_id: Uuid,
    /// Task.
    pub task: FreeSpeechTask,
    /// Normalised audio, 16 kHz mono.
    pub samples_16k: Vec<f32>,
    /// Quality measured at ingest.
    pub audio_quality: AudioQuality,
    /// Learner L1 code.
    pub l1: Option<String>,
    /// Target accent.
    pub target_accent: Accent,
    /// Prompt text or scenario words, to bias the ASR.
    pub hint: Option<String>,
}

/// Pipeline failures (each maps to an OpenAPI `ErrorCode`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FreeSpeechError {
    /// ASR failed (`asr_unavailable`).
    #[error(transparent)]
    Asr(#[from] AsrError),
    /// Read-speech scoring failed (`scoring_unavailable`).
    #[error("scoring failed: {0}")]
    Scoring(String),
    /// Deadline exceeded (`scoring_timeout`).
    #[error("free-speech scoring timed out")]
    Timeout,
}

/// Scores whole answers; implemented by the pipeline and by fakes.
#[async_trait::async_trait]
pub trait FreeSpeechScorer: Send + Sync + 'static {
    /// Score a complete answer (`is_partial = false`).
    async fn score(&self, input: FreeSpeechInput) -> Result<FreeSpeechResult, FreeSpeechError>;
}

/// A run of words scored together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// First word index.
    pub word_start: usize,
    /// One past the last word index.
    pub word_end: usize,
    /// Start, milliseconds.
    pub start_ms: u32,
    /// End, milliseconds.
    pub end_ms: u32,
}

/// Split words into segments at pauses of `pause_ms` or more, and so that no
/// segment is longer than `max_ms` (a single longer word is its own segment).
pub fn segment(words: &[AsrWord], pause_ms: u32, max_ms: u32) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for i in 1..=words.len() {
        let cut = i == words.len()
            || words[i].start_ms.saturating_sub(words[i - 1].end_ms) >= pause_ms
            || words[i].end_ms.saturating_sub(words[start].start_ms) > max_ms;
        if cut {
            out.push(Segment {
                word_start: start,
                word_end: i,
                start_ms: words[start].start_ms,
                end_ms: words[i - 1].end_ms,
            });
            start = i;
        }
    }
    out
}

/// Merge consecutive unscored words into regions. `reason_of` says why word
/// `i` was not scored; consecutive words with the same reason share a region.
pub fn low_confidence_regions(
    words: &[FreeSpeechWord],
    reason_of: impl Fn(usize, &FreeSpeechWord) -> LowConfidenceReason,
) -> Vec<LowConfidenceRegion> {
    let mut out: Vec<LowConfidenceRegion> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if w.score.is_some() {
            continue;
        }
        let reason = reason_of(i, w);
        let idx = u32::try_from(i).unwrap_or(u32::MAX);
        match out.last_mut() {
            Some(r) if r.word_end == idx && r.reason == reason => {
                r.word_end = idx + 1;
                r.end_ms = w.end_ms;
            }
            _ => out.push(LowConfidenceRegion {
                start_ms: w.start_ms,
                end_ms: w.end_ms,
                word_start: idx,
                word_end: idx + 1,
                reason,
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, s: u32, e: u32) -> AsrWord {
        AsrWord {
            text: text.into(),
            start_ms: s,
            end_ms: e,
            confidence: 0.9,
        }
    }

    #[test]
    fn segments_split_at_pauses_and_length() {
        let words = [
            w("a", 0, 300),
            w("b", 350, 700),
            w("c", 1_200, 1_500),
            w("d", 1_500, 14_000),
        ];
        let s = segment(&words, 400, 12_000);
        assert_eq!(
            s.iter()
                .map(|s| (s.word_start, s.word_end))
                .collect::<Vec<_>>(),
            vec![(0, 2), (2, 3), (3, 4)]
        );
        assert!(segment(&[], 400, 12_000).is_empty());
    }

    #[test]
    fn unscored_runs_become_regions() {
        let fw = |t: &str, s, e, scored: bool| FreeSpeechWord {
            text: t.into(),
            start_ms: s,
            end_ms: e,
            asr_confidence: if scored { 0.9 } else { 0.3 },
            score: scored.then(|| clearspeak_domain::WordScore {
                text: t.into(),
                start_ms: s,
                end_ms: e,
                score_0_100: 80,
                stress: None,
                phones: vec![],
            }),
        };
        let words = [
            fw("i", 0, 100, true),
            fw("uh", 100, 300, false),
            fw("think", 300, 600, false),
            fw("so", 600, 800, true),
        ];
        let r = low_confidence_regions(&words, |_, _| LowConfidenceReason::AsrConfidence);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].word_start, r[0].word_end), (1, 3));
        assert_eq!((r[0].start_ms, r[0].end_ms), (100, 600));
    }
}
