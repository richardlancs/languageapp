//! Speech recognition for free speech (P3-ML-1).
//!
//! [`Asr`] is the port. Implementations:
//! - `WhisperAsr` (added by `phase3/freespeech` behind the `whisper` cargo
//!   feature): Whisper large-v3-turbo through whisper.cpp (`whisper-rs`), model
//!   file at `WHISPER_MODEL_PATH` (default [`DEFAULT_WHISPER_MODEL_PATH`]).
//!   Building it needs `cmake` on `PATH`, so it is off by default and CI never
//!   builds it.
//! - [`FakeAsr`]: deterministic, used by tests, CI and when `ASR_PROVIDER=fake`.
//!
//! Audio never leaves the machine: there is no cloud ASR implementation.

#![forbid(unsafe_code)]

use clearspeak_domain::{AsrTranscript, AsrWord};

/// Env var choosing the ASR: `whisper` (default when built with the feature), `fake` or `off`.
pub const ENV_ASR_PROVIDER: &str = "ASR_PROVIDER";
/// Env var with the ggml Whisper model path.
pub const ENV_WHISPER_MODEL_PATH: &str = "WHISPER_MODEL_PATH";
/// Default model path (`~` is expanded from `HOME`).
pub const DEFAULT_WHISPER_MODEL_PATH: &str = "~/clearspeak-models/whisper/ggml-large-v3-turbo.bin";
/// Env var with the decoder thread count.
pub const ENV_ASR_THREADS: &str = "ASR_THREADS";
/// Model version reported by the Whisper implementation.
pub const WHISPER_MODEL_VERSION: &str = "whisper-large-v3-turbo-ggml";
/// Sample rate of [`AsrRequest::samples_16k`].
pub const SAMPLE_RATE: u32 = 16_000;

/// One transcription request.
#[derive(Debug, Clone, PartialEq)]
pub struct AsrRequest {
    /// Normalised audio, 16 kHz mono, -1.0..1.0.
    pub samples_16k: Vec<f32>,
    /// Language to force (`en`); `None` lets the model detect it.
    pub language: Option<String>,
    /// Optional text that biases decoding (prompt question, scenario words).
    /// Never contains learner personal data.
    pub hint: Option<String>,
    /// Deadline, milliseconds.
    pub timeout_ms: u64,
}

impl AsrRequest {
    /// Audio length in milliseconds.
    pub fn duration_ms(&self) -> u32 {
        u32::try_from(self.samples_16k.len() as u64 * 1000 / u64::from(SAMPLE_RATE))
            .unwrap_or(u32::MAX)
    }
}

/// ASR failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AsrError {
    /// ASR switched off or not built in.
    #[error("asr not configured: {0}")]
    NotConfigured(String),
    /// The model file is missing or unreadable.
    #[error("asr model missing: {0}")]
    ModelMissing(String),
    /// Decoding failed.
    #[error("asr failed: {0}")]
    Failed(String),
    /// Deadline exceeded.
    #[error("asr timed out")]
    Timeout,
}

/// A speech recogniser.
#[async_trait::async_trait]
pub trait Asr: Send + Sync + 'static {
    /// `whisper` or `fake`.
    fn name(&self) -> &'static str;
    /// Model version recorded in results.
    fn model_version(&self) -> &str;
    /// Transcribe with word timestamps and per-word confidence.
    async fn transcribe(&self, request: &AsrRequest) -> Result<AsrTranscript, AsrError>;
}

/// Deterministic ASR for tests and CI.
///
/// With a script it returns those words (clipped to the audio length). Without
/// one it spreads the words of `hint` evenly over the audio, confidence 0.9,
/// except every fifth word at 0.4 so the low-confidence path is exercised.
#[derive(Debug, Clone, Default)]
pub struct FakeAsr {
    script: Option<Vec<AsrWord>>,
}

impl FakeAsr {
    /// Fake that returns exactly these words.
    pub fn with_words(words: Vec<AsrWord>) -> Self {
        Self {
            script: Some(words),
        }
    }
}

#[async_trait::async_trait]
impl Asr for FakeAsr {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn model_version(&self) -> &str {
        "fake-asr-1"
    }

    async fn transcribe(&self, request: &AsrRequest) -> Result<AsrTranscript, AsrError> {
        let duration_ms = request.duration_ms();
        let words: Vec<AsrWord> = match &self.script {
            Some(w) => w
                .iter()
                .filter(|w| w.start_ms < duration_ms)
                .cloned()
                .collect(),
            None => {
                let hint = request.hint.as_deref().unwrap_or("");
                let tokens: Vec<&str> = hint.split_whitespace().collect();
                let n = u32::try_from(tokens.len()).unwrap_or(u32::MAX).max(1);
                let step = duration_ms / n;
                tokens
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let i = u32::try_from(i).unwrap_or(u32::MAX);
                        AsrWord {
                            text: t
                                .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                                .to_lowercase(),
                            start_ms: i * step,
                            end_ms: (i + 1) * step,
                            confidence: if (i + 1) % 5 == 0 { 0.4 } else { 0.9 },
                        }
                    })
                    .collect()
            }
        };
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(AsrTranscript {
            model_version: self.model_version().to_string(),
            language: request.language.clone().unwrap_or_else(|| "en".into()),
            text,
            words,
            duration_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fake_spreads_hint_words_and_marks_every_fifth_low() {
        let req = AsrRequest {
            samples_16k: vec![0.0; 16_000 * 10],
            language: None,
            hint: Some("I think the weather is really lovely today.".into()),
            timeout_ms: 1_000,
        };
        let t = FakeAsr::default().transcribe(&req).await.unwrap();
        assert_eq!(t.duration_ms, 10_000);
        assert_eq!(t.words.len(), 8);
        assert_eq!(t.words[0].text, "i");
        assert_eq!(t.words[7].text, "today");
        assert!(t.words[4].confidence < 0.5);
        assert!(t.words.windows(2).all(|w| w[0].end_ms <= w[1].start_ms));
    }
}
