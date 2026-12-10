//! Environment configuration.
//!
//! | Variable | Default | Meaning |
//! |---|---|---|
//! | `MODEL_PATH` | required | ONNX acoustic model (`A.onnx` fp32 or `A.int8.onnx`) |
//! | `MODEL_VERSION` | file name | Reported in `ScoringResult.model_version` |
//! | `MODEL_VOCAB_PATH` | `<MODEL_PATH>.vocab.json` (or the fp32 one for `.int8.onnx`) | Model vocabulary |
//! | `LEXICON_PATH` | required | CMUdict file |
//! | `MDD_MODEL_PATH` | `ml/mdd/model/mdd-gbdt-v3.json` if it exists (relative to the working directory, then to this source tree) | Trained classifier (`clearspeak_mdd::Classifier::load`). `baseline` selects the Phase 0 GOP threshold. If the file is not loadable the service logs a warning and uses the baseline |
//! | `SCORING_GRPC_ADDR` | `127.0.0.1:50051` | gRPC listen address |
//! | `SCORING_AUDIO_DIR` | unset | Root for `audio_key` lookups ([`crate::audio_source::FsAudioSource`]) |
//! | `S3_BUCKET_REFERENCE` | unset | With `S3_ENDPOINT`: bucket for `reference_audio_key` (only `ref/<accent>/<backend>/<content_id>.wav` keys) |
//! | `SCORING_REFERENCE_DIR` | unset | Without S3: local root for `reference_audio_key` lookups (same key check) |
//! | `INFERENCE_THREADS` | `4` | ONNX Runtime intra-op threads |
//! | `SCORING_SELF_TEST` | on | Start-up self-test: score the five golden clips and refuse to start unless the verdicts equal the committed ones for this model file and classifier (`tests/golden/expected.json`). `off` skips it (tests with fakes, experiments); `record` prints the entry for the configured pair instead of checking |
//! | `SCORING_QUALITY_GATE` | off | `on`: the recording-quality gate ([`crate::quality`]): on a noisy recording (estimated SNR under 15 dB), doubtful wrong/accented phones become `unjudged` and do not lower the scores; an unusable one gets the no-speech outcome. Reverberation is measured but not acted on |
//! | `PROSODY_MODEL_PATH` | the committed `ml/prosody/model/prosody-v1.json` (embedded) | Prosody model file; `off` turns prosody off (no stress, `ProsodyScore` or `ProsodyDetail`) |

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use clearspeak_domain::{PhoneLevel, ScoringResult};
use clearspeak_inference::{AcousticModel, ModelConfig, sha256_file};
use clearspeak_mdd::Classifier;
use clearspeak_speech::{audio, lexicon::Lexicon};
use serde::{Deserialize, Serialize};

use crate::prosody::ProsodyModel;
use crate::scorer::{ScoreInput, Scorer};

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
pub const DEFAULT_MDD_MODEL: &str = "ml/mdd/model/mdd-gbdt-v3.json";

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
        // Refuse a classifier trained on another acoustic model before loading anything big.
        if let Some(p) = &self.mdd_model {
            match check_classifier_source(p, &self.model.path)? {
                SourceCheck::Match => {
                    tracing::info!(classifier = %p.display(), "classifier feature_source matches the served model");
                }
                SourceCheck::NotDeclared => {
                    tracing::warn!(classifier = %p.display(), "classifier file does not declare feature_source (format before v3); cannot verify it was trained on the served model");
                }
                SourceCheck::Unreadable => {}
            }
        }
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
        let gate = crate::quality::enabled_from_env();
        if gate {
            tracing::info!(
                "SCORING_QUALITY_GATE=on: doubtful phones on noisy recordings become unjudged"
            );
        }
        let scorer = Scorer::new(Box::new(model), lexicon, classifier)?
            .with_prosody(prosody)
            .with_quality_gate(gate);
        let file = self
            .model
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match SelfTestMode::from_env() {
            SelfTestMode::Off => {
                tracing::warn!("SCORING_SELF_TEST=off: the golden-clip self-test is skipped")
            }
            SelfTestMode::Record => {
                let (key, entry) = record_golden(&scorer, &file)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&BTreeMap::from([(key, entry)]))?
                );
            }
            SelfTestMode::Check => {
                let report = self_test(&scorer, &file)?;
                tracing::info!(key = %report.key, clips = report.clips, "self-test passed");
            }
        }
        Ok(scorer)
    }
}

