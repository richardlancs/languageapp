//! Exercise items (the content bank, as loaded into the `items` table).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::SkillId;

/// What kind of exercise an item is. Matches `type` in `content/items/*.yaml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// Two words differing in one sound, for example "think / sink".
    MinimalPair,
    /// A single word.
    Word,
    /// A short phrase.
    Phrase,
    /// A full sentence.
    Sentence,
    /// An open speaking prompt (Phase 3).
    Prompt,
    /// A listen-and-pick perception item.
    Perception,
}

/// CEFR level, used for items and learner profiles.
#[allow(clippy::upper_case_acronyms)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CefrLevel {
    /// Beginner.
    A1,
    /// Elementary.
    A2,
    /// Intermediate.
    B1,
    /// Upper intermediate.
    B2,
    /// Advanced.
    C1,
    /// Proficient.
    C2,
}

/// Target accent for reference audio and scoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    /// General American.
    Us,
    /// Southern British English.
    Uk,
}

/// An exercise item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Database ID.
    pub id: Uuid,
    /// Stable ID from the content bank, for example `mp-th-s-0001`.
    pub content_id: String,
    /// Exercise kind.
    #[serde(rename = "type")]
    pub kind: ItemKind,
    /// Text shown to the learner, for example `"think / sink"`.
    pub text: String,
    /// Human-reviewed ARPAbet transcription with stress digits, words
    /// separated by spaces and minimal-pair halves by `/`:
    /// `"TH IH1 NG K / S IH1 NG K"`.
    pub phones: String,
    /// Every skill this item exercises.
    pub skills: Vec<SkillId>,
    /// The main skill, if the item has one.
    pub primary_skill: Option<SkillId>,
    /// Difficulty level.
    pub level: CefrLevel,
    /// L1 codes this item is especially useful for (`zh`, `yue`, `ja`, `ko`, `vi`, `hi`, ...).
    pub l1_tags: Vec<String>,
}
