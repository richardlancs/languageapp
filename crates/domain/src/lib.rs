//! Shared domain types for Clearspeak.
//!
//! Owns: [`Phoneme`] (the 39-phone ARPAbet inventory), [`SkillId`], [`Item`],
//! [`Attempt`], [`ScoringResult`] and [`MasteryState`], plus small supporting
//! enums. Every crate in the workspace depends on this one; it depends on
//! nothing internal. Owner: backend lead. Engine and ML propose changes via PR.
//!
//! Serde shapes here are wire contracts (see `openapi/openapi.yaml`).

#![forbid(unsafe_code)]

mod attempt;
mod consent;
mod feedback;
mod item;
mod mastery;
mod phoneme;
mod scoring;
mod skill;

pub use attempt::{Attempt, AttemptStatus};
pub use consent::ConsentType;
pub use feedback::{FeedbackTip, TipSeverity};
pub use item::{Accent, CefrLevel, Item, ItemKind};
pub use mastery::MasteryState;
pub use phoneme::{PhoneToken, Phoneme, PhonemeKind, Stress, parse_transcription};
pub use scoring::{
    AudioQuality, PhoneError, PhoneScore, ProsodyScore, ScoringResult, StressScore, WordScore,
};
pub use skill::SkillId;

/// Errors from parsing or validating domain values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// Not one of the 39 ARPAbet symbols.
    #[error("unknown phoneme {0:?}")]
    UnknownPhoneme(String),
    /// Stress digit other than 0, 1 or 2.
    #[error("invalid stress marker {0:?}")]
    InvalidStress(String),
    /// Stress digit on a consonant.
    #[error("stress marker on a consonant: {0:?}")]
    StressOnConsonant(String),
    /// Skill ID does not follow the grammar.
    #[error("invalid skill id {0:?}")]
    InvalidSkillId(String),
    /// A `ScoringResult` broke an invariant.
    #[error("invalid scoring result: {0}")]
    InvalidScoringResult(String),
}