/// Outcome of comparing a classifier's `feature_source` with the served model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceCheck {
    /// Declared and equal to the served model file and hash.
    Match,
    /// The file declares no `feature_source` (format v2 or older).
    NotDeclared,
    /// The classifier file is missing or not JSON; `Classifier::load` reports that itself.
    Unreadable,
}

/// Check the classifier file's `feature_source` against the served model.
///
/// v3 classifiers declare `"feature_source": {"model": "A.int8.onnx", "sha256": "<hex>"}`
/// (`model_file` is accepted as the key too; optionally `"data_sha256"` for the external weights
/// file `<model>.data`). When a SHA-256 is declared it is authoritative: the served file must hash
/// to it, whatever the file is called (deployments mount the model under other names, such as
/// `model.onnx`). The file name is compared only when no hash is declared. On a mismatch this
/// returns an error and the service must not start. The hash is computed once per process and cached by path, size and mtime.
pub fn check_classifier_source(classifier: &Path, model: &Path) -> Result<SourceCheck> {
    let Ok(text) = std::fs::read_to_string(classifier) else {
        return Ok(SourceCheck::Unreadable);
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(SourceCheck::Unreadable);
    };
    let Some(src) = json.get("feature_source").filter(|v| !v.is_null()) else {
        return Ok(SourceCheck::NotDeclared);
    };
    let served_name = model
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let field = |k: &str| src.get(k).and_then(|v| v.as_str());
    let want_name = field("model_file")
        .or_else(|| field("model"))
        .or_else(|| src.as_str());
    let want_sha = field("sha256");
    anyhow::ensure!(
        want_name.is_some() || want_sha.is_some(),
        "{}: feature_source must name `model_file` and `sha256`",
        classifier.display()
    );
    if let (Some(name), None) = (want_name, want_sha) {
        anyhow::ensure!(
            name == served_name,
            "classifier {} was trained on features from model file {name}, but the service is configured with {served_name}; \
             serve the matching model or the matching classifier (MODEL_PATH / MDD_MODEL_PATH)",
            classifier.display()
        );
    }
    if let Some(want) = want_sha {
        let got = sha256_file(model).with_context(|| format!("hash {}", model.display()))?;
        anyhow::ensure!(
            got.eq_ignore_ascii_case(want),
            "classifier {} was trained on features from {} (sha256 {want}), but the served file {} has sha256 {got}; \
             serve the matching model or a classifier trained on this one (MODEL_PATH / MDD_MODEL_PATH)",
            classifier.display(),
            want_name.unwrap_or("an undeclared model file"),
            model.display()
        );
    }
    if let Some(want) = field("data_sha256") {
        let mut data = model.as_os_str().to_owned();
        data.push(".data");
        let data = PathBuf::from(data);
        let got = sha256_file(&data).with_context(|| format!("hash {}", data.display()))?;
        anyhow::ensure!(
            got.eq_ignore_ascii_case(want),
            "classifier {} expects external weights {} with sha256 {want}, found {got}",
            classifier.display(),
            data.display()
        );
    }
    Ok(SourceCheck::Match)
}

/// How `SCORING_SELF_TEST` is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfTestMode {
    /// Score the golden clips and refuse to start on any difference (default).
    Check,
    /// Skip.
    Off,
    /// Print the expected entry for the configured pair, do not check.
    Record,
}

