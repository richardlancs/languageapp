//! Content loading for the simulator: skills, item bank and L1 profiles.
//!
//! `SkillTable::load` belongs to the engine and may not be available, so the
//! simulator reads `content/skills.yaml`, `content/l1_profiles/*.yaml` and
//! `content/bank/*.jsonl` itself (same files, read-only).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use clearspeak_domain::{CefrLevel, Item, ItemKind, SkillId};
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::{SkillInfo, SkillTable};
use serde::Deserialize;
use uuid::Uuid;

/// How likely an L1 is to have trouble with a skill (from the L1 profiles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Likelihood {
    /// Rare problem.
    Low,
    /// Common problem.
    Medium,
    /// Very common problem.
    High,
}

impl Likelihood {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    /// Mean true starting ability for a skill with this likelihood.
    pub fn mean_ability(self) -> f32 {
        match self {
            Self::High => 0.35,
            Self::Medium => 0.5,
            Self::Low => 0.65,
        }
    }

    /// Prior mean the engine is given (content-derived, slightly different from the truth).
    pub fn prior(self) -> f32 {
        match self {
            Self::High => 0.4,
            Self::Medium => 0.5,
            Self::Low => 0.6,
        }
    }
}

/// Mean true ability for a skill the L1 profile does not list.
pub const UNLISTED_ABILITY: f32 = 0.82;
/// Engine prior for a skill the L1 profile does not list.
pub const UNLISTED_PRIOR: f32 = 0.7;

/// Skills, bank and L1 problem lists.
#[derive(Debug, Clone)]
pub struct World {
    /// Skill table (with L1 priors).
    pub skills: SkillTable,
    /// Item bank.
    pub bank: ItemBank,
    /// Per L1: skills that profile lists, with their likelihood.
    pub profiles: BTreeMap<String, BTreeMap<SkillId, Likelihood>>,
}

/// Errors from loading content.
#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    /// File or parse problem.
    #[error("{0}")]
    Invalid(String),
}

fn err(path: &Path, e: impl std::fmt::Display) -> ContentError {
    ContentError::Invalid(format!("{}: {e}", path.display()))
}

#[derive(Deserialize)]
struct SkillsFile {
    skills: Vec<SkillRow>,
}

#[derive(Deserialize)]
struct SkillRow {
    id: SkillId,
    #[serde(default)]
    display_name: String,
    #[serde(default = "default_load")]
    functional_load: u8,
    #[serde(default)]
    prerequisites: Vec<SkillId>,
}

fn default_load() -> u8 {
    3
}

fn profile_skills(doc: &serde_yaml::Value) -> BTreeMap<SkillId, Likelihood> {
    let mut out: BTreeMap<SkillId, Likelihood> = BTreeMap::new();
    let Some(map) = doc.as_mapping() else {
        return out;
    };
    for (_, v) in map {
        let Some(rows) = v.as_sequence() else {
            continue;
        };
        for row in rows {
            let Some(lk) = row
                .get("likelihood")
                .and_then(|x| x.as_str())
                .and_then(Likelihood::parse)
            else {
                continue;
            };
            let mut ids: Vec<&str> = Vec::new();
            if let Some(s) = row.get("skill").and_then(|x| x.as_str()) {
                ids.push(s);
            }
            if let Some(also) = row.get("also_skills").and_then(|x| x.as_sequence()) {
                ids.extend(also.iter().filter_map(|x| x.as_str()));
            }
            for id in ids {
                if let Ok(id) = id.parse::<SkillId>() {
                    let e = out.entry(id).or_insert(lk);
                    *e = (*e).max(lk);
                }
            }
        }
    }
    out
}

#[derive(Deserialize)]
struct BankRow {
    id: Uuid,
    content_id: String,
    kind: ItemKind,
    text: String,
    phones: BankPhones,
    skills: Vec<SkillId>,
    primary_skill: Option<SkillId>,
    level: CefrLevel,
    #[serde(default)]
    l1_tags: Vec<String>,
}

#[derive(Deserialize)]
struct BankPhones {
    us: String,
}

