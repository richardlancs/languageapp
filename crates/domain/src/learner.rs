//! Learner model types (P2-ENG-1): evidence in, per-skill state out.
//!
//! The maths lives in `clearspeak_engine::learner`. These types are shared by
//! the backend (persistence and events), the simulator (`crates/sim`) and the
//! API (`SkillProgress`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{CefrLevel, MasteryState, SkillId};

/// Seven-day direction of a skill's mastery estimate. Matches `SkillProgress.trend`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    /// `p_mastery` rose by more than the engine's noise band.
    Improving,
    /// No clear change.
    Stable,
    /// `p_mastery` fell by more than the noise band.
    Declining,
}

/// Where a piece of evidence came from. Each source has its own weight in
/// `clearspeak_engine::learner::LearnerModelConfig`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceSource {
    /// A scored practice attempt (session or free practice).
    Practice,
    /// A scored placement-diagnostic attempt.
    Placement,
    /// A listen-and-choose perception answer.
    Perception,
    /// A scored free-speech answer (P3-ML-1); noisier, so weighted lower.
    FreeSpeech,
    /// A scored conversation turn (P3-ENG-1); weighted lower still.
    Conversation,
}

/// One weighted observation of one skill, taken from one scored attempt.
/// Idempotency key: `(attempt_id, skill_id)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillEvidence {
    /// The attempt the evidence comes from.
    pub attempt_id: Uuid,
    /// The item practiced.
    pub item_id: Uuid,
    /// The skill observed.
    pub skill_id: SkillId,
    /// Observed success, 0.0 (failed) to 1.0 (clean).
    pub success: f32,
    /// Evidence weight, 0.0 to 1.0 (verdict confidence times source weight).
    pub weight: f32,
    /// Where it came from.
    pub source: EvidenceSource,
    /// When the attempt was made (used for recency decay; never wall-clock time).
    #[serde(with = "time::serde::rfc3339")]
    pub observed_at: OffsetDateTime,
}

/// Everything the engine knows about one learner. Skills never observed are
/// absent; the engine uses the L1 prior for them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnerState {
    /// Learner.
    pub user_id: Uuid,
    /// L1 code (`zh`, `yue`, `ja`, `ko`, `vi`, `hi`, ...), if known.
    pub l1: Option<String>,
    /// Self-reported or estimated CEFR level.
    pub level: Option<CefrLevel>,
    /// Per-skill state. Serialised as an object keyed by skill ID.
    pub skills: BTreeMap<SkillId, MasteryState>,
    /// True once the placement diagnostic has finished.
    pub placement_done: bool,
    /// Time of the newest evidence folded in.
    #[serde(with = "time::serde::rfc3339")]
    pub as_of: OffsetDateTime,
}

impl LearnerState {
    /// An empty learner (no evidence yet).
    pub fn new(
        user_id: Uuid,
        l1: Option<String>,
        level: Option<CefrLevel>,
        as_of: OffsetDateTime,
    ) -> Self {
        Self {
            user_id,
            l1,
            level,
            skills: BTreeMap::new(),
            placement_done: false,
            as_of,
        }
    }

    /// The state of one skill, if it has any evidence.
    pub fn mastery(&self, skill: &SkillId) -> Option<&MasteryState> {
        self.skills.get(skill)
    }
}
