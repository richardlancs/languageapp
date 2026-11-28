//! Conversation partner (P3-ENG-1).
//!
//! A learner turn is scored by the free-speech pipeline; then
//! [`ConversationProvider::reply`] writes the partner's next line, which must
//! pass [`check_reply`] (stays on scenario, recasts only words the learner
//! said, length cap) before it is spoken by `clearspeak_tts::Tts`, sentence by
//! sentence ([`split_sentences`]) so audio starts before the whole reply is
//! synthesised.
//!
//! Providers reuse the Phase 2 LLM providers (`clearspeak_llm::CoachProvider`:
//! Ollama `qwen2.5:3b` by default, Claude only with `LLM_PROVIDER=claude` plus
//! key and model and Richard's approval, fake in CI) through `LlmPartner`
//! (added by `phase3/conversation`). Only scenario text, the conversation's
//! own turn texts, L1, level and UI language are sent: no audio, names or email.

#![forbid(unsafe_code)]

pub mod eval;
pub mod guard;
mod llm;
mod ollama;
pub mod prompt;
pub mod turn;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use clearspeak_domain::{CefrLevel, Recast, Scenario};
pub use clearspeak_llm::LlmError;
use serde::{Deserialize, Serialize};

pub use guard::{check_reply_with, check_sentence};
pub use llm::{LlmPartner, PartnerConfig};
pub use ollama::{OllamaPartner, TextFieldStream};
pub use turn::{SpokenTurn, TurnVoice, speak_reply};

/// Where streamed sentences go, in order, as soon as each passes the
/// per-sentence guardrails ([`check_sentence`]).
pub type SentenceSink = tokio::sync::mpsc::UnboundedSender<String>;

/// How a reply was produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplySource {
    /// The model's first answer.
    Llm,
    /// The model's answer after one guardrail retry.
    Retry,
    /// The scenario's scripted line.
    Fallback,
    /// A deterministic fake.
    Fake,
}

/// A reply plus provenance and timing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartnerOutcome {
    /// The reply (always passes the per-sentence guardrails).
    pub reply: PartnerReply,
    /// How it was produced.
    pub source: ReplySource,
    /// Provider calls made.
    pub attempts: u32,
    /// Request start to first sentence sent to the sink, milliseconds.
    pub first_sentence_ms: Option<u64>,
    /// Request start to the full reply, milliseconds.
    pub total_ms: u64,
    /// Guardrail findings on the final text that could not be undone because
    /// sentences had already been streamed (normally empty).
    pub late_violations: Vec<String>,
    /// Why earlier attempts were rejected.
    pub rejected: Vec<String>,
}

pub(crate) fn elapsed_ms(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Turn latency target: learner end-of-speech to first partner audio, p50, ms.
pub const TURN_LATENCY_TARGET_MS: u32 = 2_500;
/// Longest partner reply, characters.
pub const MAX_REPLY_CHARS: usize = 400;
/// Most recasts per partner turn.
pub const MAX_RECASTS: usize = 1;

/// One prior turn, as the provider sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryTurn {
    /// `partner` or `learner`.
    pub role: clearspeak_domain::TurnRole,
    /// Text.
    pub text: String,
}

/// A word the learner said that scored poorly (recast candidate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeakWord {
    /// Word as said.
    pub word: String,
    /// Skill it exercises.
    pub skill_id: Option<clearspeak_domain::SkillId>,
    /// Word score.
    pub score_0_100: u8,
}

/// Grounded input for one partner reply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartnerRequest {
    /// Scenario.
    pub scenario: Scenario,
    /// Turns so far (oldest first, at most the last 12).
    pub history: Vec<HistoryTurn>,
    /// The learner turn just scored (ASR transcript).
    pub learner_text: String,
    /// Recast candidates from that turn, worst first.
    pub weak_words: Vec<WeakWord>,
    /// Learner L1.
    pub l1: Option<String>,
    /// Learner level.
    pub level: Option<CefrLevel>,
    /// Learner turns left before the partner should wrap up.
    pub learner_turns_left: u8,
}

/// The partner's reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartnerReply {
    /// What the partner says (English).
    pub text: String,
    /// Recasts it contains.
    pub recasts: Vec<Recast>,
    /// True when the partner closes the conversation.
    pub wrap_up: bool,
}

