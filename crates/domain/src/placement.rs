//! Placement diagnostic (P2-ENG-4): an adaptive 12 to 20 item test that
//! initialises the learner model. A placement is a session of kind
//! `placement`; `placement_id` is that session's ID.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{CefrLevel, ItemChoice, LearnerState, SkillId};

/// One scored placement attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementAnswer {
    /// Item answered.
    pub item_id: Uuid,
    /// The scored attempt (idempotency key).
    pub attempt_id: Uuid,
    /// Skills the item exercises.
    pub skills: Vec<SkillId>,
    /// Overall score.
    pub overall_0_100: u8,
    /// When it was folded in.
    #[serde(with = "time::serde::rfc3339")]
    pub answered_at: OffsetDateTime,
}

/// Placement state, stored in `sessions.plan` for the placement session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacementState {
    /// Placement ID (= session ID).
    pub placement_id: Uuid,
    /// The provisional learner model being estimated (starts from L1 priors).
    pub learner: LearnerState,
    /// Skills the diagnostic probes, highest priority first.
    pub probe_skills: Vec<SkillId>,
    /// Item IDs served, in order (answered or pending).
    pub served: Vec<Uuid>,
    /// Answers so far.
    pub answers: Vec<PlacementAnswer>,
    /// Never stop before this many answers.
    pub min_items: u8,
    /// Always stop at this many answers.
    pub max_items: u8,
    /// Start time.
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
}

/// Outcome of a finished placement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementResult {
    /// "Your top 3 focus sounds", highest priority first.
    pub focus_skills: Vec<SkillId>,
    /// Estimated level, if the engine estimates one.
    pub level_estimate: Option<CefrLevel>,
    /// Answers used.
    pub items_answered: u8,
    /// True if estimates converged before `max_items`.
    pub converged: bool,
}

/// What the placement wants next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PlacementNext {
    /// Record this item next.
    Item {
        /// The probe.
        choice: ItemChoice,
    },
    /// The placement is finished.
    Done {
        /// The outcome.
        result: PlacementResult,
    },
}
