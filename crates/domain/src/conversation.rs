//! Conversation partner contract (P3-ENG-1): scenarios, turns and the summary.
//!
//! Scenarios come from `content/scenarios/*.yaml`. A learner turn is a
//! free-speech attempt (task `conversation_turn`); a partner turn is LLM text
//! that passed the conversation guardrails, spoken by the TTS.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{CefrLevel, CoachSource, SkillId};

/// Most turns (both roles) in one conversation.
pub const MAX_CONVERSATION_TURNS: u32 = 40;

/// Scenario family. Matches OpenAPI `ScenarioKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioKind {
    /// Job interview.
    JobInterview,
    /// Small talk.
    SmallTalk,
    /// Questions after a presentation.
    PresentationQa,
    /// Ordering food.
    OrderingFood,
    /// Workplace meeting or call.
    Workplace,
    /// Travel (hotel, airport, directions).
    Travel,
    /// Academic (seminar, office hours).
    Academic,
    /// Healthcare work: admitting a patient, handover, care instructions.
    Healthcare,
}

/// A role-play scenario (`content/scenarios/<id>.yaml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scenario {
    /// Stable ID, for example `interview-software-01`.
    pub id: String,
    /// Family.
    pub kind: ScenarioKind,
    /// Title shown to the learner (English; UI translations are keyed by ID).
    pub title: String,
    /// One-paragraph setup shown before starting.
    pub description: String,
    /// Target level.
    pub level: CefrLevel,
    /// Who the partner plays.
    pub partner_role: String,
    /// Who the learner plays.
    pub learner_role: String,
    /// What the learner should achieve (also the partner's on-scenario check).
    pub goal: String,
    /// The partner's first line.
    pub opening_line: String,
    /// Words the partner should steer toward (rich in L1-weak sounds).
    pub target_words: Vec<String>,
    /// Skills the target words exercise.
    pub target_skills: Vec<SkillId>,
    /// Learner turns before the partner wraps up.
    pub max_learner_turns: u8,
    /// L1s the scenario was written for (empty = all).
    #[serde(default)]
    pub l1_tags: Vec<String>,
}

/// Conversation lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationStatus {
    /// Waiting for the learner's next turn.
    Active,
    /// The partner is replying.
    PartnerTurn,
    /// Finished normally (summary available).
    Ended,
    /// Timed out or replaced by a new conversation.
    Abandoned,
}

/// Who spoke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    /// The AI partner.
    Partner,
    /// The learner.
    Learner,
}

/// The partner repeating a mispronounced key word correctly, in passing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recast {
    /// The word (must appear in the learner's turn and the partner's reply).
    pub word: String,
    /// The skill it exercises.
    pub skill_id: Option<SkillId>,
}

/// One turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversationTurn {
    /// Order from 0 (turn 0 is the partner's opening line).
    pub index: u32,
    /// Speaker.
    pub role: TurnRole,
    /// Text: partner reply, or the learner's ASR transcript once scored.
    pub text: String,
    /// The learner turn's attempt (free-speech result there).
    pub attempt_id: Option<Uuid>,
    /// Object key of the partner's TTS audio (`tts/<conversation_id>/<index>.wav`).
    pub audio_key: Option<String>,
    /// Recasts in a partner turn.
    #[serde(default)]
    pub recasts: Vec<Recast>,
    /// Partner turns: learner end-of-speech to first audio byte, milliseconds.
    pub latency_ms: Option<u32>,
    /// When the turn was created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// A conversation and its turns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    /// ID.
    pub id: Uuid,
    /// Learner.
    pub user_id: Uuid,
    /// Scenario.
    pub scenario_id: String,
    /// Lifecycle.
    pub status: ConversationStatus,
    /// Turns in order.
    pub turns: Vec<ConversationTurn>,
    /// Start.
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    /// End.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
}

/// End-of-conversation summary (same grounding rules as the coach).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversationSummary {
    /// Conversation.
    pub conversation_id: Uuid,
    /// Learner turns.
    pub learner_turns: u32,
    /// Learner speaking time, seconds.
    pub speaking_s: u32,
    /// Words the learner said.
    pub words_spoken: u32,
    /// Mean reliable intelligibility over the learner's turns.
    pub average_intelligibility_0_100: Option<u8>,
    /// Words to practice next (from the scored turns).
    pub focus_words: Vec<String>,
    /// Skills with evidence from this conversation.
    #[serde(alias = "skills_practised")]
    pub skills_practiced: Vec<SkillId>,
    /// Validated text in the UI language.
    pub text: String,
    /// Where the text came from.
    pub source: CoachSource,
}
