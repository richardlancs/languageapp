//! On-device core for the Clearspeak iOS and Android apps (Phase 4 interface 5).
//!
//! Exposed through UniFFI (proc-macro style); generated Swift and Kotlin
//! sources live in `crates/mobile-core/bindings/`. One [`MobileCore`] per app:
//!
//! * [`MobileCore::load_pack`]: parse a drill-pack manifest (interface 1) and
//!   check its cached reference audio.
//! * [`MobileCore::score_offline`]: first-pass phone scoring of a 16 kHz PCM16
//!   recording with the [`LocalModel`] (`first_pass: true`, its own
//!   `client_attempt_id` for `POST /v1/attempts/batch`, interface 2).
//! * [`MobileCore::feedback`]: the server's rule-based feedback composer.
//! * [`MobileCore::next_offline_item`]: the server's exercise selector over
//!   the pack, with an offline session kept in the core.
//! * [`MobileCore::apply_server_result`]: replace the local verdicts with the
//!   server re-score once it arrives.
//!
//! It reuses `clearspeak-speech`, `-mdd`, `-strict`, `-engine`, `-audio` and `-domain`,
//! none of which pull in server-only dependencies. See `docs/mobile-core.md`.

#![forbid(unsafe_code)]

mod model;
mod pack;
mod score;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use clearspeak_domain::{
    AudioQuality, LearnerState, PhoneError, PhoneScore, Phoneme, ScoringResult, SessionKind,
    SessionPlan, TipSeverity as DomainSeverity, WordScore,
};
use clearspeak_engine::skills::SkillTable;
use clearspeak_engine::{EngineConfig, FeedbackComposer, selector};
use clearspeak_mdd::Classifier;
use clearspeak_speech::lexicon::{Lexicon, parse_phones};
use time::OffsetDateTime;
use uuid::Uuid;

#[cfg(feature = "onnx")]
pub use model::OnnxModel;
pub use model::{FakeModel, LocalModel, ModelVocab, Posteriors};
pub use pack::PackInfo;
pub use score::ExpectedPhones;

uniffi::setup_scaffolding!();

/// Errors returned across the FFI.
#[derive(Debug, Clone, PartialEq, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    /// Bad configuration or content directory.
    #[error("config: {reason}")]
    Config {
        /// What was wrong.
        reason: String,
    },
    /// The manifest is malformed, or no pack is loaded.
    #[error("pack: {reason}")]
    Pack {
        /// What was wrong.
        reason: String,
    },
    /// The item is unknown or cannot be scored (no phones for a word, bad phones).
    #[error("item: {reason}")]
    Item {
        /// What was wrong.
        reason: String,
    },
    /// The recording was rejected, with the server's error code (`audio_too_short`, ...).
    #[error("{code}: {reason}")]
    Audio {
        /// API error code, as the server would return it.
        code: String,
        /// Details.
        reason: String,
    },
    /// The acoustic model failed.
    #[error("model: {reason}")]
    Model {
        /// What was wrong.
        reason: String,
    },
    /// A JSON argument did not parse.
    #[error("json: {reason}")]
    Json {
        /// What was wrong.
        reason: String,
    },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for CoreError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        CoreError::Model { reason: e.reason }
    }
}

fn json_err(e: impl std::fmt::Display) -> CoreError {
    CoreError::Json {
        reason: e.to_string(),
    }
}

/// How to build a [`MobileCore`].
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MobileCoreConfig {
    /// Bundled content directory (`skills.yaml`, `phonemes.json`,
    /// `l1_profiles/`, `feedback/`), a copy of the repo's `content/`.
    pub content_dir: String,
    /// ONNX acoustic model for [`MobileCore::new`] (host `onnx` feature).
    pub model_path: Option<String>,
    /// Model vocabulary JSON (default: next to the model).
    pub model_vocab_path: Option<String>,
    /// Model version reported in results (default: the file name).
    pub model_version: Option<String>,
    /// Trained MDD classifier JSON (`ml/mdd/model/mdd-gbdt-v2.json`); `None`
    /// uses the GOP threshold baseline.
    pub mdd_model_path: Option<String>,
    /// Lexicon for item words without phones: CMUdict text, or the bank's
    /// `lexicon_subset.json`. `None`: only items with phones can be scored.
    pub lexicon_path: Option<String>,
    /// Learner L1 code (`zh`, `ja`, ...), for the classifier priors and selector.
    pub l1: Option<String>,
    /// Target accent, `us` or `uk`.
    pub accent: String,
    /// Inference threads (ONNX path).
    pub threads: u32,
}