impl SelfTestMode {
    /// Read `SCORING_SELF_TEST`.
    pub fn from_env() -> Self {
        match var("SCORING_SELF_TEST")
            .as_deref()
            .map(str::to_ascii_lowercase)
        {
            Some(v) if matches!(v.as_str(), "off" | "0" | "false" | "no") => Self::Off,
            Some(v) if v == "record" => Self::Record,
            _ => Self::Check,
        }
    }
}

const GOLDEN_JSON: &str = include_str!("../tests/golden/expected.json");

/// Golden clips: `(id, WAV bytes)`, committed under `tests/golden/clips/`.
const GOLDEN_CLIPS: [(&str, &[u8]); 5] = [
    (
        "000030145",
        include_bytes!("../tests/golden/clips/000030145.wav"),
    ),
    (
        "000240248",
        include_bytes!("../tests/golden/clips/000240248.wav"),
    ),
    (
        "069020075",
        include_bytes!("../tests/golden/clips/069020075.wav"),
    ),
    (
        "014040052",
        include_bytes!("../tests/golden/clips/014040052.wav"),
    ),
    (
        "014040088",
        include_bytes!("../tests/golden/clips/014040088.wav"),
    ),
];

/// What the committed file says about one clip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoldenClip {
    /// `native` (no phone may be flagged) or `errors`.
    pub kind: String,
    /// Sentence read.
    pub text: String,
    /// Flagged phones as `<word>.<phone>:<expected>:<verdict>`.
    pub flags: Vec<String>,
    /// Utterance score; the check allows [`SCORE_TOLERANCE`] either way.
    pub overall: u8,
}

/// Allowed difference in the utterance score between machines and builds.
pub const SCORE_TOLERANCE: u8 = 4;

/// Smallest Jaccard overlap between the observed and committed flagged phone positions (the error
/// type is ignored: deletion against substitution flips on borderline phones between machines).
/// The fp32 and INT8 models overlap by only about 0.6 on the heavily wrong clips, so a swap is caught.
pub const MIN_FLAG_OVERLAP: f64 = 0.8;

/// Entries keyed `<model file name>+<classifier version>`. The model file name, not
/// `MODEL_VERSION` (the dev `.env` sets `local` for every file), identifies the model.
pub type GoldenSet = BTreeMap<String, BTreeMap<String, GoldenClip>>;

/// What a passing self-test reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfTestReport {
    /// `<model file>+<classifier version>`.
    pub key: String,
    /// Clips checked.
    pub clips: usize,
}

/// The flagged phones of a result, in order.
pub fn flags_of(r: &ScoringResult) -> Vec<String> {
    let mut out = Vec::new();
    for (wi, w) in r.words.iter().enumerate() {
        for (pi, p) in w.phones.iter().enumerate() {
            let level = p
                .level
                .filter(|l| matches!(l, PhoneLevel::Accented | PhoneLevel::Wrong));
            if p.error.is_some() || level.is_some() {
                let err = p
                    .error
                    .map_or("-".to_owned(), |e| format!("{e:?}").to_lowercase());
                let lvl = level.map_or(String::new(), |l| format!("/{l:?}").to_lowercase());
                out.push(format!("{wi}.{pi}:{}:{err}{lvl}", p.expected.as_str()));
            }
        }
    }
    out
}

fn golden_text() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("000030145", "native", "BILLY LIVED IN NEW YORK"),
        ("000240248", "native", "LOVE IS A STRONG MAN IN THE MIDDLE"),
        ("069020075", "errors", "SHE MUST BE MADE TO STAY"),
        ("014040052", "errors", "JAYME LIKES MOUNTAIN BIKING"),
        ("014040088", "errors", "HERE IS PETER'S SOCKS"),
    ]
}