/// An LLM backend for the partner.
#[async_trait::async_trait]
pub trait ConversationProvider: Send + Sync + 'static {
    /// `ollama`, `claude` or `fake`.
    fn name(&self) -> &'static str;
    /// Model ID or tag.
    fn model(&self) -> &str;
    /// True if calls cost money.
    fn is_paid(&self) -> bool;
    /// The next partner line (already validated with [`check_reply`] by implementations).
    async fn reply(&self, request: &PartnerRequest) -> Result<PartnerReply, LlmError>;

    /// The next partner line, sending each sentence to `sink` as soon as it is
    /// ready (for TTS). The default asks [`ConversationProvider::reply`] and then
    /// sends the sentences of the whole reply; streaming providers override it.
    async fn reply_streaming(
        &self,
        request: &PartnerRequest,
        sink: &SentenceSink,
    ) -> Result<PartnerOutcome, LlmError> {
        let t = Instant::now();
        let reply = self.reply(request).await?;
        let total_ms = elapsed_ms(t);
        for sentence in split_sentences(&reply.text) {
            let _ = sink.send(sentence);
        }
        Ok(PartnerOutcome {
            reply,
            source: if self.name() == "fake" {
                ReplySource::Fake
            } else {
                ReplySource::Llm
            },
            attempts: 1,
            first_sentence_ms: Some(total_ms),
            total_ms,
            late_violations: Vec::new(),
            rejected: Vec::new(),
        })
    }
}

/// Guardrails every reply must pass; failures fall back to a scripted line.
///
/// Besides the basic checks (non-empty, length cap, at most one recast, a
/// recast word in both the learner turn and the reply) this runs the
/// on-scenario checks of [`guard`] with the anchors derived from the scenario
/// itself; [`check_reply_with`] adds a scenario's extra topic words.
pub fn check_reply(request: &PartnerRequest, reply: &PartnerReply) -> Result<(), LlmError> {
    check_reply_basic(request, reply)?;
    guard::check_on_scenario(request, reply, None)
}

/// The basic reply checks (no on-scenario check).
pub fn check_reply_basic(request: &PartnerRequest, reply: &PartnerReply) -> Result<(), LlmError> {
    let text = reply.text.trim();
    if text.is_empty() {
        return Err(LlmError::Guardrail("empty reply".into()));
    }
    if text.chars().count() > MAX_REPLY_CHARS {
        return Err(LlmError::Guardrail("reply too long".into()));
    }
    if reply.recasts.len() > MAX_RECASTS {
        return Err(LlmError::Guardrail("too many recasts".into()));
    }
    let said = words(&request.learner_text);
    let replied = words(text);
    for r in &reply.recasts {
        let w = r.word.to_lowercase();
        if !said.contains(&w) || !replied.contains(&w) {
            return Err(LlmError::Guardrail(format!(
                "recast {:?} not in learner turn and reply",
                r.word
            )));
        }
    }
    Ok(())
}

pub(crate) fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Split text into sentences for incremental TTS.
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        cur.push(c);
        if matches!(c, '.' | '!' | '?') {
            let s = cur.trim();
            if !s.is_empty() {
                out.push(s.to_string());
            }
            cur.clear();
        }
    }
    let s = cur.trim();
    if !s.is_empty() {
        out.push(s.to_string());
    }
    out
}

/// The partner chosen by `LLM_PROVIDER` (same variables as the coach):
/// `off` -> `None`; `fake` -> [`FakePartner`]; `claude` with `LLM_API_KEY` and
/// `LLM_MODEL` -> [`LlmPartner`] over `ClaudeProvider` (paid: only with
/// Richard's approval; never selected without both variables); anything else
/// (the default) -> [`OllamaPartner`] on `OLLAMA_URL` / `OLLAMA_MODEL`
/// (`qwen2.5:3b`).
pub fn partner_from_env(bank: Arc<ScenarioBank>) -> Option<Arc<dyn ConversationProvider>> {
    use clearspeak_llm::{
        ClaudeProvider, DEFAULT_OLLAMA_MODEL, DEFAULT_OLLAMA_URL, ENV_API_KEY, ENV_EFFORT,
        ENV_MODEL, ENV_OLLAMA_MODEL, ENV_OLLAMA_URL, ENV_PROVIDER,
    };
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    match get(ENV_PROVIDER).as_deref().unwrap_or("ollama") {
        "off" | "none" => None,
        "fake" => Some(Arc::new(FakePartner)),
        "claude" => match (get(ENV_API_KEY), get(ENV_MODEL)) {
            (Some(key), Some(model)) => Some(Arc::new(LlmPartner::new(
                Arc::new(ClaudeProvider::new(key, model).with_effort(get(ENV_EFFORT))),
                bank,
            ))),
            _ => None,
        },
        _ => Some(Arc::new(OllamaPartner::new(
            get(ENV_OLLAMA_URL).unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_owned()),
            get(ENV_OLLAMA_MODEL).unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_owned()),
            bank,
        ))),
    }
}

