//! LLM coach contract (P2-ENG-5). The rule composer selects the errors; the
//! LLM only writes the explanation. Requests never contain audio, names or
//! email addresses.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{CefrLevel, PhoneError, Phoneme, SkillId, TipSeverity, Trend};

/// One error the coach may talk about (already selected by the rule composer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachFinding {
    /// Skill.
    pub skill_id: SkillId,
    /// Index into `ScoringResult.words`.
    pub word_index: u32,
    /// The word as written.
    pub word: String,
    /// Index into that word's phones, or `None` for a word-level finding.
    pub phone_index: Option<u32>,
    /// Expected phone.
    pub expected: Option<Phoneme>,
    /// Recognised phone (`None` = deleted or word-level).
    pub recognized: Option<Phoneme>,
    /// Error kind.
    pub error: Option<PhoneError>,
    /// Severity from the composer.
    pub severity: TipSeverity,
    /// The rule-based tip text (grounding for the LLM and the fallback).
    pub template_tip: String,
}

/// Recent history of one skill, for the coach's encouragement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachSkillHistory {
    /// Skill.
    pub skill_id: SkillId,
    /// Current mastery, if any evidence.
    pub p_mastery: Option<f32>,
    /// Attempts so far.
    pub attempts: u32,
    /// Seven-day trend.
    pub trend: Option<Trend>,
}

/// Structured, grounded input for the coach.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachRequest {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Learner L1 code.
    pub l1: Option<String>,
    /// Learner level.
    pub level: Option<CefrLevel>,
    /// UI language for the explanation (target words stay English).
    pub ui_lang: String,
    /// Item text.
    pub item_text: String,
    /// Words of the utterance, in order. The only words the coach may mention.
    pub words: Vec<String>,
    /// Overall score.
    pub overall_0_100: u8,
    /// Errors to explain (at most 3). The only phonemes the coach may mention.
    pub findings: Vec<CoachFinding>,
    /// History of the skills in `findings`.
    pub history: Vec<CoachSkillHistory>,
}

/// Where a coach message came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoachSource {
    /// Fresh LLM output that passed the guardrails.
    Llm,
    /// Cached LLM output.
    Cache,
    /// Rule-template fallback (LLM off, failed or rejected).
    Template,
}

/// Final coach text (API `CoachMessage`, WS `coach.done` payload).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachMessage {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Validated text in the UI language.
    pub text: String,
    /// Source.
    pub source: CoachSource,
}

/// One streamed piece of coach text (WS `coach.delta` payload).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachDelta {
    /// Attempt.
    pub attempt_id: Uuid,
    /// Order, from 0.
    pub seq: u32,
    /// Text to append.
    pub text_delta: String,
    /// True on the last delta.
    pub done: bool,
}
