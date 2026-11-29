//! Model inference wrapper for Clearspeak.
//!
//! Owns: the ONNX Runtime (`ort` 2.0 rc) session wrapper for the CTC phoneme
//! model chosen in Phase 0 (`facebook/wav2vec2-lv-60-espeak-cv-ft`, exported by
//! `ml/export/export_onnx.py`), its vocabulary file, and model versioning.
//! CPU only for now; the `cuda` feature switches on the CUDA execution
//! provider build of ONNX Runtime for GPU hosts.
//!
//! [`AcousticModel::log_posteriors`] normalises the waveform to zero mean and
//! unit variance (as the Hugging Face `Wav2Vec2FeatureExtractor` does), runs the
//! model and returns the frame-level `log_softmax` over the vocabulary.

#![forbid(unsafe_code)]

mod digest;

pub use digest::{Sha256, sha256_file, sha256_hex};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ort::session::Session;
use ort::value::Tensor;

/// Errors from loading or running the model.
#[derive(Debug, thiserror::Error)]
pub enum InferenceError {
    /// The model or vocabulary file is missing or unreadable.
    #[error("cannot read {path}: {reason}")]
    Io {
        /// File that failed.
        path: String,
        /// Underlying error.
        reason: String,
    },
    /// The vocabulary file is malformed.
    #[error("invalid vocabulary {path}: {reason}")]
    Vocab {
        /// File that failed.
        path: String,
        /// What was wrong.
        reason: String,
    },
    /// ONNX Runtime returned an error.
    #[error("onnx runtime: {0}")]
    Ort(String),
    /// The input is empty or too short for the model's receptive field.
    #[error("audio too short for the acoustic model ({0} samples)")]
    TooShort(usize),
}

fn ort_err(e: impl std::fmt::Display) -> InferenceError {
    InferenceError::Ort(e.to_string())
}

/// Model vocabulary (`<model>.vocab.json` from `export_onnx.py`).
#[derive(Debug, Clone)]
pub struct Vocab {
    /// CTC blank id (the tokenizer's pad token).
    pub blank_id: usize,
    /// Token string for each id.
    pub labels: Vec<String>,
}

#[derive(serde::Deserialize)]
struct VocabFile {
    blank_id: usize,
    labels: HashMap<String, String>,
}

impl Vocab {
    /// Load a vocabulary JSON file: `{"blank_id": 0, "labels": {"0": "<pad>", ...}}`.
    pub fn load(path: &Path) -> Result<Self, InferenceError> {
        let text = std::fs::read_to_string(path).map_err(|e| InferenceError::Io {
            path: path.display().to_string(),
            reason: e.to_string(),
        })?;
        Self::parse(&text).map_err(|reason| InferenceError::Vocab {
            path: path.display().to_string(),
            reason,
        })
    }

    /// Parse vocabulary JSON.
    pub fn parse(text: &str) -> Result<Self, String> {
        let f: VocabFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let n = f.labels.len();
        let mut labels = vec![None; n];
        for (k, v) in f.labels {
            let i: usize = k.parse().map_err(|_| format!("bad id {k:?}"))?;
            let slot = labels
                .get_mut(i)
                .ok_or_else(|| format!("id {i} out of range (have {n} labels)"))?;
            *slot = Some(v);
        }
        let labels: Vec<String> = labels
            .into_iter()
            .enumerate()
            .map(|(i, l)| l.ok_or_else(|| format!("id {i} missing")))
            .collect::<Result<_, _>>()?;
        if f.blank_id >= labels.len() {
            return Err(format!("blank_id {} out of range", f.blank_id));
        }
        Ok(Self {
            blank_id: f.blank_id,
            labels,
        })
    }
}

