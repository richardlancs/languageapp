//! Text to speech for the conversation partner (P3-ENG-1).
//!
//! [`Tts`] is the port. Implementations:
//! - `KokoroTts` (added by `phase3/conversation` behind the `kokoro` cargo
//!   feature): Kokoro-82M (Apache-2.0) ONNX run in-process with `ort` (same pin
//!   as `clearspeak-inference`), fed by our own G2P: CMUdict ARPAbet from
//!   `clearspeak-speech` mapped to Kokoro's phoneme vocabulary. No espeak-ng
//!   (GPL) and no Python on the request path. Files: [`ENV_KOKORO_MODEL`],
//!   [`ENV_KOKORO_VOICES`] (default `~/clearspeak-models/kokoro/`).
//! - [`FakeTts`]: deterministic tone, used by tests and CI.

#![forbid(unsafe_code)]

pub mod g2p;
#[cfg(feature = "kokoro")]
pub mod kokoro;
pub mod voices;

use std::sync::Arc;

use clearspeak_domain::Accent;
use clearspeak_speech::lexicon::Lexicon;

#[cfg(feature = "kokoro")]
pub use kokoro::{KOKORO_VERSION, KokoroConfig, KokoroTts};

/// Env var choosing the TTS: `kokoro` (default when built with the feature), `fake` or `off`.
pub const ENV_TTS_PROVIDER: &str = "TTS_PROVIDER";
/// Env var with the Kokoro ONNX model path.
pub const ENV_KOKORO_MODEL: &str = "KOKORO_MODEL";
/// Env var with the Kokoro voices file path.
pub const ENV_KOKORO_VOICES: &str = "KOKORO_VOICES";
/// Default Kokoro model path.
pub const DEFAULT_KOKORO_MODEL: &str = "~/clearspeak-models/kokoro/kokoro-v1.0.onnx";
/// Default Kokoro voices path.
pub const DEFAULT_KOKORO_VOICES: &str = "~/clearspeak-models/kokoro/voices-v1.0.bin";
/// Kokoro output sample rate.
pub const KOKORO_SAMPLE_RATE: u32 = 24_000;
/// Default US voice.
pub const DEFAULT_VOICE_US: &str = "af_heart";
/// Default UK voice.
pub const DEFAULT_VOICE_UK: &str = "bf_emma";

/// One synthesis request (one sentence; callers split longer text).
#[derive(Debug, Clone, PartialEq)]
pub struct TtsRequest {
    /// Text, at most a few sentences.
    pub text: String,
    /// Voice ID (`af_heart`); `None` picks the accent default.
    pub voice: Option<String>,
    /// Accent.
    pub accent: Accent,
    /// Speed factor, 0.5 to 2.0 (1.0 normal; lower for beginners).
    pub speed: f32,
    /// Deadline, milliseconds.
    pub timeout_ms: u64,
}

/// Synthesised audio, mono.
#[derive(Debug, Clone, PartialEq)]
pub struct TtsAudio {
    /// Samples, -1.0..1.0.
    pub samples: Vec<f32>,
    /// Sample rate, Hz.
    pub sample_rate: u32,
    /// Voice used.
    pub voice: String,
    /// Model version.
    pub model_version: String,
}

impl TtsAudio {
    /// Length in milliseconds.
    pub fn duration_ms(&self) -> u32 {
        if self.sample_rate == 0 {
            return 0;
        }
        u32::try_from(self.samples.len() as u64 * 1000 / u64::from(self.sample_rate))
            .unwrap_or(u32::MAX)
    }

    /// The same audio at another sample rate (windowed-sinc interpolation;
    /// `16_000` gives what the scorer and the free-speech pipeline take).
    pub fn resample(&self, rate: u32) -> TtsAudio {
        let mut out = self.clone();
        out.samples = resample(&self.samples, self.sample_rate, rate);
        out.sample_rate = rate;
        out
    }