impl World {
    /// Load from a content directory (`content/`).
    pub fn load(content_dir: &Path) -> Result<Self, ContentError> {
        let path = content_dir.join("skills.yaml");
        let text = fs::read_to_string(&path).map_err(|e| err(&path, e))?;
        let file: SkillsFile = serde_yaml::from_str(&text).map_err(|e| err(&path, e))?;

        let mut profiles = BTreeMap::new();
        let dir = content_dir.join("l1_profiles");
        let entries = fs::read_dir(&dir).map_err(|e| err(&dir, e))?;
        for entry in entries {
            let p = entry.map_err(|e| err(&dir, e))?.path();
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if stem.starts_with('_') || p.extension().and_then(|e| e.to_str()) != Some("yaml") {
                continue;
            }
            let text = fs::read_to_string(&p).map_err(|e| err(&p, e))?;
            let doc: serde_yaml::Value = serde_yaml::from_str(&text).map_err(|e| err(&p, e))?;
            profiles.insert(stem.to_owned(), profile_skills(&doc));
        }

        let skills = SkillTable::new(
            file.skills
                .into_iter()
                .map(|r| {
                    let l1_priors = profiles
                        .iter()
                        .map(|(l1, prof)| {
                            let p = prof.get(&r.id).map_or(UNLISTED_PRIOR, |l| l.prior());
                            (l1.clone(), p)
                        })
                        .collect();
                    SkillInfo {
                        id: r.id,
                        display_name: r.display_name,
                        functional_load: r.functional_load,
                        prerequisites: r.prerequisites,
                        l1_priors,
                    }
                })
                .collect(),
        );

        let mut items = Vec::new();
        for name in ["words", "minimal_pairs", "sentences"] {
            let p = content_dir.join("bank").join(format!("{name}.jsonl"));
            let text = fs::read_to_string(&p).map_err(|e| err(&p, e))?;
            for (n, line) in text
                .lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
            {
                let row: BankRow = serde_json::from_str(line)
                    .map_err(|e| err(&p, format!("line {}: {e}", n + 1)))?;
                items.push(Item {
                    id: row.id,
                    content_id: row.content_id,
                    kind: row.kind,
                    text: row.text,
                    phones: row.phones.us,
                    skills: row.skills,
                    primary_skill: row.primary_skill,
                    level: row.level,
                    l1_tags: row.l1_tags,
                });
            }
        }
        Ok(Self {
            skills,
            bank: ItemBank::new(items),
            profiles,
        })
    }

    /// L1 codes with a profile.
    pub fn l1_codes(&self) -> Vec<&str> {
        self.profiles.keys().map(String::as_str).collect()
    }
}

/// A small self-contained world for tests (no files): 6 skills, 2 L1s, a word and
/// a minimal pair per skill.
pub fn tiny_world() -> World {
    let ids = [
        "phone:TH",
        "phone:R",
        "phone:V",
        "contrast:L-R",
        "contrast:TH-S",
        "phone:AE",
    ];
    let sk = |s: &str| -> SkillId { s.parse().expect("valid skill id") };
    let mut profiles: BTreeMap<String, BTreeMap<SkillId, Likelihood>> = BTreeMap::new();
    profiles.insert(
        "ja".into(),
        BTreeMap::from([
            (sk("contrast:L-R"), Likelihood::High),
            (sk("phone:TH"), Likelihood::High),
            (sk("phone:V"), Likelihood::Medium),
        ]),
    );
    profiles.insert(
        "vi".into(),
        BTreeMap::from([
            (sk("phone:TH"), Likelihood::High),
            (sk("contrast:TH-S"), Likelihood::Medium),
            (sk("phone:AE"), Likelihood::Low),
        ]),
    );
    let skills = SkillTable::new(
        ids.iter()
            .map(|id| SkillInfo {
                id: sk(id),
                display_name: (*id).to_owned(),
                functional_load: 3,
                prerequisites: Vec::new(),
                l1_priors: profiles
                    .iter()
                    .map(|(l1, p)| {
                        (
                            l1.clone(),
                            p.get(&sk(id)).map_or(UNLISTED_PRIOR, |l| l.prior()),
                        )
                    })
                    .collect(),
            })
            .collect(),
    );
    let phones = [
        "TH IH1 NG K",
        "R AY1 T",
        "V EH1 R IY0",
        "L AY1 T / R AY1 T",
        "TH IH1 NG K / S IH1 NG K",
        "AE1 P",
    ];
    let mut items = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        for (j, level) in [CefrLevel::A1, CefrLevel::B1, CefrLevel::B2]
            .into_iter()
            .enumerate()
        {
            let n = (i * 3 + j) as u128 + 1;
            items.push(Item {
                id: Uuid::from_u128(n),
                content_id: format!("tiny-{i}-{j}"),
                kind: if j == 1 {
                    ItemKind::MinimalPair
                } else {
                    ItemKind::Word
                },
                text: format!("item {i} {j}"),
                phones: phones[i].to_owned(),
                skills: vec![sk(id)],
                primary_skill: Some(sk(id)),
                level,
                l1_tags: vec!["ja".into()],
            });
        }
    }
    World {
        skills,
        bank: ItemBank::new(items),
        profiles,
    }
}