/// How to load the acoustic model.
#[derive(Debug, Clone)]
pub struct ModelConfig {
    /// ONNX file (`MODEL_PATH`). External data (`A.onnx.data`) must sit next to it.
    pub path: PathBuf,
    /// Vocabulary JSON. `None` looks for `<path>.vocab.json`, then for the fp32
    /// model's vocabulary when `path` is an `.int8.onnx` copy.
    pub vocab_path: Option<PathBuf>,
    /// Version string reported in `ScoringResult.model_version` (`MODEL_VERSION`).
    /// `None` uses the file name.
    pub version: Option<String>,
    /// ONNX Runtime intra-op threads.
    pub intra_threads: usize,
}

impl ModelConfig {
    /// Config for `path` with defaults (4 threads, as in the Phase 0 bake-off).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            vocab_path: None,
            version: None,
            intra_threads: 4,
        }
    }

    fn resolve_vocab(&self) -> PathBuf {
        if let Some(p) = &self.vocab_path {
            return p.clone();
        }
        let direct = PathBuf::from(format!("{}.vocab.json", self.path.display()));
        if direct.exists() {
            return direct;
        }
        let s = self.path.display().to_string();
        if let Some(stem) = s.strip_suffix(".int8.onnx") {
            return PathBuf::from(format!("{stem}.onnx.vocab.json"));
        }
        direct
    }
}

/// Frame-level log-posteriors, row-major `[frames, vocab]`.
#[derive(Debug, Clone)]
pub struct LogPosteriors {
    /// Number of 20 ms frames.
    pub frames: usize,
    /// Vocabulary size.
    pub vocab: usize,
    /// `frames * vocab` values of `log_softmax(logits)`.
    pub data: Vec<f32>,
}

/// The loaded acoustic model. One ONNX Runtime session behind a mutex: requests
/// are served one at a time, each using `intra_threads` cores. Run several
/// processes (or add a session pool) to scale out.
pub struct AcousticModel {
    session: Mutex<Session>,
    vocab: Vocab,
    version: String,
    path: PathBuf,
}

impl std::fmt::Debug for AcousticModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcousticModel")
            .field("path", &self.path)
            .field("version", &self.version)
            .field("vocab", &self.vocab.labels.len())
            .finish()
    }
}

/// Minimum input length: wav2vec2's conv front end needs 400 samples for one frame.
pub const MIN_SAMPLES: usize = 400;

impl AcousticModel {
    /// Load the model and its vocabulary.
    pub fn load(cfg: &ModelConfig) -> Result<Self, InferenceError> {
        if !cfg.path.exists() {
            return Err(InferenceError::Io {
                path: cfg.path.display().to_string(),
                reason: "not found".into(),
            });
        }
        let vocab = Vocab::load(&cfg.resolve_vocab())?;
        let session = Session::builder()
            .map_err(ort_err)?
            .with_intra_threads(cfg.intra_threads.max(1))
            .map_err(ort_err)?
            .commit_from_file(&cfg.path)
            .map_err(ort_err)?;
        let version = cfg.version.clone().unwrap_or_else(|| {
            cfg.path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "unknown".into())
        });
        tracing::info!(path = %cfg.path.display(), %version, threads = cfg.intra_threads, "acoustic model loaded");
        Ok(Self {
            session: Mutex::new(session),
            vocab,
            version,
            path: cfg.path.clone(),
        })
    }

    /// The model vocabulary.
    pub fn vocab(&self) -> &Vocab {
        &self.vocab
    }

    /// Model version string.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Run the model `runs` times on 2 s of low-level noise so the first real
    /// request does not pay for lazy initialisation. Returns the last run's time.
    pub fn warm_up(&self, runs: usize) -> Result<Duration, InferenceError> {
        let mut seed = 0x2545_f491_u32;
        let noise: Vec<f32> = (0..32_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 - 0.5) * 0.01
            })
            .collect();
        let mut last = Duration::ZERO;
        for _ in 0..runs.max(1) {
            let t = Instant::now();
            self.log_posteriors(&noise)?;
            last = t.elapsed();
        }
        Ok(last)
    }

    /// Normalise `samples` (16 kHz mono, -1..1), run the model, and return the
    /// frame-level `log_softmax`.
    pub fn log_posteriors(&self, samples: &[f32]) -> Result<LogPosteriors, InferenceError> {
        if samples.len() < MIN_SAMPLES {
            return Err(InferenceError::TooShort(samples.len()));
        }
        let x = normalise(samples);
        let input = Tensor::from_array(([1usize, x.len()], x)).map_err(ort_err)?;
        let mut session = self
            .session
            .lock()
            .map_err(|_| InferenceError::Ort("session mutex poisoned".into()))?;
        let outputs = session
            .run(ort::inputs!["input_values" => input])
            .map_err(ort_err)?;
        let (shape, logits) = outputs["logits"]
            .try_extract_tensor::<f32>()
            .map_err(ort_err)?;
        if shape.len() != 3 {
            return Err(InferenceError::Ort(format!(
                "unexpected logits rank {}",
                shape.len()
            )));
        }
        let (frames, vocab) = (shape[1] as usize, shape[2] as usize);
        let data = log_softmax_rows(logits, frames, vocab);
        Ok(LogPosteriors {
            frames,
            vocab,
            data,
        })
    }
}