    /// 16-bit PCM WAV bytes (what `GET .../turns/{index}/audio` serves).
    pub fn to_wav_bytes(&self) -> Vec<u8> {
        let data_len = u32::try_from(self.samples.len() * 2).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&(self.sample_rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in &self.samples {
            let v = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }
}

/// Resample mono audio from `from` Hz to `to` Hz with a Hann-windowed sinc
/// (low-pass at the lower Nyquist rate, 16 taps per side).
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || from == 0 || to == 0 || samples.is_empty() {
        return samples.to_vec();
    }
    const HALF: i64 = 16;
    let ratio = f64::from(to) / f64::from(from);
    let cutoff = ratio.min(1.0);
    let n_out = (samples.len() as f64 * ratio).round() as usize;
    let mut out = Vec::with_capacity(n_out);
    for j in 0..n_out {
        let t = j as f64 / ratio;
        let centre = t.floor() as i64;
        let mut acc = 0.0f64;
        let mut wsum = 0.0f64;
        for k in (centre - HALF + 1)..=(centre + HALF) {
            if k < 0 || k as usize >= samples.len() {
                continue;
            }
            let x = (t - k as f64) * cutoff;
            let sinc = if x.abs() < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.5 + 0.5 * (std::f64::consts::PI * (t - k as f64) / HALF as f64).cos();
            let c = sinc * w;
            acc += f64::from(samples[k as usize]) * c;
            wsum += c;
        }
        out.push(if wsum.abs() > 1e-9 {
            (acc / wsum) as f32
        } else {
            0.0
        });
    }
    out
}

/// The TTS chosen by `TTS_PROVIDER`: `off` -> `None`; `fake` -> [`FakeTts`];
/// `kokoro` (the default) -> `KokoroTts` from `KOKORO_MODEL` / `KOKORO_VOICES`
/// over `lexicon`, which fails with [`TtsError::NotConfigured`] when the crate
/// was built without the `kokoro` feature and [`TtsError::ModelMissing`] when
/// the files are absent.
pub fn tts_from_env(lexicon: Arc<Lexicon>) -> Result<Option<Arc<dyn Tts>>, TtsError> {
    let choice = std::env::var(ENV_TTS_PROVIDER).unwrap_or_default();
    match choice.trim() {
        "off" | "none" => Ok(None),
        "fake" => Ok(Some(Arc::new(FakeTts))),
        _ => kokoro_from_env(lexicon),
    }
}

#[cfg(feature = "kokoro")]
fn kokoro_from_env(lexicon: Arc<Lexicon>) -> Result<Option<Arc<dyn Tts>>, TtsError> {
    let tts = KokoroTts::load(&kokoro::config_from_env(), lexicon)?;
    Ok(Some(Arc::new(tts)))
}

#[cfg(not(feature = "kokoro"))]
fn kokoro_from_env(_lexicon: Arc<Lexicon>) -> Result<Option<Arc<dyn Tts>>, TtsError> {
    Err(TtsError::NotConfigured(
        "built without the `kokoro` feature; set TTS_PROVIDER=fake or rebuild".into(),
    ))
}

/// TTS failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TtsError {
    /// TTS switched off or not built in.
    #[error("tts not configured: {0}")]
    NotConfigured(String),
    /// Model or voices file missing.
    #[error("tts model missing: {0}")]
    ModelMissing(String),
    /// A word could not be turned into phonemes.
    #[error("no pronunciation for {0:?}")]
    UnknownWord(String),
    /// Unknown voice.
    #[error("unknown voice {0:?}")]
    UnknownVoice(String),
    /// Synthesis failed.
    #[error("tts failed: {0}")]
    Failed(String),
    /// Deadline exceeded.
    #[error("tts timed out")]
    Timeout,
}

/// A speech synthesiser.
#[async_trait::async_trait]
pub trait Tts: Send + Sync + 'static {
    /// `kokoro` or `fake`.
    fn name(&self) -> &'static str;
    /// Model version.
    fn model_version(&self) -> &str;
    /// True if calls cost money (always false for the local implementations).
    fn is_paid(&self) -> bool {
        false
    }
    /// Synthesise one request.
    async fn synthesize(&self, request: &TtsRequest) -> Result<TtsAudio, TtsError>;
}

/// Deterministic TTS: a quiet 220 Hz tone, 60 ms per character, 24 kHz.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeTts;

#[async_trait::async_trait]
impl Tts for FakeTts {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn model_version(&self) -> &str {
        "fake-tts-1"
    }

    async fn synthesize(&self, request: &TtsRequest) -> Result<TtsAudio, TtsError> {
        let speed = if request.speed > 0.0 {
            request.speed
        } else {
            1.0
        };
        let ms = request.text.chars().count() as f32 * 60.0 / speed;
        let n = (ms * KOKORO_SAMPLE_RATE as f32 / 1000.0) as usize;
        let samples = (0..n)
            .map(|i| {
                0.1 * (std::f32::consts::TAU * 220.0 * i as f32 / KOKORO_SAMPLE_RATE as f32).sin()
            })
            .collect();
        let voice = request.voice.clone().unwrap_or_else(|| {
            match request.accent {
                Accent::Us => DEFAULT_VOICE_US,
                Accent::Uk => DEFAULT_VOICE_UK,
            }
            .to_string()
        });
        Ok(TtsAudio {
            samples,
            sample_rate: KOKORO_SAMPLE_RATE,
            voice,
            model_version: self.model_version().into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fake_is_deterministic_and_writes_wav() {
        let req = TtsRequest {
            text: "Hello there.".into(),
            voice: None,
            accent: Accent::Uk,
            speed: 1.0,
            timeout_ms: 1_000,
        };
        let a = FakeTts.synthesize(&req).await.unwrap();
        let b = FakeTts.synthesize(&req).await.unwrap();
        assert_eq!(a, b);
        assert_eq!(a.voice, DEFAULT_VOICE_UK);
        assert_eq!(a.duration_ms(), 720);
        let wav = a.to_wav_bytes();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav.len(), 44 + a.samples.len() * 2);
        let r = a.resample(16_000);
        assert_eq!(r.sample_rate, 16_000);
        assert_eq!(r.samples.len(), a.samples.len() * 2 / 3);
        // A 220 Hz tone survives resampling with its level.
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        assert!((rms(&r.samples[100..r.samples.len() - 100]) - rms(&a.samples)).abs() < 0.01);
    }
}
