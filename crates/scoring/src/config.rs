//! Environment configuration.
//!
//! | Variable | Default | Meaning |
//! |---|---|---|
//! | `MODEL_PATH` | required | ONNX acoustic model (`A.onnx` fp32 or `A.int8.onnx`) |
//! | `MODEL_VERSION` | file name | Reported in `ScoringResult.model_version` |
//! | `MODEL_VOCAB_PATH` | `<MODEL_PATH>.vocab.json` (or the fp32 one for `.int8.onnx`) | Model vocabulary |
//! | `LEXICON_PATH` | required | CMUdict file |
//! | `MDD_MODEL_PATH` | `ml/mdd/model/mdd-gbdt-v2.json` if it exists (relative to the working directory, then to this source tree) | Trained classifier (`clearspeak_mdd::Classifier::load`). `baseline` selects the Phase 0 GOP threshold. If the file is not loadable the service logs a warning and uses the baseline |
//! | `SCORING_GRPC_ADDR` | `127.0.0.1:50051` | gRPC listen address |
//! | `SCORING_AUDIO_DIR` | unset | Root for `audio_key` lookups ([`crate::audio_source::FsAudioSource`]) |
//! | `S3_BUCKET_REFERENCE` | unset | With `S3_ENDPOINT`: bucket for `reference_audio_key` (only `ref/<accent>/<backend>/<content_id>.wav` keys) |
//! | `SCORING_REFERENCE_DIR` | unset | Without S3: local root for `reference_audio_key` lookups (same key check) |
//! | `INFERENCE_THREADS` | `4` | ONNX Runtime intra-op threads |
//! | `PROSODY_MODEL_PATH` | the committed `ml/prosody/model/prosody-v1.json` (embedded) | Prosody model file; `off` turns prosody off (no stress, `ProsodyScore` or `ProsodyDetail`) |

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use clearspeak_inference::{AcousticModel, ModelConfig};
use clearspeak_mdd::Classifier;
use clearspeak_speech::lexicon::Lexicon;

use crate::prosody::ProsodyModel;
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
    /// `PROSODY_MODEL_PATH`: unset = the committed model, `off` = no prosody,
    /// else a model JSON (`ml/prosody/model/prosody-v1.json` format).
    pub prosody: ProsodyChoice,
}

/// Which prosody model the scorer uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProsodyChoice {
    /// The model embedded at build time.
    Builtin,
    /// Prosody off.
    Off,
    /// A model file.
    File(PathBuf),
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Repo-relative path of the committed classifier.
pub const DEFAULT_MDD_MODEL: &str = "ml/mdd/model/mdd-gbdt-v2.json";

/// The committed classifier, looked up relative to the working directory and
/// then to this crate's source tree. `None` if neither exists.
pub fn default_mdd_model() -> Option<PathBuf> {
    let cwd = PathBuf::from(DEFAULT_MDD_MODEL);
    if cwd.is_file() {
        return Some(cwd);
    }
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(DEFAULT_MDD_MODEL);
    src.is_file().then_some(src)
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
            mdd_model: match var("MDD_MODEL_PATH") {
                Some(v) if v == "baseline" => None,
                Some(v) => Some(PathBuf::from(v)),
                None => default_mdd_model(),
            },
            grpc_addr: var("SCORING_GRPC_ADDR")
                .unwrap_or_else(|| DEFAULT_GRPC_ADDR.into())
                .parse()
                .context("SCORING_GRPC_ADDR must be host:port")?,
            audio_dir: var("SCORING_AUDIO_DIR").map(PathBuf::from),
            prosody: match var("PROSODY_MODEL_PATH") {
                None => ProsodyChoice::Builtin,
                Some(v) if v == "off" => ProsodyChoice::Off,
                Some(v) => ProsodyChoice::File(v.into()),
            },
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
                Ok(c) => {
                    tracing::info!(path = %p.display(), version = %c.version(), "MDD classifier loaded");
                    c
                }
                Err(e) => {
                    tracing::warn!(error = %e, "MDD_MODEL_PATH not loadable; using the GOP threshold baseline");
                    Classifier::threshold_baseline()
                }
            },
        };
        let model = AcousticModel::load(&self.model)?;
        let warm = model.warm_up(2)?;
        tracing::info!(ms = warm.as_millis() as u64, "model warmed up (2 s clip)");
        let prosody = match &self.prosody {
            ProsodyChoice::Builtin => Some(ProsodyModel::builtin()),
            ProsodyChoice::Off => None,
            ProsodyChoice::File(p) => Some(ProsodyModel::load(p)?),
        };
        tracing::info!(prosody = ?prosody.as_ref().map(|m| m.version.as_str()), "prosody model");
        Ok(Scorer::new(Box::new(model), lexicon, classifier)?.with_prosody(prosody))
    }
}
