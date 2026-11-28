//! Kokoro-82M ONNX in-process (feature `kokoro`).
//!
//! Inputs of `kokoro-v1.0.onnx`: `tokens` int64 `[1, n + 2]` (pad id 0 at both
//! ends), `style` float `[1, 256]` (the voice row for `n` tokens) and `speed`
//! float `[1]`; output `audio` float at 24 kHz. Text longer than
//! [`crate::g2p::MAX_TOKENS`] tokens is cut at punctuation, then spaces.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clearspeak_domain::Accent;
use clearspeak_speech::lexicon::Lexicon;
use ort::session::Session;
use ort::value::Tensor;

use crate::g2p::{G2p, MAX_TOKENS, tokenize};
use crate::voices::Voices;
use crate::{
    DEFAULT_VOICE_UK, DEFAULT_VOICE_US, KOKORO_SAMPLE_RATE, Tts, TtsAudio, TtsError, TtsRequest,
};

/// Model version reported in [`TtsAudio::model_version`].
pub const KOKORO_VERSION: &str = "kokoro-82m-v1.0";

/// Where the model and voices live.
#[derive(Debug, Clone, PartialEq)]
pub struct KokoroConfig {
    /// `kokoro-v1.0.onnx`.
    pub model_path: PathBuf,
    /// `voices-v1.0.bin`.
    pub voices_path: PathBuf,
    /// ONNX Runtime intra-op threads.
    pub intra_threads: usize,
}

struct Inner {
    session: Mutex<Session>,
    voices: Voices,
    g2p: G2p,
}

/// Kokoro TTS. Cheap to clone; one ONNX session behind a mutex.
#[derive(Clone)]
pub struct KokoroTts {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for KokoroTts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KokoroTts")
            .field("voices", &self.inner.voices.names().count())
            .finish()
    }
}

fn ort_err(e: impl std::fmt::Display) -> TtsError {
    TtsError::Failed(format!("onnx runtime: {e}"))
}

impl KokoroTts {
    /// Load the model and voices; the lexicon drives the G2P.
    pub fn load(cfg: &KokoroConfig, lexicon: Arc<Lexicon>) -> Result<Self, TtsError> {
        for p in [&cfg.model_path, &cfg.voices_path] {
            if !p.exists() {
                return Err(TtsError::ModelMissing(p.display().to_string()));
            }
        }
        let bytes = std::fs::read(&cfg.voices_path)
            .map_err(|e| TtsError::Failed(format!("read voices: {e}")))?;
        let voices = Voices::parse(&bytes)?;
        let session = Session::builder()
            .map_err(ort_err)?
            .with_intra_threads(cfg.intra_threads.max(1))
            .map_err(ort_err)?
            .commit_from_file(&cfg.model_path)
            .map_err(ort_err)?;
        tracing::info!(model = %cfg.model_path.display(), voices = voices.names().count(), "kokoro loaded");
        Ok(Self {
            inner: Arc::new(Inner {
                session: Mutex::new(session),
                voices,
                g2p: G2p::new(lexicon),
            }),
        })
    }

    /// The G2P in use.
    pub fn g2p(&self) -> &G2p {
        &self.inner.g2p
    }

    /// Synthesise on the calling thread.
    pub fn synthesize_blocking(&self, request: &TtsRequest) -> Result<TtsAudio, TtsError> {
        self.inner.run(request)
    }

    /// Run one short sentence so the first real request skips lazy init.
    pub fn warm_up(&self) -> Result<Duration, TtsError> {
        let t = std::time::Instant::now();
        self.inner.run(&TtsRequest {
            text: "Hello.".into(),
            voice: None,
            accent: Accent::Us,
            speed: 1.0,
            timeout_ms: 30_000,
        })?;
        Ok(t.elapsed())
    }
}