fn score_golden(
    scorer: &Scorer,
) -> Result<Vec<(&'static str, &'static str, &'static str, ScoringResult)>> {
    let mut out = Vec::new();
    for ((id, wav), (_, kind, text)) in GOLDEN_CLIPS.iter().zip(golden_text()) {
        let input = ScoreInput {
            attempt_id: Default::default(),
            samples: audio::decode_wav(wav).with_context(|| format!("decode golden clip {id}"))?,
            text: text.to_owned(),
            l1: Some("zh".into()),
            ..Default::default()
        };
        let r = scorer
            .score(&input)
            .map_err(|e| anyhow::anyhow!("golden clip {id}: {e}"))?;
        out.push((*id, kind, text, r));
    }
    Ok(out)
}

/// Observe the golden clips and return the `expected.json` entry for the configured pair.
pub fn record_golden(
    scorer: &Scorer,
    model_file: &str,
) -> Result<(String, BTreeMap<String, GoldenClip>)> {
    let key = format!("{model_file}+{}", scorer.classifier().version());
    let mut entry = BTreeMap::new();
    for (id, kind, text, r) in score_golden(scorer)? {
        entry.insert(
            id.to_owned(),
            GoldenClip {
                kind: kind.to_owned(),
                text: text.to_owned(),
                flags: flags_of(&r),
                overall: r.overall_0_100,
            },
        );
    }
    Ok((key, entry))
}

fn positions(flags: &[String]) -> std::collections::BTreeSet<&str> {
    flags
        .iter()
        .map(|f| {
            let mut it = f.splitn(3, ':');
            let (a, b) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
            &f[..a.len() + 1 + b.len()]
        })
        .collect()
}

/// Jaccard overlap of the flagged positions (1.0 when both are empty).
pub fn flag_overlap(a: &[String], b: &[String]) -> f64 {
    let (a, b) = (positions(a), positions(b));
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    a.intersection(&b).count() as f64 / a.union(&b).count() as f64
}

/// Compare the observed entry with the committed one. Returns every difference.
pub fn diff_golden(
    expected: &BTreeMap<String, GoldenClip>,
    observed: &BTreeMap<String, GoldenClip>,
) -> Vec<String> {
    let mut d = Vec::new();
    for (id, want) in expected {
        let Some(got) = observed.get(id) else {
            d.push(format!("{id}: not scored"));
            continue;
        };
        if flag_overlap(&got.flags, &want.flags) < MIN_FLAG_OVERLAP {
            d.push(format!(
                "{id} ({}): flagged phones {:?}, expected {:?}",
                want.text, got.flags, want.flags
            ));
        }
        if got.overall.abs_diff(want.overall) > SCORE_TOLERANCE {
            d.push(format!(
                "{id} ({}): overall {}, expected {}",
                want.text, got.overall, want.overall
            ));
        }
    }
    d
}

/// Score the golden clips and compare them with the committed verdicts for this model file and
/// classifier. An error means the service must not start: the served pair is not one we evaluated,
/// or its verdicts changed.
pub fn self_test(scorer: &Scorer, model_file: &str) -> Result<SelfTestReport> {
    let golden: GoldenSet =
        serde_json::from_str(GOLDEN_JSON).context("parse tests/golden/expected.json")?;
    let (key, observed) = record_golden(scorer, model_file)?;
    let Some(expected) = golden.get(&key) else {
        let known: Vec<&String> = golden.keys().collect();
        anyhow::bail!(
            "self-test: no committed golden verdicts for {key}. This model and classifier pair was not evaluated \
             (known: {known:?}). Evaluate it, record its verdicts (SCORING_SELF_TEST=record) and commit them, \
             or set SCORING_SELF_TEST=off for an experiment"
        );
    };
    let diffs = diff_golden(expected, &observed);
    anyhow::ensure!(
        diffs.is_empty(),
        "self-test failed for {key}: {}. The served stack does not reproduce the evaluated verdicts",
        diffs.join("; ")
    );
    Ok(SelfTestReport {
        key,
        clips: expected.len(),
    })
}