/// Scenario load failures.
#[derive(Debug, thiserror::Error)]
pub enum ScenarioError {
    /// File or directory unreadable.
    #[error("read {path}: {source}")]
    Io {
        /// Path.
        path: String,
        /// Cause.
        source: std::io::Error,
    },
    /// Not a scenario YAML.
    #[error("parse {path}: {source}")]
    Parse {
        /// Path.
        path: String,
        /// Cause.
        source: serde_yaml::Error,
    },
}

/// The partner persona.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Persona {
    /// First name.
    pub name: String,
    /// Character and speaking style.
    pub description: String,
}

/// Scenario fields only the conversation partner reads (the second block of a
/// `content/scenarios/*.yaml`; see its README). All optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ScenarioExtras {
    /// Who the partner is.
    #[serde(default)]
    pub persona: Persona,
    /// One line of scene.
    #[serde(default)]
    pub setting: String,
    /// Steps the partner moves through.
    #[serde(default)]
    pub goals: Vec<String>,
    /// The partner does not close before this many learner turns.
    #[serde(default)]
    pub min_learner_turns: u8,
    /// Target words per CEFR level (`a1` .. `c2`).
    #[serde(default)]
    pub vocabulary: BTreeMap<String, Vec<String>>,
    /// Anchor words for the on-scenario check.
    #[serde(default)]
    pub topic_words: Vec<String>,
    /// Scripted lines for guardrail fallbacks.
    #[serde(default)]
    pub fallback_lines: Vec<String>,
    /// Scripted closing line.
    #[serde(default)]
    pub closing_line: String,
}

impl ScenarioExtras {
    /// Target words for `level`: that level's list, else the nearest listed
    /// level (lower first), else `fallback`.
    pub fn vocabulary_for(&self, level: CefrLevel, fallback: &[String]) -> Vec<String> {
        const ORDER: [CefrLevel; 6] = [
            CefrLevel::A1,
            CefrLevel::A2,
            CefrLevel::B1,
            CefrLevel::B2,
            CefrLevel::C1,
            CefrLevel::C2,
        ];
        let idx = ORDER.iter().position(|l| *l == level).unwrap_or(2);
        let mut order: Vec<usize> = vec![idx];
        for d in 1..ORDER.len() {
            if idx >= d {
                order.push(idx - d);
            }
            if idx + d < ORDER.len() {
                order.push(idx + d);
            }
        }
        for i in order {
            if let Some(v) = self
                .vocabulary
                .get(&level_key(ORDER[i]))
                .filter(|v| !v.is_empty())
            {
                return v.clone();
            }
        }
        fallback.to_vec()
    }
}

/// `a1` .. `c2`.
pub fn level_key(level: CefrLevel) -> String {
    format!("{level:?}").to_lowercase()
}

/// Scenarios from `content/scenarios/*.yaml`, keyed by ID.
#[derive(Debug, Clone, Default)]
pub struct ScenarioBank {
    scenarios: BTreeMap<String, Scenario>,
    extras: BTreeMap<String, Arc<ScenarioExtras>>,
}

impl ScenarioBank {
    /// Build from scenarios.
    pub fn new(scenarios: impl IntoIterator<Item = Scenario>) -> Self {
        Self {
            scenarios: scenarios.into_iter().map(|s| (s.id.clone(), s)).collect(),
            extras: BTreeMap::new(),
        }
    }

    /// Add or replace a scenario's extras.
    pub fn with_extras(mut self, id: &str, extras: ScenarioExtras) -> Self {
        self.extras.insert(id.to_owned(), Arc::new(extras));
        self
    }

    /// The conversation-only fields of a scenario (default if none).
    pub fn extras(&self, id: &str) -> Arc<ScenarioExtras> {
        self.extras.get(id).cloned().unwrap_or_default()
    }

    /// Load every `*.yaml` in `dir` (a missing directory is an empty bank).
    pub fn load(dir: &Path) -> Result<Self, ScenarioError> {
        let io = |p: &Path| {
            let path = p.display().to_string();
            move |source| ScenarioError::Io { path, source }
        };
        if !dir.exists() {
            return Ok(Self::default());
        }
        let mut out = Vec::new();
        let mut extras = BTreeMap::new();
        for entry in std::fs::read_dir(dir).map_err(io(dir))? {
            let path = entry.map_err(io(dir))?.path();
            if path.extension().is_some_and(|e| e == "yaml") {
                let text = std::fs::read_to_string(&path).map_err(io(&path))?;
                let s: Scenario =
                    serde_yaml::from_str(&text).map_err(|source| ScenarioError::Parse {
                        path: path.display().to_string(),
                        source,
                    })?;
                let x: ScenarioExtras =
                    serde_yaml::from_str(&text).map_err(|source| ScenarioError::Parse {
                        path: path.display().to_string(),
                        source,
                    })?;
                extras.insert(s.id.clone(), Arc::new(x));
                out.push(s);
            }
        }
        let mut bank = Self::new(out);
        bank.extras = extras;
        Ok(bank)
    }

