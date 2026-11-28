//! Loading and validating the content files the composer needs.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use clearspeak_domain::{Phoneme, PhonemeKind, SkillId};
use serde::Deserialize;

use crate::EngineError;

/// Where in the word an L1 entry applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ctx {
    Any,
    Onset,
    Coda,
    Cluster,
    OnsetCluster,
    CodaCluster,
    Intervocalic,
    WordInitial,
    WordFinal,
    BeforeIy,
    BeforeUw,
    BeforeSCluster,
    /// A context we cannot determine from a `ScoringResult` (stress, function words).
    Unknown,
}

impl Ctx {
    fn parse(s: &str) -> Ctx {
        match s {
            "any" => Ctx::Any,
            "onset" => Ctx::Onset,
            "coda" => Ctx::Coda,
            "cluster" => Ctx::Cluster,
            "onset_cluster" => Ctx::OnsetCluster,
            "coda_cluster" => Ctx::CodaCluster,
            "intervocalic" => Ctx::Intervocalic,
            "word_initial" => Ctx::WordInitial,
            "word_final" => Ctx::WordFinal,
            "before_IY" => Ctx::BeforeIy,
            "before_UW" => Ctx::BeforeUw,
            "before_s_cluster" => Ctx::BeforeSCluster,
            _ => Ctx::Unknown,
        }
    }
}

/// Likelihood of an L1 error, used as a ranking weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Likelihood {
    Low,
    Medium,
    High,
}

impl Likelihood {
    fn parse(s: &str) -> Likelihood {
        match s {
            "high" => Likelihood::High,
            "medium" => Likelihood::Medium,
            _ => Likelihood::Low,
        }
    }
}

/// One L1 profile entry, normalised across substitutions, mergers, deletions,
/// insertions and distortions.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    /// Expected phone(s). Mergers list both members of the pair.
    pub targets: Vec<Phoneme>,
    /// Produced phones that match (substitutions, mergers, insertions).
    pub produced: Vec<Phoneme>,
    pub ctx: Ctx,
    pub likelihood: Likelihood,
    pub skill: SkillId,
    pub also_skills: Vec<SkillId>,
    pub note: Option<String>,
}

/// A parsed L1 profile.
#[derive(Debug, Clone, Default)]
pub(crate) struct Profile {
    pub name: String,
    pub substitutions: Vec<Entry>,
    pub deletions: Vec<Entry>,
    pub insertions: Vec<Entry>,
    pub distortions: Vec<Entry>,
}

/// Articulatory data for one phone.
#[derive(Debug, Clone)]
pub(crate) struct PhoneInfo {
    pub ipa: String,
    pub vowel: bool,
    pub place: Option<String>,
    pub manner: Option<String>,
    pub voiced: Option<bool>,
    pub height: Option<u8>,
    pub backness: Option<u8>,
    pub rounded: Option<bool>,
    pub diphthong: bool,
    pub tense: Option<bool>,
}

#[derive(Deserialize)]
struct SkillsFile {
    skills: Vec<SkillRow>,
}

#[derive(Deserialize)]
struct SkillRow {
    id: String,
    functional_load: u8,
}

