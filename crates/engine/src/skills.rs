//! Skill table: `content/skills.yaml` plus L1 priors from `content/l1_profiles/`.
//!
//! L1 priors come from the likelihood of each error in the learner's L1 profile:
//! a skill named by a `high` entry starts at [`PRIOR_HIGH`], `medium` at
//! [`PRIOR_MEDIUM`], `low` at [`PRIOR_LOW`] (the lowest wins when several entries
//! name it). A skill the profile does not mention starts at [`PRIOR_UNLISTED`]:
//! the profile predicts no typical problem there. With no L1 (or an L1 without a
//! profile) every skill starts at [`DEFAULT_PRIOR`].
//!
//! Population priors in `priors/<l1>.json` (measured offline, see
//! `examples/engine_priors.rs`) replace the profile-based prior for the skills
//! they cover with at least [`MIN_PRIOR_N`] observations. Today only `zh` has
//! one (speechocean762 train split, plain `phone:<P>` skills).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use clearspeak_domain::SkillId;
use serde::Deserialize;

use crate::EngineError;

/// Prior `p_mastery` for a skill with no L1-specific prior.
pub const DEFAULT_PRIOR: f32 = 0.5;
/// Prior for a skill a `high`-likelihood L1 entry names.
pub const PRIOR_HIGH: f32 = 0.3;
/// Prior for a skill a `medium`-likelihood L1 entry names.
pub const PRIOR_MEDIUM: f32 = 0.45;
/// Prior for a skill a `low`-likelihood L1 entry names.
pub const PRIOR_LOW: f32 = 0.55;
/// Prior for a skill the L1 profile does not mention.
pub const PRIOR_UNLISTED: f32 = 0.7;
/// Fewest observations for a population prior (`priors/<l1>.json`) to be used.
pub const MIN_PRIOR_N: u32 = 30;

#[derive(Deserialize)]
struct SkillsFile {
    skills: Vec<SkillRow>,
}

#[derive(Deserialize)]
struct SkillRow {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    functional_load: u8,
    #[serde(default)]
    prerequisites: Vec<String>,
}

fn read(path: &Path) -> Result<String, EngineError> {
    fs::read_to_string(path).map_err(|source| EngineError::Io {
        path: path.display().to_string(),
        source,
    })
}

fn parse_id(s: &str, what: &str) -> Result<SkillId, EngineError> {
    s.parse()
        .map_err(|_| EngineError::Invalid(format!("{what}: bad skill id {s:?}")))
}

/// Lowest prior per skill named anywhere in one L1 profile (every list entry
/// with `skill`, `also_skills` and `likelihood`, prosody habits included).
fn profile_priors(doc: &serde_yaml::Value) -> BTreeMap<String, f32> {
    let mut out: BTreeMap<String, f32> = BTreeMap::new();
    let Some(map) = doc.as_mapping() else {
        return out;
    };
    for (_, section) in map {
        let Some(list) = section.as_sequence() else {
            continue;
        };
        for entry in list {
            let prior = match entry.get("likelihood").and_then(|v| v.as_str()) {
                Some("high") => PRIOR_HIGH,
                Some("medium") => PRIOR_MEDIUM,
                Some("low") => PRIOR_LOW,
                _ => continue,
            };
            let main = entry.get("skill").and_then(|v| v.as_str());
            let also = entry
                .get("also_skills")
                .and_then(|v| v.as_sequence())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str());
            for s in main.into_iter().chain(also) {
                let e = out.entry(s.to_owned()).or_insert(prior);
                *e = e.min(prior);
            }
        }
    }
    out
}

#[derive(Deserialize)]
struct PriorsFile {
    l1: String,
    skills: BTreeMap<String, PriorEntry>,
}

#[derive(Deserialize)]
struct PriorEntry {
    prior: f32,
    n: u32,
}

/// Override L1 priors with population estimates from `priors/<l1>.json`
/// (written offline by `examples/engine_priors.rs`), for skills with at least
/// [`MIN_PRIOR_N`] observations. A missing `priors/` directory is fine.
fn load_population_priors(
    content_dir: &Path,
    skills: &mut BTreeMap<SkillId, SkillInfo>,
) -> Result<(), EngineError> {
    let dir = content_dir.join("priors");
    let Ok(rd) = fs::read_dir(&dir) else {
        return Ok(());
    };
    let mut paths: Vec<_> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    for path in paths {
        let file: PriorsFile = serde_json::from_str(&read(&path)?)
            .map_err(|e| EngineError::Parse(format!("{}: {e}", path.display())))?;
        let l1 = file.l1.to_ascii_lowercase();
        for (id, entry) in &file.skills {
            let sid = parse_id(id, &format!("priors/{l1}"))?;
            let info = skills.get_mut(&sid).ok_or_else(|| {
                EngineError::Invalid(format!("priors/{l1}: skill {id:?} is not in skills.yaml"))
            })?;
            if entry.n >= MIN_PRIOR_N && entry.prior.is_finite() {
                info.l1_priors
                    .insert(l1.clone(), entry.prior.clamp(0.01, 0.99));
            }
        }
    }
    Ok(())
}