/// Per-phone verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Verdict {
    /// Pronounced as expected.
    Correct,
    /// Another phone was produced.
    Substitution,
    /// The phone was left out.
    Deletion,
    /// An extra phone was added.
    Insertion,
    /// Neither the expected phone nor a clear substitute.
    Distortion,
}

impl Verdict {
    fn from_error(e: Option<PhoneError>) -> Self {
        match e {
            None => Self::Correct,
            Some(PhoneError::Substitution) => Self::Substitution,
            Some(PhoneError::Deletion) => Self::Deletion,
            Some(PhoneError::Insertion) => Self::Insertion,
            Some(PhoneError::Distortion) => Self::Distortion,
        }
    }
    fn to_error(self) -> Option<PhoneError> {
        match self {
            Self::Correct => None,
            Self::Substitution => Some(PhoneError::Substitution),
            Self::Deletion => Some(PhoneError::Deletion),
            Self::Insertion => Some(PhoneError::Insertion),
            Self::Distortion => Some(PhoneError::Distortion),
        }
    }
}

/// One scored phone.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneResult {
    /// Index of the word in [`LocalResult::words`].
    pub word_index: u32,
    /// Expected ARPAbet phone (`TH`).
    pub expected: String,
    /// Phone heard instead, if any.
    pub recognized: Option<String>,
    /// The verdict.
    pub verdict: Verdict,
    /// Verdict confidence, 0 to 1 (the UI hides error tips below 0.5).
    pub confidence: f32,
    /// Phone score 0-100.
    pub score_0_100: u8,
    /// Goodness of pronunciation (log-posterior ratio).
    pub gop: f32,
    /// Span start, ms.
    pub start_ms: u32,
    /// Span end, ms.
    pub end_ms: u32,
}

/// One scored word.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WordResult {
    /// The word as written.
    pub text: String,
    /// Mean of its phone scores.
    pub score_0_100: u8,
    /// Start, ms.
    pub start_ms: u32,
    /// End, ms.
    pub end_ms: u32,
}

/// Result of one scored attempt (first-pass on device, or the server's after
/// [`MobileCore::apply_server_result`]).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LocalResult {
    /// Client attempt UUID (interface 2 `client_attempt_id`).
    pub client_attempt_id: String,
    /// Item UUID.
    pub item_id: String,
    /// When it was recorded (RFC 3339).
    pub recorded_at: String,
    /// Acoustic model and classifier versions.
    pub model_version: String,
    /// True for the on-device verdicts; false once replaced by the server's.
    pub first_pass: bool,
    /// Overall score 0-100 (mean of phone scores).
    pub overall_0_100: u8,
    /// The audio was too short to score (no words, overall 0).
    pub too_short: bool,
    /// Estimated SNR, dB.
    pub snr_db: f32,
    /// Clipping detected.
    pub clipped: bool,
    /// Words in order.
    pub words: Vec<WordResult>,
    /// Phones in order, with verdicts and confidence.
    pub phones: Vec<PhoneResult>,
}

/// Feedback tip severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TipSeverity {
    /// Positive or neutral note.
    Info,
    /// Small error.
    Minor,
    /// Error that hurts intelligibility.
    Major,
}

/// One learner-facing tip (same rules and text as the server).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FeedbackTip {
    /// Skill id (`phone:TH`, `contrast:L-R`).
    pub skill_id: String,
    /// Word the tip is about.
    pub word_index: Option<u32>,
    /// Phone within that word.
    pub phone_index: Option<u32>,
    /// Severity.
    pub severity: TipSeverity,
    /// Text in the UI language.
    pub message: String,
}

/// Input of [`MobileCore::next_offline_item`].
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OfflineState {
    /// The learner state JSON (`LearnerState`, as last synced); `None` starts
    /// from the L1 priors.
    pub learner_state_json: Option<String>,
    /// A saved `SessionPlan` JSON to resume (from [`ItemChoice::session_json`]
    /// after an app restart); `None` continues the core's current session.
    pub session_json: Option<String>,
    /// UI language for the "why this" text.
    pub ui_lang: String,
    /// Current time, Unix milliseconds.
    pub now_unix_ms: i64,
}

