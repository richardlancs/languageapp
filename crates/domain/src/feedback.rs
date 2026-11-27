//! `FeedbackTip`: one learner-facing tip from the feedback composer (P1-ENG-1).
//!
//! Matches `#/components/schemas/FeedbackTip` in `openapi/openapi.yaml`.

use serde::{Deserialize, Serialize};

use crate::SkillId;

/// How much a tip matters to the learner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipSeverity {
    /// Encouragement or context, no error.
    Info,
    /// A small error that rarely hurts intelligibility.
    Minor,
    /// An error that often hurts intelligibility.
    Major,
}

/// One learner-facing tip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackTip {
    /// The skill the tip is about.
    pub skill_id: SkillId,
    /// Index into `ScoringResult.words`, or `null` for an utterance-level tip.
    pub word_index: Option<u32>,
    /// Index into that word's `phones`, or `null` for a word-level tip.
    pub phone_index: Option<u32>,
    /// How much the tip matters.
    pub severity: TipSeverity,
    /// Plain-language tip, in the UI language.
    pub message: String,
}