/// Weight of the L1 in [`SkillTable::priority`], from the prior: a low prior
/// (likely L1 problem) weighs 1.0, a high prior (unlikely problem) about 0.4.
fn l1_weight(prior: f32) -> f32 {
    ((1.0 - prior) / (1.0 - PRIOR_HIGH)).clamp(0.25, 1.0)
}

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

    /// Load `skills.yaml` and the L1 priors from the content directory
    /// (`l1_profiles/*.yaml`, files starting with `_` skipped). Fails on a
    /// missing or malformed file, a bad skill ID, or a profile or prerequisite
    /// naming a skill that is not in `skills.yaml`.
    pub fn load(content_dir: &Path) -> Result<Self, EngineError> {
        let path = content_dir.join("skills.yaml");
        let file: SkillsFile = serde_yaml::from_str(&read(&path)?)
            .map_err(|e| EngineError::Parse(format!("{}: {e}", path.display())))?;
        let mut skills: BTreeMap<SkillId, SkillInfo> = BTreeMap::new();
        for row in &file.skills {
            let id = parse_id(&row.id, "skills.yaml")?;
            let prerequisites = row
                .prerequisites
                .iter()
                .map(|p| parse_id(p, "skills.yaml prerequisites"))
                .collect::<Result<Vec<_>, _>>()?;
            skills.insert(
                id.clone(),
                SkillInfo {
                    display_name: row.display_name.clone().unwrap_or_else(|| id.to_string()),
                    id,
                    functional_load: row.functional_load.clamp(1, 5),
                    prerequisites,
                    l1_priors: BTreeMap::new(),
                },
            );
        }
        let all: Vec<SkillId> = skills.keys().cloned().collect();
        for info in skills.values() {
            if let Some(p) = info.prerequisites.iter().find(|p| !all.contains(p)) {
                return Err(EngineError::Invalid(format!(
                    "skills.yaml: prerequisite {p} of {} is not a skill",
                    info.id
                )));
            }
        }

        let pdir = content_dir.join("l1_profiles");
        let rd = fs::read_dir(&pdir).map_err(|source| EngineError::Io {
            path: pdir.display().to_string(),
            source,
        })?;
        let mut paths: Vec<_> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|e| e == "yaml")
                    && !p
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with('_'))
            })
            .collect();
        paths.sort();
        for path in paths {
            let doc: serde_yaml::Value = serde_yaml::from_str(&read(&path)?)
                .map_err(|e| EngineError::Parse(format!("{}: {e}", path.display())))?;
            let l1 = doc
                .get("l1")
                .and_then(|v| v.as_str())
                .ok_or_else(|| EngineError::Parse(format!("{}: no `l1`", path.display())))?
                .to_ascii_lowercase();
            let priors = profile_priors(&doc);
            for s in priors.keys() {
                let id = parse_id(s, &format!("l1_profiles/{l1}"))?;
                if !skills.contains_key(&id) {
                    return Err(EngineError::Invalid(format!(
                        "l1_profiles/{l1}: skill {s:?} is not in skills.yaml"
                    )));
                }
            }
            for info in skills.values_mut() {
                let p = priors
                    .get(&info.id.to_string())
                    .copied()
                    .unwrap_or(PRIOR_UNLISTED);
                info.l1_priors.insert(l1.clone(), p);
            }
        }
        load_population_priors(content_dir, &mut skills)?;
        Ok(Self { skills })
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

    /// Selection priority, 0.0 to 1.0: functional load / 5 times the L1
    /// weight (1.0 for a likely L1 error, down to 0.4 for a skill the profile
    /// does not list). Unknown skills have priority 0.
    pub fn priority(&self, skill: &SkillId, l1: Option<&str>) -> f32 {
        self.skills
            .get(skill)
            .map(|s| f32::from(s.functional_load) / 5.0 * l1_weight(self.prior(skill, l1)))
            .unwrap_or(0.0)
    }

    /// Display name, falling back to the skill ID.
    pub fn display_name(&self, skill: &SkillId) -> String {
        self.skills
            .get(skill)
            .map_or_else(|| skill.to_string(), |s| s.display_name.clone())
    }
}