impl Inner {
    fn run(&self, request: &TtsRequest) -> Result<TtsAudio, TtsError> {
        let voice = request
            .voice
            .clone()
            .unwrap_or_else(|| match request.accent {
                Accent::Us => DEFAULT_VOICE_US.to_owned(),
                Accent::Uk => DEFAULT_VOICE_UK.to_owned(),
            });
        if !self.voices.contains(&voice) {
            return Err(TtsError::UnknownVoice(voice));
        }
        let speed = if request.speed.is_finite() && request.speed > 0.0 {
            request.speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let phonemes = self.g2p.phonemize(&request.text, request.accent);
        let mut samples = Vec::new();
        let gap = vec![0.0f32; (KOKORO_SAMPLE_RATE / 10) as usize];
        for chunk in chunks(&phonemes, MAX_TOKENS) {
            let tokens = tokenize(&chunk);
            if tokens.is_empty() {
                continue;
            }
            let audio = self.infer(&tokens, &voice, speed)?;
            if !samples.is_empty() {
                samples.extend_from_slice(&gap);
            }
            samples.extend(trim_silence(&audio));
        }
        if samples.is_empty() {
            return Err(TtsError::Failed(format!(
                "nothing to say in {:?}",
                request.text
            )));
        }
        Ok(TtsAudio {
            samples,
            sample_rate: KOKORO_SAMPLE_RATE,
            voice,
            model_version: KOKORO_VERSION.into(),
        })
    }

    fn infer(&self, tokens: &[i64], voice: &str, speed: f32) -> Result<Vec<f32>, TtsError> {
        let style = self
            .voices
            .style(voice, tokens.len())
            .ok_or_else(|| TtsError::UnknownVoice(voice.into()))?
            .to_vec();
        let mut ids = Vec::with_capacity(tokens.len() + 2);
        ids.push(0i64);
        ids.extend_from_slice(tokens);
        ids.push(0);
        let n = ids.len();
        let t_tokens = Tensor::from_array(([1usize, n], ids)).map_err(ort_err)?;
        let t_style = Tensor::from_array(([1usize, style.len()], style)).map_err(ort_err)?;
        let t_speed = Tensor::from_array(([1usize], vec![speed])).map_err(ort_err)?;
        let mut session = self
            .session
            .lock()
            .map_err(|_| TtsError::Failed("session mutex poisoned".into()))?;
        let outputs = session
            .run(ort::inputs![
                "tokens" => t_tokens,
                "style" => t_style,
                "speed" => t_speed,
            ])
            .map_err(ort_err)?;
        let (_, audio) = outputs["audio"]
            .try_extract_tensor::<f32>()
            .map_err(ort_err)?;
        Ok(audio.to_vec())
    }
}

/// Cut a phoneme string into pieces of at most `max` tokens, preferring
/// sentence and clause punctuation, then spaces.
fn chunks(phonemes: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest: &str = phonemes.trim();
    while tokenize(rest).len() > max {
        let chars: Vec<(usize, char)> = rest.char_indices().collect();
        let mut count = 0;
        let mut cut_punct = None;
        let mut cut_space = None;
        for &(i, c) in &chars {
            if crate::g2p::token_id(c).is_some() {
                count += 1;
            }
            if count > max {
                break;
            }
            if matches!(c, '.' | '!' | '?' | ';' | ':' | ',') {
                cut_punct = Some(i + c.len_utf8());
            } else if c == ' ' {
                cut_space = Some(i);
            }
        }
        let cut = cut_punct
            .or(cut_space)
            .unwrap_or_else(|| chars.get(max).map_or(rest.len(), |&(i, _)| i));
        out.push(rest[..cut].trim().to_owned());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        out.push(rest.to_owned());
    }
    out
}

/// Trim leading and trailing silence (frames 40 dB under the loudest), keeping
/// 30 ms of margin.
pub fn trim_silence(audio: &[f32]) -> Vec<f32> {
    const FRAME: usize = 240; // 10 ms
    if audio.len() < FRAME * 3 {
        return audio.to_vec();
    }
    let rms: Vec<f32> = audio
        .chunks(FRAME)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let peak = rms.iter().copied().fold(0.0f32, f32::max);
    if peak <= 0.0 {
        return Vec::new();
    }
    let thr = peak * 0.01;
    let first = rms.iter().position(|&r| r > thr).unwrap_or(0);
    let last = rms.iter().rposition(|&r| r > thr).unwrap_or(rms.len() - 1);
    let start = first.saturating_sub(3) * FRAME;
    let end = ((last + 4) * FRAME).min(audio.len());
    audio[start..end].to_vec()
}

#[async_trait::async_trait]
impl Tts for KokoroTts {
    fn name(&self) -> &'static str {
        "kokoro"
    }

