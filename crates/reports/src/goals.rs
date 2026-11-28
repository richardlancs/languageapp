//! Goal tracking: set, progress, achieved.

use std::collections::HashMap;
use std::sync::Mutex;

use clearspeak_domain::{GoalKind, SkillId, WeeklyGoal};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::compute::{SkillWeek, WeekMetrics};

/// A goal as the learner set it (or as suggested).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalSpec {
    /// What it measures.
    pub kind: GoalKind,
    /// Skill, for `skill_mastery` only.
    pub skill_id: Option<SkillId>,
    /// Target in the kind's unit.
    pub target: f32,
}

/// Why a goal was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GoalError {
    /// Target outside the allowed range for the kind.
    #[error("target out of range for this goal kind")]
    TargetOutOfRange,
    /// `skill_mastery` needs a skill; other kinds must not have one.
    #[error("skill_id is required for skill_mastery and not allowed otherwise")]
    SkillMismatch,
    /// Storage failed.
    #[error("goal store: {0}")]
    Store(String),
}

impl GoalSpec {
    /// Check kind, skill and target range.
    pub fn validate(&self) -> Result<(), GoalError> {
        if (self.kind == GoalKind::SkillMastery) != self.skill_id.is_some() {
            return Err(GoalError::SkillMismatch);
        }
        let t = self.target;
        let ok = t.is_finite()
            && match self.kind {
                GoalKind::PracticeMinutes => (1.0..=2_000.0).contains(&t) && t.fract() == 0.0,
                GoalKind::ActiveDays => (1.0..=7.0).contains(&t) && t.fract() == 0.0,
                GoalKind::SkillMastery => t > 0.0 && t <= 1.0,
                GoalKind::Intelligibility => (1.0..=100.0).contains(&t) && t.fract() == 0.0,
            };
        if ok {
            Ok(())
        } else {
            Err(GoalError::TargetOutOfRange)
        }
    }

    /// Progress against the week so far (works mid-week and at week end).
    pub fn progress(&self, m: &WeekMetrics, skills: &[SkillWeek]) -> WeeklyGoal {
        let progress = match self.kind {
            GoalKind::PracticeMinutes => m.practice_minutes as f32,
            GoalKind::ActiveDays => f32::from(m.active_days),
            GoalKind::SkillMastery => self
                .skill_id
                .as_ref()
                .and_then(|id| skills.iter().find(|s| &s.skill_id == id))
                .map_or(0.0, |s| s.p_end),
            GoalKind::Intelligibility => m.intelligibility_mean.map_or(0.0, f32::from),
        };
        WeeklyGoal {
            kind: self.kind,
            skill_id: self.skill_id.clone(),
            target: self.target,
            progress,
            met: progress >= self.target,
        }
    }
}

/// Suggest one concrete goal for next week (progress 0): more active days when
/// under 3, else a mastery step on the top focus skill, else a minutes target.
pub fn suggest_next_goal(m: &WeekMetrics, focus: &[(SkillId, f32)]) -> Option<WeeklyGoal> {
    let spec = if m.active_days < 3 {
        GoalSpec {
            kind: GoalKind::ActiveDays,
            skill_id: None,
            target: f32::from((m.active_days + 2).clamp(3, 7)),
        }
    } else if let Some((id, p)) = focus.iter().find(|(_, p)| (p * 100.0).round() < 85.0) {
        let pct = (*p * 100.0).round() as u32;
        let target_pct = (pct + 10).div_ceil(5) * 5;
        GoalSpec {
            kind: GoalKind::SkillMastery,
            skill_id: Some(id.clone()),
            target: target_pct as f32 / 100.0,
        }
    } else {
        let t = ((m.practice_minutes * 11 / 10).max(10)).div_ceil(5) * 5;
        GoalSpec {
            kind: GoalKind::PracticeMinutes,
            skill_id: None,
            target: t.min(2_000) as f32,
        }
    };
    Some(WeeklyGoal {
        kind: spec.kind,
        skill_id: spec.skill_id,
        target: spec.target,
        progress: 0.0,
        met: false,
    })
}

/// A stored goal for one ISO week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalRecord {
    /// ISO week label.
    pub week: String,
    /// The goal.
    pub spec: GoalSpec,
    /// When progress first reached the target.
    #[serde(with = "time::serde::rfc3339::option")]
    pub achieved_at: Option<OffsetDateTime>,
}

/// Goal storage port (Postgres `goals` table in the backend).
#[async_trait::async_trait]
pub trait GoalStore: Send + Sync + 'static {
    /// The learner's current goal.
    async fn current(&self, user_id: Uuid) -> Result<Option<GoalRecord>, GoalError>;
    /// Replace the learner's current goal.
    async fn put(&self, user_id: Uuid, record: GoalRecord) -> Result<(), GoalError>;
}

/// In-memory store for tests and dev.
#[derive(Debug, Default)]
pub struct MemoryGoalStore(Mutex<HashMap<Uuid, GoalRecord>>);

#[async_trait::async_trait]
impl GoalStore for MemoryGoalStore {
    async fn current(&self, user_id: Uuid) -> Result<Option<GoalRecord>, GoalError> {
        Ok(self
            .0
            .lock()
            .map_err(|e| GoalError::Store(e.to_string()))?
            .get(&user_id)
            .cloned())
    }
    async fn put(&self, user_id: Uuid, record: GoalRecord) -> Result<(), GoalError> {
        self.0
            .lock()
            .map_err(|e| GoalError::Store(e.to_string()))?
            .insert(user_id, record);
        Ok(())
    }
}

/// Set goals, read progress, record achievement.
pub struct GoalService<S: GoalStore> {
    store: S,
}

impl<S: GoalStore> GoalService<S> {
    /// Wrap a store.
    pub fn new(store: S) -> Self {
        Self { store }
    }

    /// Set (replace) the goal for `week` after validating it.
    pub async fn set(
        &self,
        user_id: Uuid,
        week: &str,
        spec: GoalSpec,
    ) -> Result<GoalRecord, GoalError> {
        spec.validate()?;
        let rec = GoalRecord {
            week: week.to_owned(),
            spec,
            achieved_at: None,
        };
        self.store.put(user_id, rec.clone()).await?;
        Ok(rec)
    }

    /// Progress of the goal set for `week`; records `achieved_at` the first time it is met.
    pub async fn progress(
        &self,
        user_id: Uuid,
        week: &str,
        m: &WeekMetrics,
        skills: &[SkillWeek],
        now: OffsetDateTime,
    ) -> Result<Option<WeeklyGoal>, GoalError> {
        let Some(mut rec) = self.store.current(user_id).await? else {
            return Ok(None);
        };
        if rec.week != week {
            return Ok(None);
        }
        let g = rec.spec.progress(m, skills);
        if g.met && rec.achieved_at.is_none() {
            rec.achieved_at = Some(now);
            self.store.put(user_id, rec).await?;
        }
        Ok(Some(g))
    }

    /// Whether the goal for `week` has been achieved.
    pub async fn achieved(&self, user_id: Uuid, week: &str) -> Result<bool, GoalError> {
        Ok(self
            .store
            .current(user_id)
            .await?
            .is_some_and(|r| r.week == week && r.achieved_at.is_some()))
    }
}