/// The next offline item.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ItemChoice {
    /// Item UUID.
    pub item_id: String,
    /// Content id (`mp-th-s-0001`).
    pub content_id: String,
    /// Item text to read.
    pub text: String,
    /// Item kind (`word`, `minimal_pair`, ...).
    pub kind: String,
    /// Target skill.
    pub skill_id: String,
    /// Why it was chosen (`focus`, `review`, `progression`, `retry`, `explore`).
    pub reason: String,
    /// Learner-facing explanation.
    pub why: String,
    /// Predicted success.
    pub expected_success: f32,
    /// Cached reference recording for the configured accent, if valid.
    pub reference_audio_path: Option<String>,
    /// The offline session after this pick (save it to resume later).
    pub session_json: String,
}

/// Output of [`MobileCore::apply_server_result`].
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AppliedResult {
    /// The server attempt id.
    pub attempt_id: String,
    /// The matching offline attempt, when known.
    pub client_attempt_id: Option<String>,
    /// True when a stored first-pass result was replaced (and dropped).
    pub replaced: bool,
    /// Phones whose verdict differs between device and server (0 if not compared).
    pub changed_verdicts: u32,
    /// The server's result (`first_pass: false`); `None` until the attempt is scored.
    pub result: Option<LocalResult>,
}

struct Stored {
    item_id: Uuid,
    result: ScoringResult,
}

#[derive(Default)]
struct State {
    pack: Option<pack::Pack>,
    session: Option<SessionPlan>,
    local: HashMap<Uuid, Stored>,
    server_to_client: HashMap<Uuid, Uuid>,
}

/// The on-device core. Thread-safe; share one instance.
#[derive(uniffi::Object)]
pub struct MobileCore {
    config: MobileCoreConfig,
    scorer: score::OfflineScorer,
    lexicon: Lexicon,
    composer: FeedbackComposer,
    skills: SkillTable,
    engine: EngineConfig,
    state: Mutex<State>,
}

impl std::fmt::Debug for MobileCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MobileCore")
            .field("model_version", &self.scorer.model_version)
            .field("lexicon_words", &self.lexicon.len())
            .finish()
    }
}

fn load_lexicon(path: &str) -> Result<Lexicon, CoreError> {
    let cfg = |reason: String| CoreError::Config { reason };
    let text = std::fs::read_to_string(path).map_err(|e| cfg(format!("lexicon {path}: {e}")))?;
    if !path.ends_with(".json") {
        return Lexicon::parse_cmudict(&text).map_err(|e| cfg(format!("lexicon {path}: {e}")));
    }
    // `content/bank/lexicon_subset.json`: {"word": {"us": "P H", "uk": "P H"}}.
    let map: HashMap<String, serde_json::Value> =
        serde_json::from_str(&text).map_err(|e| cfg(format!("lexicon {path}: {e}")))?;
    let mut lex = Lexicon::default();
    for (word, v) in map {
        for key in ["us", "uk"] {
            if let Some(p) = v[key].as_str()
                && let Ok(phones) = parse_phones(p)
            {
                lex.insert(&word, phones);
            }
        }
    }
    Ok(lex)
}

fn now_from_ms(ms: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .unwrap_or_else(|_| OffsetDateTime::now_utc())
}

