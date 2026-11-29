//! LLM coach contract (P2-ENG-5). The rule composer selects the errors; the
//! LLM only writes the explanation. Requests never contain audio, names or
//! email addresses.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{CefrLevel, PhoneError, PhoneScore, Phoneme, SkillId, TipSeverity, Trend};

/// The verdict a sound chip shows (web `phoneVerdict`): `good` (clear), `close`
/// (almost: a distortion), `miss` (another sound, an extra sound, or left out),
/// `unsure` (confidence below the threshold: no verdict).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundVerdict {
    /// No confident verdict.
    Unsure,
    /// Clear.
    Good,
    /// Almost (distortion).
    Close,
    /// A different, extra or missing sound.
    Miss,
}

impl SoundVerdict {
    /// The chip verdict of one phone score; `threshold` is the UI confidence threshold (0.5).
    pub fn of(p: &PhoneScore, threshold: f32) -> Self {
        if p.confidence.is_nan() || p.confidence < threshold {
            return SoundVerdict::Unsure;
        }
        match p.error {
            None => SoundVerdict::Good,
            Some(PhoneError::Distortion) => SoundVerdict::Close,
            Some(_) => SoundVerdict::Miss,
        }
    }

    /// True for `close` and `miss`: the chip says the sound needs work.
    pub fn needs_work(self) -> bool {
        matches!(self, SoundVerdict::Close | SoundVerdict::Miss)
    }
}

/// One sound of the utterance with its chip verdict (what the learner sees).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachSound {
    /// Index into `ScoringResult.words`.
    pub word_index: u32,
    /// The word as written.
    pub word: String,
    /// Index into that word's phones.
    pub phone_index: u32,
    /// Expected phone.
    pub phone: Phoneme,
    /// Chip verdict.
    pub verdict: SoundVerdict,
}

/// Every sound of a result with its chip verdict, in order.
pub fn coach_sounds(result: &crate::ScoringResult, threshold: f32) -> Vec<CoachSound> {
    let mut out = Vec::new();
    for (wi, w) in result.words.iter().enumerate() {
        for (pi, p) in w.phones.iter().enumerate() {
            out.push(CoachSound {
                word_index: u32::try_from(wi).unwrap_or(u32::MAX),
                word: w.text.clone(),
                phone_index: u32::try_from(pi).unwrap_or(u32::MAX),
                phone: p.expected,
                verdict: SoundVerdict::of(p, threshold),
            });
        }
    }
    out
}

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
    /// Every sound with the verdict its chip shows; the coach must not contradict them.
    #[serde(default)]
    pub sounds: Vec<CoachSound>,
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