#[derive(Deserialize)]
struct RawEntry {
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    pair: Option<Vec<String>>,
    #[serde(default)]
    replacements: Vec<String>,
    #[serde(default)]
    inserted: Vec<String>,
    #[serde(default)]
    context: Option<String>,
    likelihood: String,
    skill: String,
    #[serde(default)]
    also_skills: Vec<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct RawProfile {
    l1: String,
    name: String,
    #[serde(default)]
    substitutions: Vec<RawEntry>,
    #[serde(default)]
    vowel_mergers: Vec<RawEntry>,
    #[serde(default)]
    deletions: Vec<RawEntry>,
    #[serde(default)]
    insertions: Vec<RawEntry>,
    #[serde(default)]
    distortions: Vec<RawEntry>,
}

#[derive(Deserialize)]
struct RawTemplates {
    lang: String,
    strings: serde_yaml::Value,
}

#[derive(Deserialize)]
struct PhonemesFile {
    phonemes: Vec<RawPhone>,
}

#[derive(Deserialize)]
struct RawPhone {
    arpabet: String,
    ipa_us: String,
    features: serde_json::Value,
}

fn read(path: &Path) -> Result<String, EngineError> {
    fs::read_to_string(path).map_err(|source| EngineError::Io {
        path: path.display().to_string(),
        source,
    })
}

fn phone(s: &str, what: &str) -> Result<Phoneme, EngineError> {
    s.parse()
        .map_err(|_| EngineError::Invalid(format!("{what}: unknown phone {s:?}")))
}

fn skill_id(s: &str, skills: &HashMap<SkillId, u8>, what: &str) -> Result<SkillId, EngineError> {
    let id: SkillId = s
        .parse()
        .map_err(|_| EngineError::Invalid(format!("{what}: bad skill id {s:?}")))?;
    if !skills.contains_key(&id) {
        return Err(EngineError::Invalid(format!(
            "{what}: skill {s:?} is not in skills.yaml"
        )));
    }
    Ok(id)
}

pub(crate) fn load_skills(dir: &Path) -> Result<HashMap<SkillId, u8>, EngineError> {
    let path = dir.join("skills.yaml");
    let file: SkillsFile = serde_yaml::from_str(&read(&path)?)
        .map_err(|e| EngineError::Parse(format!("{}: {e}", path.display())))?;
    let mut out = HashMap::new();
    for row in file.skills {
        let id: SkillId = row
            .id
            .parse()
            .map_err(|_| EngineError::Invalid(format!("skills.yaml: bad id {:?}", row.id)))?;
        out.insert(id, row.functional_load);
    }
    Ok(out)
}

fn rank_height(h: &str) -> Option<u8> {
    Some(match h {
        "close" => 0,
        "near-close" => 1,
        "close-mid" => 2,
        "open-mid" => 3,
        "near-open" => 4,
        "open" => 5,
        _ => return None,
    })
}

fn rank_backness(b: &str) -> Option<u8> {
    Some(match b {
        "front" => 0,
        "central" => 1,
        "back" => 2,
        _ => return None,
    })
}

pub(crate) fn load_phones(dir: &Path) -> Result<HashMap<Phoneme, PhoneInfo>, EngineError> {
    let path = dir.join("phonemes.json");
    let file: PhonemesFile = serde_json::from_str(&read(&path)?)
        .map_err(|e| EngineError::Parse(format!("{}: {e}", path.display())))?;
    let mut out = HashMap::new();
    for p in file.phonemes {
        let ph = phone(&p.arpabet, "phonemes.json")?;
        let f = &p.features;
        let s = |k: &str| f.get(k).and_then(|v| v.as_str());
        let b = |k: &str| f.get(k).and_then(serde_json::Value::as_bool);
        out.insert(
            ph,
            PhoneInfo {
                ipa: p.ipa_us,
                vowel: ph.kind() == PhonemeKind::Vowel,
                place: s("place").map(str::to_owned),
                manner: s("manner").map(str::to_owned),
                voiced: b("voiced"),
                height: s("height").and_then(rank_height),
                backness: s("backness").and_then(rank_backness),
                rounded: b("rounded"),
                diphthong: s("kind") == Some("diphthong"),
                tense: s("tenseness").map(|t| t == "tense"),
            },
        );
    }
    for ph in Phoneme::ALL {
        if !out.contains_key(&ph) {
            return Err(EngineError::Invalid(format!(
                "phonemes.json has no entry for {ph}"
            )));
        }
    }
    Ok(out)
}

fn convert(
    raw: RawEntry,
    skills: &HashMap<SkillId, u8>,
    what: &str,
    use_description: bool,
) -> Result<Entry, EngineError> {
    let mut targets = Vec::new();
    if let Some(t) = &raw.target {
        targets.push(phone(t, what)?);
    }
    if let Some(pair) = &raw.pair {
        for p in pair {
            targets.push(phone(p, what)?);
        }
    }
    let produced = raw
        .replacements
        .iter()
        .chain(raw.inserted.iter())
        .map(|p| phone(p, what))
        .collect::<Result<Vec<_>, _>>()?;
    let also_skills = raw
        .also_skills
        .iter()
        .map(|s| skill_id(s, skills, what))
        .collect::<Result<Vec<_>, _>>()?;
    let note = if use_description {
        match (raw.description, raw.note) {
            (Some(d), Some(n)) => Some(format!("{} {n}", d.trim_end_matches('.').to_owned() + ".")),
            (d, n) => d.or(n),
        }
        .map(|s| s.trim().to_owned())
    } else {
        raw.note
    };
    Ok(Entry {
        targets,
        produced,
        ctx: Ctx::parse(raw.context.as_deref().unwrap_or("any")),
        likelihood: Likelihood::parse(&raw.likelihood),
        skill: skill_id(&raw.skill, skills, what)?,
        also_skills,
        note,
    })
}

pub(crate) fn load_profiles(
    dir: &Path,
    skills: &HashMap<SkillId, u8>,
) -> Result<HashMap<String, Profile>, EngineError> {
    let pdir = dir.join("l1_profiles");
    let mut out = HashMap::new();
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
        let raw: RawProfile = serde_yaml::from_str(&read(&path)?)
            .map_err(|e| EngineError::Parse(format!("{}: {e}", path.display())))?;
        let what = format!("l1_profiles/{}", raw.l1);
        let mut profile = Profile {
            name: raw.name,
            ..Profile::default()
        };
        for e in raw.substitutions {
            profile
                .substitutions
                .push(convert(e, skills, &what, false)?);
        }
        for e in raw.vowel_mergers {
            // A merger is symmetric: either member may be said for the other.
            let mut entry = convert(e, skills, &what, false)?;
            entry.produced = entry.targets.clone();
            profile.substitutions.push(entry);
        }
        for e in raw.deletions {
            profile.deletions.push(convert(e, skills, &what, false)?);
        }
        for e in raw.insertions {
            profile.insertions.push(convert(e, skills, &what, false)?);
        }
        for e in raw.distortions {
            profile.distortions.push(convert(e, skills, &what, true)?);
        }
        out.insert(raw.l1.to_ascii_lowercase(), profile);
    }
    Ok(out)
}