fn rfc3339(t: OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn snake(v: impl serde::Serialize) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

fn parse_uuid(s: &str, what: &str) -> Result<Uuid, CoreError> {
    Uuid::parse_str(s).map_err(|e| CoreError::Json {
        reason: format!("{what} {s:?}: {e}"),
    })
}

/// Convert a domain result to the FFI record.
fn to_local(
    r: &ScoringResult,
    client_attempt_id: Uuid,
    item_id: Uuid,
    recorded_at: &str,
    first_pass: bool,
) -> LocalResult {
    let mut phones = Vec::new();
    for (wi, w) in r.words.iter().enumerate() {
        for p in &w.phones {
            phones.push(PhoneResult {
                word_index: wi as u32,
                expected: p.expected.to_string(),
                recognized: p.recognized.map(|r| r.to_string()),
                verdict: Verdict::from_error(p.error),
                confidence: p.confidence,
                score_0_100: p.score_0_100,
                gop: p.gop,
                start_ms: p.start_ms,
                end_ms: p.end_ms,
            });
        }
    }
    LocalResult {
        client_attempt_id: client_attempt_id.to_string(),
        item_id: item_id.to_string(),
        recorded_at: recorded_at.to_owned(),
        model_version: r.model_version.clone(),
        first_pass,
        overall_0_100: r.overall_0_100,
        too_short: r.audio_quality.too_short,
        snr_db: r.audio_quality.snr_db,
        clipped: r.audio_quality.clipped,
        words: r
            .words
            .iter()
            .map(|w| WordResult {
                text: w.text.clone(),
                score_0_100: w.score_0_100,
                start_ms: w.start_ms,
                end_ms: w.end_ms,
            })
            .collect(),
        phones,
    }
}

/// Rebuild the domain result from the FFI record (prosody is not carried).
fn from_local(l: &LocalResult) -> Result<ScoringResult, CoreError> {
    let phone = |s: &str| -> Result<Phoneme, CoreError> {
        s.parse().map_err(|e| CoreError::Json {
            reason: format!("phone {s:?}: {e}"),
        })
    };
    let mut words: Vec<WordScore> = l
        .words
        .iter()
        .map(|w| WordScore {
            text: w.text.clone(),
            start_ms: w.start_ms,
            end_ms: w.end_ms,
            score_0_100: w.score_0_100,
            stress: None,
            phones: Vec::new(),
        })
        .collect();
    for p in &l.phones {
        let w = words
            .get_mut(p.word_index as usize)
            .ok_or_else(|| CoreError::Json {
                reason: format!("word_index {} out of range", p.word_index),
            })?;
        w.phones.push(PhoneScore {
            expected: phone(&p.expected)?,
            recognized: p.recognized.as_deref().map(phone).transpose()?,
            start_ms: p.start_ms,
            end_ms: p.end_ms,
            gop: p.gop,
            score_0_100: p.score_0_100,
            error: p.verdict.to_error(),
            confidence: p.confidence,
            level: None,
            p_accented: None,
            p_wrong: None,
        });
    }
    Ok(ScoringResult {
        attempt_id: Uuid::parse_str(&l.client_attempt_id).unwrap_or_default(),
        model_version: l.model_version.clone(),
        audio_quality: AudioQuality {
            snr_db: l.snr_db,
            clipped: l.clipped,
            too_short: l.too_short,
        },
        words,
        prosody: None,
        overall_0_100: l.overall_0_100,
        utterance_check: None,
        strictness: None,
    })
}

/// Wrap 16 kHz mono PCM16 bytes in a WAV header without re-quantising, so
/// the device validates exactly the samples the server will receive.
fn pcm16_wav(pcm: &[u8]) -> Result<Vec<u8>, CoreError> {
    let bad = |reason: String| CoreError::Audio {
        code: "audio_undecodable".into(),
        reason,
    };
    if !pcm.len().is_multiple_of(2) {
        return Err(bad("pcm16 payload has an odd number of bytes".into()));
    }
    let len = u32::try_from(pcm.len())
        .ok()
        .filter(|n| *n <= u32::MAX - 36)
        .ok_or_else(|| bad("pcm16 payload too large".into()))?;
    let rate = clearspeak_audio::TARGET_RATE;
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes()); // block align
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&len.to_le_bytes());
    w.extend_from_slice(pcm);
    Ok(w)
}

fn verdict_changes(a: &ScoringResult, b: &ScoringResult) -> u32 {
    let flat = |r: &ScoringResult| -> Vec<(Phoneme, Option<PhoneError>)> {
        r.words
            .iter()
            .flat_map(|w| w.phones.iter().map(|p| (p.expected, p.error)))
            .collect()
    };
    let (x, y) = (flat(a), flat(b));
    let diff = x.iter().zip(&y).filter(|(p, q)| p != q).count();
    (diff + x.len().abs_diff(y.len())) as u32
}