    fn model_version(&self) -> &str {
        KOKORO_VERSION
    }

    async fn synthesize(&self, request: &TtsRequest) -> Result<TtsAudio, TtsError> {
        let inner = self.inner.clone();
        let req = request.clone();
        let job = tokio::task::spawn_blocking(move || inner.run(&req));
        match tokio::time::timeout(Duration::from_millis(request.timeout_ms.max(1)), job).await {
            Err(_) => Err(TtsError::Timeout),
            Ok(Err(e)) => Err(TtsError::Failed(format!("tts task: {e}"))),
            Ok(Ok(r)) => r,
        }
    }
}

/// Paths from `KOKORO_MODEL` / `KOKORO_VOICES` (defaults under
/// `~/clearspeak-models/kokoro/`), threads from `KOKORO_THREADS` (default 8).
pub fn config_from_env() -> KokoroConfig {
    let get = |k: &str, d: &str| {
        std::env::var(k)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| d.into())
    };
    KokoroConfig {
        model_path: expand_home(&get(crate::ENV_KOKORO_MODEL, crate::DEFAULT_KOKORO_MODEL)),
        voices_path: expand_home(&get(crate::ENV_KOKORO_VOICES, crate::DEFAULT_KOKORO_VOICES)),
        intra_threads: std::env::var("KOKORO_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8),
    }
}

/// Expand a leading `~/`.
pub fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => PathBuf::from(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_respect_the_cap() {
        let s = "ab, cd. ef gh";
        assert_eq!(chunks(s, 100), vec![s.to_string()]);
        let c = chunks(s, 7);
        assert!(c.iter().all(|x| tokenize(x).len() <= 7), "{c:?}");
        assert_eq!(c[0], "ab, cd.");
    }

    #[test]
    fn trims_silence() {
        let mut a = vec![0.0f32; 24_000];
        for (i, v) in a.iter_mut().enumerate().skip(10_000).take(2_400) {
            *v = (i as f32 * 0.1).sin() * 0.5;
        }
        let t = trim_silence(&a);
        assert!(t.len() < 4_500 && t.len() >= 2_400, "{}", t.len());
    }

    /// Real model check; runs only when the model files exist and `LEXICON_PATH` is set.
    #[test]
    fn real_model_says_hello_if_present() {
        let cfg = config_from_env();
        let lex = expand_home(&std::env::var("LEXICON_PATH").unwrap_or_default());
        if !cfg.model_path.exists() || !lex.is_file() {
            eprintln!("skipping: kokoro model or lexicon missing");
            return;
        }
        let lexicon = Arc::new(Lexicon::load_cmudict(&lex).unwrap());
        let tts = KokoroTts::load(&cfg, lexicon).unwrap();
        for accent in [Accent::Us, Accent::Uk] {
            let a = tts
                .synthesize_blocking(&TtsRequest {
                    text: "Hello, how can I help you today?".into(),
                    voice: None,
                    accent,
                    speed: 1.0,
                    timeout_ms: 30_000,
                })
                .unwrap();
            assert_eq!(a.sample_rate, 24_000);
            let ms = a.duration_ms();
            assert!((800..5_000).contains(&ms), "{ms} ms");
            let peak = a.samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.05, "peak {peak}");
        }
    }
}
