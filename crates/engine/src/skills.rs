//! Skill table: `content/skills.yaml` plus L1 priors from `content/l1_profiles/`.

use std::collections::BTreeMap;
use std::path::Path;

use clearspeak_domain::SkillId;

use crate::EngineError;

/// Prior `p_mastery` for a skill with no L1-specific prior.
pub const DEFAULT_PRIOR: f32 = 0.5;

/// One skill as the engine sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillInfo {
    /// Skill ID.
    pub id: SkillId,
    /// Learner-facing name (English).
    pub display_name: String,
    /// Functional load, 1 (low) to 5 (high).
    pub functional_load: u8,
    /// Skills to practise first.
    pub prerequisites: Vec<SkillId>,
    /// Prior `p_mastery` by L1 code (absent = [`DEFAULT_PRIOR`]).
    pub l1_priors: BTreeMap<String, f32>,
}

/// All skills, indexed by ID. Immutable after construction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkillTable {
    skills: BTreeMap<SkillId, SkillInfo>,
}

impl SkillTable {
    /// Build from a list (tests, simulator).
    pub fn new(skills: Vec<SkillInfo>) -> Self {
        Self {
            skills: skills.into_iter().map(|s| (s.id.clone(), s)).collect(),
        }
    }

    /// Load `skills.yaml` and the L1 priors from the content directory.
    /// Not implemented on `phase2/foundation` (always an error; P2-ENG-1 fills it in).
    pub fn load(content_dir: &Path) -> Result<Self, EngineError> {
        Err(EngineError::Invalid(format!(
            "SkillTable::load({}) is not implemented yet (P2-ENG-1)",
            content_dir.display()
        )))
    }

    /// One skill.
    pub fn get(&self, id: &SkillId) -> Option<&SkillInfo> {
        self.skills.get(id)
    }

    /// All skills, ordered by ID.
    pub fn iter(&self) -> impl Iterator<Item = &SkillInfo> {
        self.skills.values()
    }

    /// Number of skills.
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    /// True if there are no skills.
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    /// Prior `p_mastery` for a learner with this L1.
    pub fn prior(&self, skill: &SkillId, l1: Option<&str>) -> f32 {
        self.skills
            .get(skill)
            .and_then(|s| l1.and_then(|l| s.l1_priors.get(l)))
            .copied()
            .unwrap_or(DEFAULT_PRIOR)
    }

    /// Selection priority, 0.0 to 1.0 (placeholder: functional load / 5; P2-ENG-3 adds L1 weighting).
    pub fn priority(&self, skill: &SkillId, _l1: Option<&str>) -> f32 {
        self.skills
            .get(skill)
            .map(|s| f32::from(s.functional_load) / 5.0)
            .unwrap_or(0.0)
    }
}
