//! Shared domain types for Clearspeak.
//!
//! Owns: [`Phoneme`] (the 39-phone ARPAbet inventory), [`SkillId`], [`Item`],
//! [`Attempt`], [`ScoringResult`] and [`MasteryState`], plus the Phase 2
//! learner-model, session, placement, prosody-detail and coach types, and the
//! Phase 3 free-speech, intelligibility, conversation, weekly-report, billing,
//! DSAR, streaming and UI-locale types. Every
//! crate in the workspace depends on this one; it depends on nothing internal.
//! Owner: backend lead. Engine and ML propose changes via PR.
//!
//! Serde shapes here are wire contracts (see `openapi/openapi.yaml`). Fields
//! added in Phase 2 to existing types carry `#[serde(default)]` so stored
//! Phase 1 JSON still deserialises.

#![forbid(unsafe_code)]

mod attempt;
mod billing;
mod coach;
mod consent;
mod conversation;
mod course;
mod dsar;
mod feedback;
mod freespeech;
mod intelligibility;
mod item;
mod learner;
mod locale;
mod mastery;
mod phoneme;
mod placement;
mod prosody;
mod report;
mod scoring;
mod session;
mod skill;
mod stream;

pub use attempt::{Attempt, AttemptStatus};
pub use billing::{
    BillingInterval, EntitlementState, Entitlements, Plan, PlanId, PlanPrice, Subscription,
    SubscriptionStatus, UsageCounter, UsageKind,
};
pub use coach::{
    CoachDelta, CoachFinding, CoachMessage, CoachRequest, CoachSkillHistory, CoachSound,
    CoachSource, SoundVerdict, coach_sounds,
};
pub use consent::ConsentType;
pub use conversation::{
    Conversation, ConversationStatus, ConversationSummary, ConversationTurn,
    MAX_CONVERSATION_TURNS, Recast, Scenario, ScenarioKind, TurnRole,
};
pub use course::{
    CourseKind, LessonOutcome, LessonPlan, LessonStatus, PracticeReason, SessionLesson,
    StreakChange,
};
pub use dsar::{DELETE_GRACE_DAYS, DsarJob, DsarKind, DsarStatus, EXPORT_LINK_TTL_HOURS};
pub use feedback::{FeedbackTip, TipSeverity};
pub use freespeech::{
    AsrTranscript, AsrWord, FluencyMetrics, FreeSpeechResult, FreeSpeechTask, FreeSpeechWord,
    LowConfidenceReason, LowConfidenceRegion, MAX_FREE_SPEECH_MS, MIN_ASR_CONFIDENCE,
};
pub use intelligibility::{
    IntelligibilityCalibration, IntelligibilityFeatures, IntelligibilityPoint, IntelligibilityScore,
};
pub use item::{Accent, CefrLevel, Item, ItemKind};
pub use learner::{EvidenceSource, LearnerState, SkillEvidence, Trend};
pub use locale::UiLocale;
pub use mastery::MasteryState;
pub use phoneme::{PhoneToken, Phoneme, PhonemeKind, Stress, parse_transcription};
pub use placement::{PlacementAnswer, PlacementNext, PlacementResult, PlacementState};
pub use prosody::{NuclearStress, ProsodyDetail, SyllableProsody};
pub use report::{GoalKind, SkillDelta, WeeklyGoal, WeeklyReport};
pub use scoring::{
    AudioQuality, PhoneError, PhoneLevel, PhoneScore, ProsodyScore, ScoringResult, StressScore,
    Strictness, UtteranceCheck, UtteranceStatus, WordScore,
};
pub use session::{
    ChoiceReason, ItemChoice, MasteryChange, SessionKind, SessionPlan, SessionStatus, SessionStep,
    SessionSummary,
};
pub use skill::SkillId;
pub use stream::{MAX_STREAM_FRAME_BYTES, STREAM_WINDOW_MS, StreamAck, StreamCodec, StreamStart};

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