    /// One scenario.
    pub fn get(&self, id: &str) -> Option<&Scenario> {
        self.scenarios.get(id)
    }

    /// All scenarios, by ID.
    pub fn all(&self) -> impl Iterator<Item = &Scenario> {
        self.scenarios.values()
    }
}

/// Deterministic partner for tests and CI: recasts the worst weak word that the
/// learner said, then asks a scripted follow-up.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakePartner;

#[async_trait::async_trait]
impl ConversationProvider for FakePartner {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn model(&self) -> &str {
        "fake-partner-1"
    }

    fn is_paid(&self) -> bool {
        false
    }

    async fn reply(&self, request: &PartnerRequest) -> Result<PartnerReply, LlmError> {
        let wrap_up = request.learner_turns_left == 0;
        let recast = prompt::recast_candidate(request).map(|w| Recast {
            word: w.word.to_lowercase(),
            skill_id: w.skill_id.clone(),
        });
        let mut text = match &recast {
            Some(r) => format!("I see, {}. ", r.word),
            None => "I see. ".to_string(),
        };
        if wrap_up {
            text.push_str("Thank you, that is all for today.");
        } else {
            // Rotate through the target words by the learner's text, skipping
            // questions already asked.
            let anchors = guard::anchors(request, None);
            let mut tw: Vec<String> = request
                .scenario
                .target_words
                .iter()
                .filter(|w| anchors.contains(&w.to_lowercase()))
                .cloned()
                .collect();
            if tw.is_empty() {
                tw = anchors;
            }
            let start = request.learner_text.bytes().map(usize::from).sum::<usize>();
            let ask = |w: &str| format!("Could you tell me a little more about the {w}?");
            let n = tw.len().max(1);
            let q = (0..tw.len())
                .map(|k| ask(&tw[(start + k) % n]))
                .find(|q| !request.history.iter().any(|t| t.text.contains(q.as_str())))
                .unwrap_or_else(|| ask("plan"));
            text.push_str(&q);
        }
        let reply = PartnerReply {
            text,
            recasts: recast.into_iter().collect(),
            wrap_up,
        };
        check_reply(request, &reply)?;
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::{ScenarioKind, TurnRole};

    fn scenario() -> Scenario {
        Scenario {
            id: "interview-01".into(),
            kind: ScenarioKind::JobInterview,
            title: "Job interview".into(),
            description: "A first-round interview.".into(),
            level: CefrLevel::B1,
            partner_role: "Hiring manager".into(),
            learner_role: "Candidate".into(),
            goal: "Describe a past project.".into(),
            opening_line: "Thanks for coming in. Tell me about yourself.".into(),
            target_words: vec!["really".into(), "role".into()],
            target_skills: vec!["contrast:L-R".parse().unwrap()],
            max_learner_turns: 8,
            l1_tags: vec![],
        }
    }

    #[tokio::test]
    async fn fake_partner_recasts_and_passes_guardrails() {
        let req = PartnerRequest {
            scenario: scenario(),
            history: vec![HistoryTurn {
                role: TurnRole::Partner,
                text: "Tell me about yourself.".into(),
            }],
            learner_text: "I really like this role".into(),
            weak_words: vec![WeakWord {
                word: "Really".into(),
                skill_id: None,
                score_0_100: 41,
            }],
            l1: Some("ja".into()),
            level: Some(CefrLevel::B1),
            learner_turns_left: 3,
        };
        let r = FakePartner.reply(&req).await.unwrap();
        assert_eq!(r.recasts[0].word, "really");
        assert!(!r.wrap_up);
        let bad = PartnerReply {
            text: "Lovely weather.".into(),
            recasts: vec![Recast {
                word: "weather".into(),
                skill_id: None,
            }],
            wrap_up: false,
        };
        assert!(check_reply(&req, &bad).is_err());
        assert_eq!(
            split_sentences("Hi there. How are you? Good"),
            vec!["Hi there.", "How are you?", "Good"]
        );
    }
}
