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

use std::collections::BTreeMap;
use std::path::Path;

use clearspeak_domain::{CefrLevel, Recast, Scenario};
pub use clearspeak_llm::LlmError;
use serde::{Deserialize, Serialize};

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
}

/// Guardrails every reply must pass; failures fall back to a scripted line.
pub fn check_reply(request: &PartnerRequest, reply: &PartnerReply) -> Result<(), LlmError> {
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

fn words(s: &str) -> Vec<String> {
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

/// Scenarios from `content/scenarios/*.yaml`, keyed by ID.
#[derive(Debug, Clone, Default)]
pub struct ScenarioBank {
    scenarios: BTreeMap<String, Scenario>,
}

impl ScenarioBank {
    /// Build from scenarios.
    pub fn new(scenarios: impl IntoIterator<Item = Scenario>) -> Self {
        Self {
            scenarios: scenarios.into_iter().map(|s| (s.id.clone(), s)).collect(),
        }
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
        for entry in std::fs::read_dir(dir).map_err(io(dir))? {
            let path = entry.map_err(io(dir))?.path();
            if path.extension().is_some_and(|e| e == "yaml") {
                let text = std::fs::read_to_string(&path).map_err(io(&path))?;
                let s: Scenario =
                    serde_yaml::from_str(&text).map_err(|source| ScenarioError::Parse {
                        path: path.display().to_string(),
                        source,
                    })?;
                out.push(s);
            }
        }
        Ok(Self::new(out))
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
        let recast = request.weak_words.first().map(|w| Recast {
            word: w.word.to_lowercase(),
            skill_id: w.skill_id.clone(),
        });
        let mut text = match &recast {
            Some(r) => format!("I see, {}. ", r.word),
            None => "I see. ".to_string(),
        };
        text.push_str(if wrap_up {
            "Thank you, that is all for today."
        } else {
            "Could you tell me a little more?"
        });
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
