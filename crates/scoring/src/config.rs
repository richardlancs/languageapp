//! Environment configuration.
//!
//! | Variable | Default | Meaning |
//! |---|---|---|
//! | `MODEL_PATH` | required | ONNX acoustic model (`A.onnx` fp32 or `A.int8.onnx`) |
//! | `MODEL_VERSION` | file name | Reported in `ScoringResult.model_version` |
//! | `MODEL_VOCAB_PATH` | `<MODEL_PATH>.vocab.json` (or the fp32 one for `.int8.onnx`) | Model vocabulary |
//! | `LEXICON_PATH` | required | CMUdict file |
//! | `MDD_MODEL_PATH` | unset | Trained classifier; falls back to the GOP threshold baseline if unset or not loadable |
//! | `SCORING_GRPC_ADDR` | `127.0.0.1:50051` | gRPC listen address |
//! | `SCORING_AUDIO_DIR` | unset | Root for `audio_key` lookups ([`crate::audio_source::FsAudioSource`]) |
//! | `INFERENCE_THREADS` | `4` | ONNX Runtime intra-op threads |

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use clearspeak_inference::{AcousticModel, ModelConfig};
use clearspeak_mdd::Classifier;
use clearspeak_speech::lexicon::Lexicon;

use crate::scorer::Scorer;

/// Default gRPC listen address.
pub const DEFAULT_GRPC_ADDR: &str = "127.0.0.1:50051";

/// Service configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Acoustic model settings.
    pub model: ModelConfig,
    /// CMUdict path.
    pub lexicon: PathBuf,
    /// Optional trained classifier.
    pub mdd_model: Option<PathBuf>,
    /// gRPC address.
    pub grpc_addr: SocketAddr,
    /// Directory for `audio_key` lookups.
    pub audio_dir: Option<PathBuf>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

impl Config {
    /// Read the configuration from the environment.
    pub fn from_env() -> Result<Self> {
        let path = var("MODEL_PATH").context("MODEL_PATH is not set")?;
        let mut model = ModelConfig::new(path);
        model.version = var("MODEL_VERSION");
        model.vocab_path = var("MODEL_VOCAB_PATH").map(PathBuf::from);
        if let Some(t) = var("INFERENCE_THREADS") {
            model.intra_threads = t.parse().context("INFERENCE_THREADS must be a number")?;
        }
        Ok(Self {
            model,
            lexicon: var("LEXICON_PATH")
                .context("LEXICON_PATH is not set")?
                .into(),
            mdd_model: var("MDD_MODEL_PATH").map(PathBuf::from),
            grpc_addr: var("SCORING_GRPC_ADDR")
                .unwrap_or_else(|| DEFAULT_GRPC_ADDR.into())
                .parse()
                .context("SCORING_GRPC_ADDR must be host:port")?,
            audio_dir: var("SCORING_AUDIO_DIR").map(PathBuf::from),
        })
    }

    /// Load the model, lexicon and classifier, and warm the model up.
    pub fn build_scorer(&self) -> Result<Scorer> {
        let t = Instant::now();
        let lexicon = Lexicon::load_cmudict(&self.lexicon)?;
        tracing::info!(
            words = lexicon.len(),
            ms = t.elapsed().as_millis() as u64,
            "lexicon loaded"
        );
        let classifier = match &self.mdd_model {
            None => Classifier::threshold_baseline(),
            Some(p) => match Classifier::load(p) {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(error = %e, "MDD_MODEL_PATH not loadable; using the GOP threshold baseline");
                    Classifier::threshold_baseline()
                }
            },
        };
        let model = AcousticModel::load(&self.model)?;
        let warm = model.warm_up(2)?;
        tracing::info!(ms = warm.as_millis() as u64, "model warmed up (2 s clip)");
        Ok(Scorer::new(Box::new(model), lexicon, classifier)?)
    }
}
