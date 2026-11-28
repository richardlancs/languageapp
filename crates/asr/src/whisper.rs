//! [`WhisperAsr`]: Whisper (ggml, large-v3-turbo) through whisper.cpp via
//! `whisper-rs` 0.16. Built only with the `whisper` cargo feature (needs
//! `cmake`).
//!
//! Words are rebuilt from tokens: a token whose text starts with a space opens
//! a new word; special tokens (id at or above end-of-text) are skipped. A
//! word's start is its first token's `t0`, its end the last token's `t1`
//! (token timestamps, centiseconds), and its confidence the mean token
//! probability. Decoding is greedy at temperature 0 with English forced unless
//! the request names a language, and the request hint is the initial prompt.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clearspeak_domain::{AsrTranscript, AsrWord};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::{Asr, AsrError, AsrRequest, WHISPER_MODEL_VERSION};

/// Whisper over whisper.cpp. Cheap to share: the model is loaded once and each
/// call makes its own decoder state on a blocking thread.
pub struct WhisperAsr {
    ctx: Arc<WhisperContext>,
    threads: i32,
}

impl std::fmt::Debug for WhisperAsr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WhisperAsr")
            .field("threads", &self.threads)
            .finish()
    }
}

impl WhisperAsr {
    /// Load the ggml model at `path` with `threads` decoder threads.
    /// A missing file is [`AsrError::ModelMissing`].
    pub fn load(path: &Path, threads: usize) -> Result<Self, AsrError> {
        if !path.is_file() {
            return Err(AsrError::ModelMissing(path.display().to_string()));
        }
        let mut params = WhisperContextParameters::default();
        params.use_gpu(cfg!(target_os = "macos"));
        let ctx = WhisperContext::new_with_params(path, params)
            .map_err(|e| AsrError::ModelMissing(format!("{}: {e}", path.display())))?;
        Ok(Self {
            ctx: Arc::new(ctx),
            threads: i32::try_from(threads.max(1)).unwrap_or(4),
        })
    }
}

fn run(ctx: &WhisperContext, threads: i32, request: &AsrRequest) -> Result<Vec<AsrWord>, AsrError> {
    let mut state = ctx
        .create_state()
        .map_err(|e| AsrError::Failed(e.to_string()))?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(threads);
    params.set_language(Some(request.language.as_deref().unwrap_or("en")));
    params.set_translate(false);
    params.set_token_timestamps(true);
    params.set_no_context(true);
    params.set_temperature(0.0);
    params.set_suppress_blank(true);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    if let Some(h) = request.hint.as_deref().filter(|h| !h.trim().is_empty()) {
        params.set_initial_prompt(h);
    }
    let deadline = Instant::now() + Duration::from_millis(request.timeout_ms.max(1));
    params.set_abort_callback_safe(move || Instant::now() > deadline);
    state.full(params, &request.samples_16k).map_err(|e| {
        if Instant::now() > deadline {
            AsrError::Timeout
        } else {
            AsrError::Failed(e.to_string())
        }
    })?;
    if Instant::now() > deadline {
        return Err(AsrError::Timeout);
    }

    let eot = ctx.token_eot();
    let mut words: Vec<AsrWord> = Vec::new();
    // (bytes, start cs, end cs, probability sum, token count)
    let mut cur: Option<(Vec<u8>, i64, i64, f32, u32)> = None;
    let flush = |cur: &mut Option<(Vec<u8>, i64, i64, f32, u32)>, words: &mut Vec<AsrWord>| {
        if let Some((bytes, t0, t1, p, n)) = cur.take() {
            let text = String::from_utf8_lossy(&bytes).trim().to_string();
            if !text.is_empty() && n > 0 {
                let ms = |cs: i64| u32::try_from(cs.max(0) * 10).unwrap_or(u32::MAX);
                words.push(AsrWord {
                    text,
                    start_ms: ms(t0),
                    end_ms: ms(t1.max(t0)),
                    confidence: (p / n as f32).clamp(0.0, 1.0),
                });
            }
        }
    };
    for seg in state.as_iter() {
        for i in 0..seg.n_tokens() {
            let Some(tok) = seg.get_token(i) else {
                continue;
            };
            if tok.token_id() >= eot {
                continue;
            }
            let data = tok.token_data();
            let Ok(bytes) = tok.to_bytes() else {
                continue;
            };
            let starts_word = bytes.first() == Some(&b' ');
            match &mut cur {
                Some((b, _, t1, p, n)) if !starts_word => {
                    b.extend_from_slice(bytes);
                    *t1 = data.t1;
                    *p += data.p;
                    *n += 1;
                }
                _ => {
                    flush(&mut cur, &mut words);
                    cur = Some((bytes.to_vec(), data.t0, data.t1, data.p, 1));
                }
            }
        }
        // Words never span segments.
        flush(&mut cur, &mut words);
    }
    flush(&mut cur, &mut words);
    // Punctuation-only tokens ("," ".") become their own "words" when they
    // carry a leading space; drop them.
    words.retain(|w| w.text.chars().any(char::is_alphanumeric));
    Ok(words)
}

#[async_trait::async_trait]
impl Asr for WhisperAsr {
    fn name(&self) -> &'static str {
        "whisper"
    }

    fn model_version(&self) -> &str {
        WHISPER_MODEL_VERSION
    }

    async fn transcribe(&self, request: &AsrRequest) -> Result<AsrTranscript, AsrError> {
        if request.samples_16k.is_empty() {
            return Ok(AsrTranscript {
                model_version: WHISPER_MODEL_VERSION.into(),
                language: request.language.clone().unwrap_or_else(|| "en".into()),
                text: String::new(),
                words: Vec::new(),
                duration_ms: 0,
            });
        }
        let ctx = self.ctx.clone();
        let threads = self.threads;
        let req = request.clone();
        let words = tokio::task::spawn_blocking(move || run(&ctx, threads, &req))
            .await
            .map_err(|e| AsrError::Failed(format!("whisper task failed: {e}")))??;
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(AsrTranscript {
            model_version: WHISPER_MODEL_VERSION.into(),
            language: request.language.clone().unwrap_or_else(|| "en".into()),
            text,
            words,
            duration_ms: request.duration_ms(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_model_file_is_model_missing() {
        let e = WhisperAsr::load(Path::new("/nonexistent/ggml.bin"), 2).unwrap_err();
        assert!(matches!(e, AsrError::ModelMissing(_)));
    }

    /// Runs only when `WHISPER_MODEL_PATH` is set and the file exists (tests
    /// never download models).
    #[tokio::test]
    async fn transcribes_silence_without_panicking_when_the_model_exists() {
        if std::env::var_os(crate::ENV_WHISPER_MODEL_PATH).is_none_or(|v| v.is_empty()) {
            eprintln!("WHISPER_MODEL_PATH unset; skipping");
            return;
        }
        let path = crate::whisper_model_path();
        if !path.is_file() {
            eprintln!("{} missing; skipping", path.display());
            return;
        }
        let asr = WhisperAsr::load(&path, 4).unwrap();
        let t = asr
            .transcribe(&AsrRequest {
                samples_16k: vec![0.0; 16_000 * 2],
                language: Some("en".into()),
                hint: None,
                timeout_ms: 60_000,
            })
            .await
            .unwrap();
        assert!(t.words.iter().all(|w| w.start_ms <= w.end_ms));
    }
}