impl MobileCore {
    /// Build a core around any [`LocalModel`] (Rust callers).
    pub fn build(
        config: MobileCoreConfig,
        model: Arc<dyn LocalModel>,
    ) -> Result<Arc<Self>, CoreError> {
        let cfg = |reason: String| CoreError::Config { reason };
        let content = PathBuf::from(&config.content_dir);
        let composer = FeedbackComposer::load(&content).map_err(|e| cfg(e.to_string()))?;
        let skills = SkillTable::load(&content).map_err(|e| cfg(e.to_string()))?;
        let classifier = match &config.mdd_model_path {
            None => Classifier::threshold_baseline(),
            Some(p) => Classifier::load(Path::new(p)).map_err(|e| cfg(format!("{p}: {e}")))?,
        };
        let lexicon = match &config.lexicon_path {
            Some(p) => load_lexicon(p)?,
            None => Lexicon::default(),
        };
        let scorer = score::OfflineScorer::new(model, classifier)?;
        Ok(Arc::new(Self {
            config,
            scorer,
            lexicon,
            composer,
            skills,
            engine: EngineConfig::default(),
            state: Mutex::new(State::default()),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn l1(&self) -> Option<&str> {
        self.config.l1.as_deref().filter(|s| !s.is_empty())
    }
}

#[uniffi::export]
impl MobileCore {
    /// Build a core with the ONNX model at `config.model_path` (host builds
    /// with the `onnx` feature). Phone builds use [`MobileCore::with_model`].
    #[uniffi::constructor]
    pub fn new(config: MobileCoreConfig) -> Result<Arc<Self>, CoreError> {
        #[cfg(feature = "onnx")]
        {
            let path = config.model_path.clone().ok_or_else(|| CoreError::Config {
                reason: "model_path is required (or use with_model)".into(),
            })?;
            let model = OnnxModel::load(
                &path,
                config.model_vocab_path.as_deref(),
                config.model_version.as_deref(),
                config.threads,
            )?;
            Self::build(config, Arc::new(model))
        }
        #[cfg(not(feature = "onnx"))]
        {
            let _ = config;
            Err(CoreError::Config {
                reason: "built without the onnx feature; use with_model".into(),
            })
        }
    }

    /// Build a core around a [`LocalModel`] implemented by the app (Core ML,
    /// NNAPI, ONNX Runtime Mobile) or a fake.
    #[uniffi::constructor]
    pub fn with_model(
        config: MobileCoreConfig,
        model: Arc<dyn LocalModel>,
    ) -> Result<Arc<Self>, CoreError> {
        Self::build(config, model)
    }

    /// `ScoringResult.model_version` of first-pass results.
    pub fn model_version(&self) -> String {
        self.scorer.model_version.clone()
    }

    /// Load a drill-pack manifest (interface 1) whose reference audio is
    /// cached under `dir` as `<sha256>` files. Replaces the previous pack and
    /// ends the offline session when the pack id or version changes.
    pub fn load_pack(&self, manifest_json: String, dir: String) -> Result<PackInfo, CoreError> {
        let (p, info) = pack::load(&manifest_json, Path::new(&dir), &self.config.accent)?;
        let mut st = self.lock();
        let changed = st
            .pack
            .as_ref()
            .is_none_or(|old| old.id != p.id || old.version != p.version);
        if changed {
            st.session = None;
        }
        st.pack = Some(p);
        Ok(info)
    }

    /// Score a recording of `item_id` on the device: 16 kHz mono
    /// little-endian PCM16 bytes. Applies the server's audio validation
    /// (`audio_too_short`, `audio_clipped`, ... as [`CoreError::Audio`]),
    /// stores the result for [`MobileCore::apply_server_result`] and records
    /// it in the offline session.
    pub fn score_offline(
        &self,
        item_id: String,
        pcm16_16k: Vec<u8>,
    ) -> Result<LocalResult, CoreError> {
        let id = parse_uuid(&item_id, "item_id")?;
        let (text, expected) = {
            let st = self.lock();
            let p = st.pack.as_ref().ok_or_else(|| CoreError::Pack {
                reason: "no pack loaded".into(),
            })?;
            let item = p.bank.get(id).ok_or_else(|| CoreError::Item {
                reason: format!("{id} is not in the pack"),
            })?;
            (
                item.text.clone(),
                p.expected.get(&id).cloned().unwrap_or_default(),
            )
        };
        let words = score::plan(&self.lexicon, &text, &expected)?;
        let texts: Vec<String> = {
            let t = clearspeak_speech::text::tokenize(&text);
            if t.is_empty() {
                expected.iter().map(|e| e.text.clone()).collect()
            } else {
                t.into_iter().map(|w| w.text).collect()
            }
        };
        let wav = pcm16_wav(&pcm16_16k)?;
        let norm =
            clearspeak_audio::normalise(&wav, "audio/wav", &clearspeak_audio::Limits::default())
                .map_err(|e| CoreError::Audio {
                    code: e.code().into(),
                    reason: e.to_string(),
                })?;
        let client_id = Uuid::new_v4();
        let recorded_at = rfc3339(OffsetDateTime::now_utc());
        let result = self
            .scorer
            .score(client_id, &norm.samples, &words, &texts, self.l1())?;
        let local = to_local(&result, client_id, id, &recorded_at, true);
        let mut st = self.lock();
        if let Some(s) = st.session.as_mut() {
            selector::record_result(s, id, client_id, result.overall_0_100);
        }
        st.local.insert(
            client_id,
            Stored {
                item_id: id,
                result,
            },
        );
        Ok(local)
    }

    /// The interface-2 batch entry for an offline attempt:
    /// `{client_attempt_id, item_id, recorded_at, local_result}` where
    /// `local_result` is the first-pass `ScoringResult` JSON.
    pub fn batch_entry_json(&self, result: LocalResult) -> Result<String, CoreError> {
        let r = from_local(&result)?;
        serde_json::to_string(&serde_json::json!({
            "client_attempt_id": result.client_attempt_id,
            "item_id": result.item_id,
            "recorded_at": result.recorded_at,
            "local_result": r,
        }))
        .map_err(json_err)
    }

    /// Learn the server ids from a `POST /v1/attempts/batch` response
    /// (`[{client_attempt_id, attempt_id, status}]`), so later
    /// [`MobileCore::apply_server_result`] calls find their local attempt.
    /// Returns how many entries were linked.
    pub fn record_batch_response(&self, response_json: String) -> Result<u32, CoreError> {
        let v: serde_json::Value = serde_json::from_str(&response_json).map_err(json_err)?;
        let rows = v
            .as_array()
            .or_else(|| v["results"].as_array())
            .ok_or_else(|| json_err("expected an array of {client_attempt_id, attempt_id}"))?;
        let mut st = self.lock();
        let mut n = 0;
        for r in rows {
            if let (Some(c), Some(a)) = (r["client_attempt_id"].as_str(), r["attempt_id"].as_str())
            {
                let c = parse_uuid(c, "client_attempt_id")?;
                let a = parse_uuid(a, "attempt_id")?;
                st.server_to_client.insert(a, c);
                n += 1;
            }
        }
        Ok(n)
    }

    /// Feedback tips for a result, from the server's composer and templates.
    /// `l1` defaults to the configured L1.
    pub fn feedback(
        &self,
        local_result: LocalResult,
        l1: Option<String>,
        ui_lang: String,
    ) -> Result<Vec<FeedbackTip>, CoreError> {
        let r = from_local(&local_result)?;
        let l1 = l1.as_deref().filter(|s| !s.is_empty()).or(self.l1());
        Ok(self
            .composer
            .compose(&r, l1, &ui_lang)
            .into_iter()
            .map(|t| FeedbackTip {
                skill_id: t.skill_id.to_string(),
                word_index: t.word_index,
                phone_index: t.phone_index,
                severity: match t.severity {
                    DomainSeverity::Info => TipSeverity::Info,
                    DomainSeverity::Minor => TipSeverity::Minor,
                    DomainSeverity::Major => TipSeverity::Major,
                },
                message: t.message,
            })
            .collect())
    }

    /// Pick the next pack item with the server's selector. Plans an offline
    /// practice session on first use (or after the previous one finished)
    /// and records the pick. `None` when the session is over or the pack has
    /// nothing left; the next call starts a new session.
    pub fn next_offline_item(&self, state: OfflineState) -> Result<Option<ItemChoice>, CoreError> {
        let now = now_from_ms(state.now_unix_ms);
        let learner: LearnerState = match &state.learner_state_json {
            Some(j) => serde_json::from_str(j).map_err(json_err)?,
            None => LearnerState::new(Uuid::nil(), self.config.l1.clone(), None, now),
        };
        let mut st = self.lock();
        if let Some(j) = &state.session_json {
            st.session = Some(serde_json::from_str(j).map_err(json_err)?);
        }
        let State { pack, session, .. } = &mut *st;
        let p = pack.as_ref().ok_or_else(|| CoreError::Pack {
            reason: "no pack loaded".into(),
        })?;
        if session
            .as_ref()
            .is_some_and(|s| selector::is_finished(s, now))
        {
            *session = None;
            return Ok(None);
        }
        let s = session.get_or_insert_with(|| {
            selector::plan_session(
                &learner,
                SessionKind::Practice,
                Uuid::new_v4(),
                now,
                &self.skills,
                &self.engine,
            )
        });
        let Some(choice) = selector::next_item(
            &learner,
            s,
            &p.bank,
            &self.skills,
            &self.engine,
            &state.ui_lang,
        ) else {
            *session = None;
            return Ok(None);
        };
        selector::record_served(s, &choice, now);
        let item = p.bank.get(choice.item_id).ok_or_else(|| CoreError::Item {
            reason: format!("selector chose unknown item {}", choice.item_id),
        })?;
        let reference_audio_path = p
            .audio
            .iter()
            .find(|a| a.ok && a.item_id == item.id && a.accent == self.config.accent)
            .map(|a| a.path.display().to_string());
        Ok(Some(ItemChoice {
            item_id: item.id.to_string(),
            content_id: item.content_id.clone(),
            text: item.text.clone(),
            kind: snake(item.kind),
            skill_id: choice.skill_id.to_string(),
            reason: snake(choice.reason),
            why: choice.why.clone(),
            expected_success: choice.expected_success,
            reference_audio_path,
            session_json: serde_json::to_string(&*s).map_err(json_err)?,
        }))
    }

    /// Apply the server's attempt (`GET /v1/attempts/{id}` or the WS result):
    /// the server verdicts replace the stored first-pass ones, and the
    /// offline session step takes the server score. The local attempt is
    /// found by an optional `client_attempt_id` field, else by the id
    /// mapping from [`MobileCore::record_batch_response`], else by `id`.
    pub fn apply_server_result(&self, attempt_json: String) -> Result<AppliedResult, CoreError> {
        let v: serde_json::Value = serde_json::from_str(&attempt_json).map_err(json_err)?;
        let id = parse_uuid(v["id"].as_str().unwrap_or_default(), "id")?;
        let server: Option<ScoringResult> = match &v["result"] {
            serde_json::Value::Null => None,
            r => Some(serde_json::from_value(r.clone()).map_err(json_err)?),
        };
        let mut st = self.lock();
        let client = match v["client_attempt_id"].as_str() {
            Some(c) => Some(parse_uuid(c, "client_attempt_id")?),
            None => st
                .server_to_client
                .get(&id)
                .copied()
                .or_else(|| st.local.contains_key(&id).then_some(id)),
        };
        let Some(server) = server else {
            return Ok(AppliedResult {
                attempt_id: id.to_string(),
                client_attempt_id: client.map(|c| c.to_string()),
                replaced: false,
                changed_verdicts: 0,
                result: None,
            });
        };
        let stored = client.and_then(|c| st.local.remove(&c));
        let changed_verdicts = stored
            .as_ref()
            .map_or(0, |s| verdict_changes(&s.result, &server));
        if let (Some(c), Some(sess)) = (client, st.session.as_mut())
            && let Some(step) = sess.steps.iter_mut().find(|s| s.attempt_id == Some(c))
        {
            step.overall_0_100 = Some(server.overall_0_100);
        }
        if client.is_some() {
            st.server_to_client.remove(&id);
        }
        let item_id = match v["item_id"].as_str() {
            Some(s) => parse_uuid(s, "item_id")?,
            None => stored.as_ref().map(|s| s.item_id).unwrap_or_default(),
        };
        let recorded_at = v["created_at"].as_str().unwrap_or_default().to_owned();
        Ok(AppliedResult {
            attempt_id: id.to_string(),
            client_attempt_id: client.map(|c| c.to_string()),
            replaced: stored.is_some(),
            changed_verdicts,
            result: Some(to_local(
                &server,
                client.unwrap_or(id),
                item_id,
                &recorded_at,
                false,
            )),
        })
    }

    /// First-pass results not yet replaced by a server result.
    pub fn pending_local_results(&self) -> u32 {
        self.lock().local.len() as u32
    }
}