/// Zero-mean, unit-variance normalisation as in `Wav2Vec2FeatureExtractor`
/// (`(x - mean) / sqrt(var + 1e-7)`, population variance).
pub fn normalise(samples: &[f32]) -> Vec<f32> {
    let n = samples.len().max(1) as f64;
    let mean = samples.iter().map(|&v| v as f64).sum::<f64>() / n;
    let var = samples
        .iter()
        .map(|&v| (v as f64 - mean).powi(2))
        .sum::<f64>()
        / n;
    let sd = (var + 1e-7).sqrt();
    samples
        .iter()
        .map(|&v| ((v as f64 - mean) / sd) as f32)
        .collect()
}

/// Row-wise `log_softmax` of a `[frames, vocab]` buffer.
pub fn log_softmax_rows(logits: &[f32], frames: usize, vocab: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * vocab);
    for row in logits.chunks_exact(vocab).take(frames) {
        let m = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let lse = m + row.iter().map(|v| (v - m).exp()).sum::<f32>().ln();
        out.extend(row.iter().map(|v| v - lse));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_gives_zero_mean_unit_variance() {
        let x: Vec<f32> = (0..1000)
            .map(|i| (i as f32 * 0.37).sin() * 0.2 + 0.05)
            .collect();
        let y = normalise(&x);
        let mean: f32 = y.iter().sum::<f32>() / y.len() as f32;
        let var: f32 = y.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / y.len() as f32;
        assert!(mean.abs() < 1e-4);
        assert!((var - 1.0).abs() < 1e-3);
    }

    #[test]
    fn log_softmax_rows_sum_to_one() {
        let lp = log_softmax_rows(&[1.0, 2.0, 3.0, 0.0, 0.0, 0.0], 2, 3);
        for row in lp.chunks(3) {
            let s: f32 = row.iter().map(|v| v.exp()).sum();
            assert!((s - 1.0).abs() < 1e-6);
        }
        assert!((lp[3] - (1.0f32 / 3.0).ln()).abs() < 1e-6);
    }

    #[test]
    fn vocab_parse() {
        let v = Vocab::parse(r#"{"blank_id": 0, "labels": {"1": "a", "0": "<pad>", "2": "b"}}"#)
            .unwrap();
        assert_eq!(v.labels, ["<pad>", "a", "b"]);
        assert!(Vocab::parse(r#"{"blank_id": 0, "labels": {"0": "x", "2": "b"}}"#).is_err());
    }

    #[test]
    fn int8_model_finds_fp32_vocab() {
        let mut c = ModelConfig::new("/m/A.int8.onnx");
        assert_eq!(c.resolve_vocab(), PathBuf::from("/m/A.onnx.vocab.json"));
        c.vocab_path = Some("/v.json".into());
        assert_eq!(c.resolve_vocab(), PathBuf::from("/v.json"));
    }
}
