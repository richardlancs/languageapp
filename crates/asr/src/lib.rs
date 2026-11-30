//! Speech recognition for free speech (P3-ML-1).
//!
//! [`Asr`] is the port. Implementations:
//! - `WhisperAsr` (behind the `whisper` cargo feature): Whisper
//!   large-v3-turbo through whisper.cpp (`whisper-rs`), model file at
//!   `WHISPER_MODEL_PATH` (default [`DEFAULT_WHISPER_MODEL_PATH`]). Words come
//!   from token timestamps; a word's confidence is the mean probability of its
//!   tokens. Building it needs `cmake` on `PATH`, so it is off by default and
//!   CI never builds it.
//! - [`FakeAsr`]: deterministic, used by tests, CI and when `ASR_PROVIDER=fake`.
//!
//! [`from_env`] picks one from `ASR_PROVIDER`. Audio never leaves the machine:
//! there is no cloud ASR implementation.

#![forbid(unsafe_code)]

use std::sync::Arc;

use clearspeak_domain::{AsrTranscript, AsrWord};

mod order;
#[cfg(feature = "whisper")]
mod whisper;
pub use order::{
    DEFAULT_MIN_ORDERED_SHARE, MIN_MATCHED_WORDS, OrderVerdict, asr_word_order_check,
    asr_word_order_check_with,
};
#[cfg(feature = "whisper")]
pub use whisper::WhisperAsr;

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

/// A transcript with the probability of every Whisper token of every word
/// (`token_probs[i]` belongs to `transcript.words[i]`, never empty for a word).
/// Implementations without tokens report the word confidence as one token.
#[derive(Debug, Clone, PartialEq)]
pub struct AsrDetailed {
    /// The transcript.
    pub transcript: AsrTranscript,
    /// Token probabilities per word.
    pub token_probs: Vec<Vec<f32>>,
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

    /// [`Asr::transcribe_at`] plus per-token probabilities. The default reports
    /// each word's confidence as its only token.
    async fn transcribe_detailed_at(
        &self,
        request: &AsrRequest,
        offset_ms: u32,
    ) -> Result<AsrDetailed, AsrError> {
        let transcript = self.transcribe_at(request, offset_ms).await?;
        let token_probs = transcript
            .words
            .iter()
            .map(|w| vec![w.confidence])
            .collect();
        Ok(AsrDetailed {
            transcript,
            token_probs,
        })
    }

    /// Transcribe one chunk of a longer answer that starts `offset_ms` into it.
    /// Word times in the result are relative to the whole answer. The default
    /// shifts the times of [`Asr::transcribe`]; scripted fakes override it.
    async fn transcribe_at(
        &self,
        request: &AsrRequest,
        offset_ms: u32,
    ) -> Result<AsrTranscript, AsrError> {
        let mut t = self.transcribe(request).await?;
        for w in &mut t.words {
            w.start_ms = w.start_ms.saturating_add(offset_ms);
            w.end_ms = w.end_ms.saturating_add(offset_ms);
        }
        Ok(t)
    }
}

/// Filled pauses: never scored, counted in `FluencyMetrics.filled_pause_count`.
pub const FILLERS: &[&str] = &[
    "um", "umm", "uh", "uhh", "er", "erm", "ah", "eh", "hmm", "mm", "mhm",
];

/// Normalise one recognised word: lower case, punctuation stripped (inner
/// apostrophes and hyphens kept). Empty when nothing is left.
pub fn normalise_word(text: &str) -> String {
    text.trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '\'' || *c == '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// True for a filled pause ("um", "uh", ...), after [`normalise_word`].
pub fn is_filler(word: &str) -> bool {
    FILLERS.contains(&word)
}

/// Build the ASR named by `ASR_PROVIDER` (`whisper`, `fake` or `off`; default
/// `whisper` when built with the feature, else `fake`). `whisper` without the
/// feature is [`AsrError::NotConfigured`]; a missing model file is
/// [`AsrError::ModelMissing`]; `off` returns `Ok(None)`.
pub fn from_env() -> Result<Option<Arc<dyn Asr>>, AsrError> {
    let provider = std::env::var(ENV_ASR_PROVIDER)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            if cfg!(feature = "whisper") {
                "whisper".into()
            } else {
                "fake".into()
            }
        });
    match provider.as_str() {
        "off" => Ok(None),
        "fake" => Ok(Some(Arc::new(FakeAsr::default()))),
        "whisper" => whisper_from_env().map(Some),
        other => Err(AsrError::NotConfigured(format!(
            "{ENV_ASR_PROVIDER}={other:?} (expected whisper, fake or off)"
        ))),
    }
}