fn flatten(prefix: &str, v: &serde_yaml::Value, out: &mut HashMap<String, String>) {
    use serde_yaml::Value;
    match v {
        Value::Mapping(m) => {
            for (k, val) in m {
                let key = match k {
                    Value::String(s) => s.clone(),
                    Value::Bool(b) => b.to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                let full = if prefix.is_empty() {
                    key
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&full, val, out);
            }
        }
        Value::String(s) => {
            out.insert(prefix.to_owned(), s.clone());
        }
        _ => {}
    }
}

/// Load every `*.yaml` in `feedback/` into `lang -> flat key -> text`.
pub(crate) fn load_templates(
    dir: &Path,
) -> Result<HashMap<String, HashMap<String, String>>, EngineError> {
    let fdir = dir.join("feedback");
    let rd = fs::read_dir(&fdir).map_err(|source| EngineError::Io {
        path: fdir.display().to_string(),
        source,
    })?;
    let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
    for entry in rd.filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "yaml") {
            continue;
        }
        let raw: RawTemplates = serde_yaml::from_str(&read(&path)?)
            .map_err(|e| EngineError::Parse(format!("{}: {e}", path.display())))?;
        let mut flat = HashMap::new();
        flatten("", &raw.strings, &mut flat);
        out.insert(raw.lang.to_ascii_lowercase(), flat);
    }
    if !out.contains_key("en") {
        return Err(EngineError::Invalid(
            "feedback/en.yaml is required (fallback language)".to_owned(),
        ));
    }
    Ok(out)
}
