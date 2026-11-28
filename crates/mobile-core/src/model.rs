//! The acoustic model seam: [`LocalModel`].
//!
//! The trait is exported to Swift and Kotlin (`with_foreign`), so a phone app
//! can back it with Core ML, NNAPI or ONNX Runtime Mobile. On the host the
//! `onnx` feature provides [`OnnxModel`] (model A INT8 through
//! `clearspeak-inference`, the same `ort` pin as the server). [`FakeModel`]
//! is a deterministic stand-in for tests.

use std::sync::Arc;

use clearspeak_domain::Phoneme;

use crate::CoreError;

/// Model vocabulary: CTC blank id and the token string of every id.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ModelVocab {
    /// CTC blank id.
    pub blank_id: u32,
    /// Token for each id (eSpeak IPA for model A).
    pub labels: Vec<String>,
}

/// Frame-level log-posteriors, row-major `[frames, vocab]`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Posteriors {
    /// Number of 20 ms frames.
    pub frames: u32,
    /// Vocabulary size.
    pub vocab: u32,
    /// `frames * vocab` values of `log_softmax(logits)`.
    pub data: Vec<f32>,
}

/// An acoustic model that turns 16 kHz audio into CTC log-posteriors.
#[uniffi::export(with_foreign)]
pub trait LocalModel: Send + Sync {
    /// Version string, reported in `LocalResult.model_version`.
    fn version(&self) -> String;
    /// The model vocabulary.
    fn vocab(&self) -> ModelVocab;
    /// Frame-level `log_softmax` for 16 kHz mono samples in -1..1 (the
    /// implementation does its own input normalisation).
    fn log_posteriors(&self, samples: Vec<f32>) -> Result<Posteriors, CoreError>;
}

/// Model A (or any wav2vec2 CTC export) through ONNX Runtime on the host.
#[cfg(feature = "onnx")]
pub struct OnnxModel {
    inner: clearspeak_inference::AcousticModel,
}

#[cfg(feature = "onnx")]
impl std::fmt::Debug for OnnxModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.inner.fmt(f)
    }
}

#[cfg(feature = "onnx")]
impl OnnxModel {
    /// Load the ONNX file; the vocabulary defaults to `<path>.vocab.json` (or
    /// the fp32 model's for an `.int8.onnx` copy).
    pub fn load(
        path: &str,
        vocab_path: Option<&str>,
        version: Option<&str>,
        threads: u32,
    ) -> Result<Self, CoreError> {
        let mut cfg = clearspeak_inference::ModelConfig::new(path);
        cfg.vocab_path = vocab_path.map(Into::into);
        cfg.version = version.map(str::to_owned);
        cfg.intra_threads = threads.max(1) as usize;
        let inner =
            clearspeak_inference::AcousticModel::load(&cfg).map_err(|e| CoreError::Model {
                reason: e.to_string(),
            })?;
        Ok(Self { inner })
    }
}

#[cfg(feature = "onnx")]
impl LocalModel for OnnxModel {
    fn version(&self) -> String {
        self.inner.version().to_owned()
    }
    fn vocab(&self) -> ModelVocab {
        let v = self.inner.vocab();
        ModelVocab {
            blank_id: v.blank_id as u32,
            labels: v.labels.clone(),
        }
    }
    fn log_posteriors(&self, samples: Vec<f32>) -> Result<Posteriors, CoreError> {
        let lp = self
            .inner
            .log_posteriors(&samples)
            .map_err(|e| CoreError::Model {
                reason: e.to_string(),
            })?;
        Ok(Posteriors {
            frames: lp.frames as u32,
            vocab: lp.vocab as u32,
            data: lp.data,
        })
    }
}

/// A fake model for tests: the vocabulary is blank plus every token the phone
/// mapping needs; frame `t` puts probability 0.999 on `script[t % len]`
/// (`None` = blank). One frame per 320 samples, like wav2vec2.
#[derive(Debug, Clone)]
pub struct FakeModel {
    labels: Vec<String>,
    script: Vec<Option<String>>,
}

impl FakeModel {
    /// A fake that spells `script`, one token per 20 ms frame, cycling.
    pub fn new(script: Vec<Option<String>>) -> Self {
        let mut labels = vec!["<pad>".to_owned()];
        for p in Phoneme::ALL {
            for t in clearspeak_speech::tokens::posterior_tokens(p) {
                if !labels.iter().any(|l| l == t) {
                    labels.push(t.to_owned());
                }
            }
        }
        Self { labels, script }
    }

    /// The fake as a shareable [`LocalModel`].
    pub fn shared(script: Vec<Option<String>>) -> Arc<dyn LocalModel> {
        Arc::new(Self::new(script))
    }

    /// The token the fake uses for `phone` (first posterior token).
    pub fn token(phone: Phoneme) -> String {
        clearspeak_speech::tokens::posterior_tokens(phone)[0].to_owned()
    }
}

impl LocalModel for FakeModel {
    fn version(&self) -> String {
        "fake".into()
    }
    fn vocab(&self) -> ModelVocab {
        ModelVocab {
            blank_id: 0,
            labels: self.labels.clone(),
        }
    }
    fn log_posteriors(&self, samples: Vec<f32>) -> Result<Posteriors, CoreError> {
        let frames = samples.len() / 320;
        let v = self.labels.len();
        let lo = (0.001f32 / (v - 1) as f32).ln();
        let mut data = vec![lo; frames * v];
        if !self.script.is_empty() {
            for t in 0..frames {
                let id = match &self.script[t % self.script.len()] {
                    None => 0,
                    Some(tok) => self.labels.iter().position(|l| l == tok).ok_or_else(|| {
                        CoreError::Model {
                            reason: format!("fake script token {tok:?} not in vocabulary"),
                        }
                    })?,
                };
                data[t * v + id] = 0.999f32.ln();
            }
        }
        Ok(Posteriors {
            frames: frames as u32,
            vocab: v as u32,
            data,
        })
    }
}