/// The Whisper model path from `WHISPER_MODEL_PATH` (default
/// [`DEFAULT_WHISPER_MODEL_PATH`]), with a leading `~` expanded.
pub fn whisper_model_path() -> std::path::PathBuf {
    let raw = std::env::var(ENV_WHISPER_MODEL_PATH)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_WHISPER_MODEL_PATH.into());
    match (raw.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => std::path::Path::new(&home).join(rest),
        _ => raw.into(),
    }
}

#[cfg(feature = "whisper")]
fn whisper_from_env() -> Result<Arc<dyn Asr>, AsrError> {
    let threads = std::env::var(ENV_ASR_THREADS)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);
    Ok(Arc::new(WhisperAsr::load(&whisper_model_path(), threads)?))
}

#[cfg(not(feature = "whisper"))]
fn whisper_from_env() -> Result<Arc<dyn Asr>, AsrError> {
    Err(AsrError::NotConfigured(
        "built without the `whisper` feature (cargo build --features clearspeak-asr/whisper)"
            .into(),
    ))
}

/// Deterministic ASR for tests and CI.
///
/// With a script it returns those words (clipped to the audio length). Without
/// one it spreads the words of `hint` evenly over the audio, confidence 0.9,
/// except every fifth word at 0.4 so the low-confidence path is exercised.
///
/// A script is a timeline of the whole answer: [`Asr::transcribe_at`] returns
/// the scripted words whose midpoint falls inside that chunk, times unchanged,
/// so chunked and whole-answer transcription agree exactly.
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

    async fn transcribe_at(
        &self,
        request: &AsrRequest,
        offset_ms: u32,
    ) -> Result<AsrTranscript, AsrError> {
        let Some(script) = &self.script else {
            let mut t = self.transcribe(request).await?;
            for w in &mut t.words {
                w.start_ms += offset_ms;
                w.end_ms += offset_ms;
            }
            return Ok(t);
        };
        let end = offset_ms.saturating_add(request.duration_ms());
        let words: Vec<AsrWord> = script
            .iter()
            .filter(|w| {
                let mid = w.start_ms / 2 + w.end_ms / 2;
                mid >= offset_ms && mid < end
            })
            .cloned()
            .collect();
        Ok(self.transcript(request, words))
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
        Ok(self.transcript(request, words))
    }
}

impl FakeAsr {
    fn transcript(&self, request: &AsrRequest, words: Vec<AsrWord>) -> AsrTranscript {
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        AsrTranscript {
            model_version: self.model_version().to_string(),
            language: request.language.clone().unwrap_or_else(|| "en".into()),
            text,
            words,
            duration_ms: request.duration_ms(),
        }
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

    fn aw(text: &str, s: u32, e: u32) -> AsrWord {
        AsrWord {
            text: text.into(),
            start_ms: s,
            end_ms: e,
            confidence: 0.9,
        }
    }

    #[tokio::test]
    async fn scripted_fake_returns_the_words_of_each_chunk_in_answer_time() {
        let fake = FakeAsr::with_words(vec![
            aw("one", 100, 400),
            aw("two", 900, 1_300),
            aw("three", 2_100, 2_500),
        ]);
        let req = |secs: f32| AsrRequest {
            samples_16k: vec![0.0; (16_000.0 * secs) as usize],
            language: Some("en".into()),
            hint: None,
            timeout_ms: 1_000,
        };
        let a = fake.transcribe_at(&req(1.0), 0).await.unwrap();
        let b = fake.transcribe_at(&req(2.0), 1_000).await.unwrap();
        assert_eq!(a.text, "one");
        assert_eq!(b.text, "two three");
        assert_eq!(b.words[0].start_ms, 900);
        let whole = fake.transcribe(&req(3.0)).await.unwrap();
        assert_eq!(whole.words.len(), 3);
    }

    #[test]
    fn normalises_words_and_spots_fillers() {
        assert_eq!(normalise_word(" Hello,"), "hello");
        assert_eq!(normalise_word("Don't!"), "don't");
        assert_eq!(normalise_word("well-known."), "well-known");
        assert_eq!(normalise_word("..."), "");
        assert!(is_filler(&normalise_word("Um,")));
        assert!(!is_filler("hum"));
    }

    #[test]
    fn provider_selection_without_the_feature() {
        // Not built with `whisper` in CI: the default is the fake.
        if cfg!(feature = "whisper") {
            return;
        }
        assert!(matches!(
            whisper_from_env(),
            Err(AsrError::NotConfigured(_))
        ));
    }
}
