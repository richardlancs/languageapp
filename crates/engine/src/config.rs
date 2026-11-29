//! Engine configuration. One value per engine variant; the simulator compares variants.

use serde::{Deserialize, Serialize};

use crate::learner::LearnerModelConfig;
use crate::placement::PlacementConfig;
use crate::scheduler::SchedulerConfig;
use crate::selector::SelectorConfig;
use crate::weakness::WeaknessConfig;

/// All tunables of the Phase 2 engine. `Default` is the production configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineConfig {
    /// Learner model (P2-ENG-1).
    pub learner: LearnerModelConfig,
    /// Scheduler (P2-ENG-2).
    pub scheduler: SchedulerConfig,
    /// Exercise selector (P2-ENG-3).
    pub selector: SelectorConfig,
    /// Placement diagnostic (P2-ENG-4).
    pub placement: PlacementConfig,
    /// Word weakness (API 1.4 practice words).
    pub weakness: WeaknessConfig,
}
