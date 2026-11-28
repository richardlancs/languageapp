//! Reading and checking the content bank files and the audio manifest.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use clearspeak_domain::{SkillId, parse_transcription};
use serde::Deserialize;
use uuid::Uuid;

/// One item as written by `content/tools/build_bank.py`. Only the fields the database stores are required.
#[derive(Debug, Clone, Deserialize)]
pub struct BankItem {
    /// Stable content ID (`items.content_id`).
    pub content_id: String,
    /// Stable UUID (`items.id`), uuid5 of the content ID.
    pub id: Uuid,
    /// `minimal_pair`, `word`, `phrase`, `sentence` or `perception`.
    pub kind: String,
    /// Text shown to the learner.
    pub text: String,
    /// Phones for both accents. US goes into `items.phones`.
    pub phones: BankPhones,
    /// Primary skill.
    pub primary_skill: String,
    /// All skills.
    pub skills: Vec<String>,
    /// L1 tags.
    pub l1_tags: Vec<String>,
    /// CEFR level.
    pub level: String,
    /// Per-word transcriptions.
    #[serde(default)]
    pub words: Vec<BankWord>,
    /// Phones the item drills.
    #[serde(default)]
    pub target_phonemes: Vec<String>,
    /// Minimal pairs and perception items: `{words, contrast: {a, b, position}}`.
    #[serde(default)]
    pub pair: Option<BankPair>,
    /// Phase 2 fields (interface 10): `review_status`, `sentence_stress`, `nuclear_stress`, `lexical_stress`,
    /// `connected_speech`, `choices`, `answer_index`. Merged into `items.meta`.
    #[serde(rename = "meta", default)]
    pub extra_meta: Option<serde_json::Map<String, serde_json::Value>>,
}

/// One word of an item with its transcriptions.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct BankWord {
    /// The word.
    pub word: String,
    /// US phones.
    pub us: String,
    /// UK phones.
    pub uk: String,
    /// Whether the UK phones are rule-derived and unreviewed.
    #[serde(default)]
    pub uk_needs_review: bool,
}

/// Minimal-pair details.
#[derive(Debug, Clone, Deserialize)]
pub struct BankPair {
    /// The contrast, for example `{"a": "TH", "b": "S", "position": "onset"}`.
    pub contrast: serde_json::Value,
}

impl BankItem {
    /// The `items.meta` document: `target_phonemes`, `contrast` (pairs only), `uk_needs_review`, per-word `words`
    /// and the Phase 2 fields of the bank item's `meta` object.
    pub fn meta(&self) -> serde_json::Value {
        let mut m = serde_json::json!({
            "target_phonemes": self.target_phonemes,
            "uk_needs_review": self.words.iter().any(|w| w.uk_needs_review),
            "words": self.words.iter().map(|w| serde_json::json!({"word": w.word, "us": w.us, "uk": w.uk})).collect::<Vec<_>>(),
        });
        if let Some(p) = &self.pair {
            m["contrast"] = p.contrast.clone();
        }
        if let (Some(extra), Some(obj)) = (&self.extra_meta, m.as_object_mut()) {
            for (k, v) in extra {
                obj.insert(k.clone(), v.clone());
            }
        }
        m
    }

    /// `items.stress_marks`: the word indices that carry sentence stress, for sentence-stress items.
    pub fn stress_marks(&self) -> Option<serde_json::Value> {
        self.extra_meta
            .as_ref()
            .and_then(|m| m.get("sentence_stress"))
            .cloned()
    }
}

/// Transcriptions per accent.
#[derive(Debug, Clone, Deserialize)]
pub struct BankPhones {
    /// General American.
    pub us: String,
    /// RP (rule-derived, needs review).
    pub uk: String,
}

/// One reference-audio clip from `manifest.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct AudioEntry {
    /// Content ID of the item.
    pub content_id: String,
    /// `us` or `uk`.
    pub accent: String,
    /// Voice label, for example `say:Samantha`.
    pub voice: String,
    /// Path relative to the manifest directory.
    pub file: String,
    /// Object key in the reference bucket.
    pub storage_key: String,
    /// MIME type.
    pub mime_type: String,
    /// Duration in milliseconds.
    pub duration_ms: i32,
    /// Sample rate.
    pub sample_rate_hz: i32,
    /// `tts` or `human`.
    pub source: String,
}

#[derive(Deserialize)]
struct Manifest {
    entries: Vec<AudioEntry>,
}

const BANK_FILES: [&str; 5] = [
    "minimal_pairs.jsonl",
    "words.jsonl",
    "sentences.jsonl",
    "phrases.jsonl",
    "perception.jsonl",
];

const KINDS: [&str; 6] = [
    "minimal_pair",
    "word",
    "phrase",
    "sentence",
    "perception",
    "prompt",
];

/// Load and validate every item in the bank directory.
pub fn load_bank(dir: &Path) -> Result<Vec<BankItem>> {
    let mut items = Vec::new();
    for f in BANK_FILES {
        let path = dir.join(f);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        for (n, line) in text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
        {
            let item: BankItem = serde_json::from_str(line)
                .with_context(|| format!("{}:{}", path.display(), n + 1))?;
            check_item(&item)
                .with_context(|| format!("{}:{} ({})", path.display(), n + 1, item.content_id))?;
            items.push(item);
        }
    }
    let mut ids: Vec<&str> = items.iter().map(|i| i.content_id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    ensure!(ids.len() == items.len(), "duplicate content_id in the bank");
    Ok(items)
}

/// Tasks a prompt item may carry in `meta.task` (the free-speech tasks that have a catalogue item).
const PROMPT_TASKS: [&str; 3] = ["picture_description", "open_question", "interview_answer"];

#[derive(Deserialize)]
struct PromptRow {
    content_id: String,
    id: Uuid,
    text: String,
    level: String,
    l1_tags: Vec<String>,
    meta: serde_json::Map<String, serde_json::Value>,
}

/// Load `content/prompts/prompts.jsonl` (free-speech prompts, built by `content/tools/build_prompts.py`) as items
/// of kind `prompt`: no phones, no skills. A missing file is an empty list.
pub fn load_prompts(dir: &Path) -> Result<Vec<BankItem>> {
    let path = dir.join("prompts.jsonl");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut items = Vec::new();
    for (n, line) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let r: PromptRow =
            serde_json::from_str(line).with_context(|| format!("{}:{}", path.display(), n + 1))?;
        let item = BankItem {
            content_id: r.content_id,
            id: r.id,
            kind: "prompt".into(),
            text: r.text,
            phones: BankPhones {
                us: String::new(),
                uk: String::new(),
            },
            primary_skill: String::new(),
            skills: Vec::new(),
            l1_tags: r.l1_tags,
            level: r.level,
            words: Vec::new(),
            target_phonemes: Vec::new(),
            pair: None,
            extra_meta: Some(r.meta),
        };
        check_item(&item)
            .with_context(|| format!("{}:{} ({})", path.display(), n + 1, item.content_id))?;
        items.push(item);
    }
    let mut ids: Vec<&str> = items.iter().map(|i| i.content_id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    ensure!(ids.len() == items.len(), "duplicate content_id in prompts");
    Ok(items)
}

/// Structural checks that mirror the database constraints and the domain types.
pub fn check_item(item: &BankItem) -> Result<()> {
    ensure!(
        !item.content_id.is_empty()
            && item
                .content_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "bad content_id"
    );
    ensure!(
        KINDS.contains(&item.kind.as_str()),
        "bad kind {}",
        item.kind
    );
    ensure!(
        (1..=2000).contains(&item.text.chars().count()),
        "bad text length"
    );
    if item.kind == "prompt" {
        let m = item.extra_meta.as_ref().context("prompt items need meta")?;
        ensure!(
            m.get("task")
                .and_then(|t| t.as_str())
                .is_some_and(|t| PROMPT_TASKS.contains(&t)),
            "prompt items need a valid meta.task"
        );
        ensure!(
            ["A1", "A2", "B1", "B2", "C1", "C2"].contains(&item.level.as_str()),
            "bad level"
        );
        return Ok(());
    }
    for (accent, phones) in [("us", &item.phones.us), ("uk", &item.phones.uk)] {
        for half in phones.split(" / ") {
            let toks =
                parse_transcription(half).map_err(|e| anyhow::anyhow!("{accent} phones: {e}"))?;
            ensure!(!toks.is_empty(), "{accent} phones: empty transcription");
            for t in &toks {
                // The bank convention (content/README.md): every vowel carries a stress digit.
                ensure!(
                    t.phoneme.is_vowel() == t.stress.is_some(),
                    "{accent} phones: {:?} needs {} stress digit",
                    t.phoneme,
                    if t.phoneme.is_vowel() { "a" } else { "no" }
                );
            }
        }
    }
    check_meta(item)?;
    for s in &item.skills {
        s.parse::<SkillId>()
            .map_err(|e| anyhow::anyhow!("skill {s}: {e}"))?;
    }
    ensure!(
        item.skills.contains(&item.primary_skill),
        "primary_skill not in skills"
    );
    ensure!(
        ["A1", "A2", "B1", "B2", "C1", "C2"].contains(&item.level.as_str()),
        "bad level"
    );
    for l in &item.l1_tags {
        ensure!(
            l.len() >= 2 && l.len() <= 3 && l.bytes().all(|b| b.is_ascii_lowercase()),
            "bad l1 tag {l}"
        );
    }
    Ok(())
}

/// Checks of the Phase 2 `meta` fields: indices in range, connected-speech phones valid, perception choices consistent.
fn check_meta(item: &BankItem) -> Result<()> {
    let empty = serde_json::Map::new();
    let m = item.extra_meta.as_ref().unwrap_or(&empty);
    let n_words = item.words.len() as u64;
    if let Some(ss) = m.get("sentence_stress") {
        let arr = ss.as_array().context("sentence_stress must be an array")?;
        for i in arr {
            ensure!(
                i.as_u64().is_some_and(|i| i < n_words),
                "sentence_stress index out of range"
            );
        }
        ensure!(
            m.get("nuclear_stress").is_some_and(|n| arr.contains(n)),
            "nuclear_stress must be one of sentence_stress"
        );
    }
    if let Some(cs) = m.get("connected_speech") {
        let phones = cs["expected_phones"]["us"]
            .as_str()
            .context("connected_speech.expected_phones.us is required")?;
        let toks = parse_transcription(phones)
            .map_err(|e| anyhow::anyhow!("connected_speech expected phones: {e}"))?;
        ensure!(
            !toks.is_empty(),
            "connected_speech expected phones are empty"
        );
        for t in &toks {
            ensure!(
                t.phoneme.is_vowel() == t.stress.is_some(),
                "connected_speech expected phones: bad stress digit on {:?}",
                t.phoneme
            );
        }
    }
    if item.kind == "perception" {
        let choices = m
            .get("choices")
            .and_then(|c| c.as_array())
            .context("perception items need meta.choices")?;
        let answer = m
            .get("answer_index")
            .and_then(|a| a.as_u64())
            .context("perception items need meta.answer_index")? as usize;
        ensure!(
            choices.len() >= 2 && answer < choices.len(),
            "bad perception choices"
        );
        ensure!(
            choices[answer].as_str() == Some(item.text.as_str()),
            "the answer choice must be the played word"
        );
    }
    Ok(())
}

/// Load the audio manifest and check its entries against the bank. Every item must have US and UK audio.
pub fn load_manifest(path: &Path, items: &[BankItem]) -> Result<Vec<AudioEntry>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let m: Manifest =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let known: std::collections::HashSet<&str> =
        items.iter().map(|i| i.content_id.as_str()).collect();
    for e in &m.entries {
        ensure!(
            known.contains(e.content_id.as_str()),
            "manifest entry for unknown item {}",
            e.content_id
        );
        ensure!(
            e.accent == "us" || e.accent == "uk",
            "bad accent {}",
            e.accent
        );
        ensure!(
            e.duration_ms > 0 && e.sample_rate_hz > 0,
            "bad duration/rate for {}",
            e.content_id
        );
        ensure!(e.voice.len() <= 64, "voice too long");
        ensure!(e.source == "tts" || e.source == "human", "bad source");
    }
    let have: std::collections::HashSet<(&str, &str)> = m
        .entries
        .iter()
        .map(|e| (e.content_id.as_str(), e.accent.as_str()))
        .collect();
    for i in items {
        for a in ["us", "uk"] {
            if !have.contains(&(i.content_id.as_str(), a)) {
                bail!(
                    "item {} has no {a} reference audio in the manifest",
                    i.content_id
                );
            }
        }
    }
    Ok(m.entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(phones_us: &str) -> BankItem {
        BankItem {
            content_id: "mp-think-sink".into(),
            id: Uuid::nil(),
            kind: "minimal_pair".into(),
            text: "think / sink".into(),
            phones: BankPhones {
                us: phones_us.into(),
                uk: "TH IH1 NG K / S IH1 NG K".into(),
            },
            primary_skill: "contrast:TH-S".into(),
            skills: vec!["contrast:TH-S".into(), "phone:TH".into()],
            l1_tags: vec!["zh".into()],
            level: "A2".into(),
            words: vec![],
            target_phonemes: vec!["TH".into(), "S".into()],
            pair: None,
            extra_meta: None,
        }
    }

    #[test]
    fn meta_carries_targets_contrast_and_review_flag() {
        let mut it = item("TH IH1 NG K / S IH1 NG K");
        it.words = vec![BankWord {
            word: "think".into(),
            us: "TH IH1 NG K".into(),
            uk: "TH IH1 NG K".into(),
            uk_needs_review: true,
        }];
        it.pair = Some(BankPair {
            contrast: serde_json::json!({"a": "TH", "b": "S", "position": "onset"}),
        });
        let m = it.meta();
        assert_eq!(m["target_phonemes"], serde_json::json!(["TH", "S"]));
        assert_eq!(m["contrast"]["a"], "TH");
        assert_eq!(m["uk_needs_review"], true);
        assert_eq!(m["words"][0]["us"], "TH IH1 NG K");
    }

    #[test]
    fn accepts_a_good_item() {
        check_item(&item("TH IH1 NG K / S IH1 NG K")).unwrap();
    }

    #[test]
    fn rejects_bad_phones() {
        assert!(
            check_item(&item("TH IH NG K / S IH1 NG K")).is_err(),
            "vowel without stress"
        );
        assert!(
            check_item(&item("XX IH1 NG K / S IH1 NG K")).is_err(),
            "unknown phone"
        );
    }

    #[test]
    fn phase2_meta_is_merged_and_checked() {
        let mut it = item("TH IH1 NG K / S IH1 NG K");
        it.kind = "sentence".into();
        it.words = vec![BankWord {
            word: "think".into(),
            us: "TH IH1 NG K".into(),
            uk: "TH IH1 NG K".into(),
            uk_needs_review: true,
        }];
        it.extra_meta = serde_json::json!({
            "review_status": "pending",
            "sentence_stress": [0],
            "nuclear_stress": 0,
            "connected_speech": {"types": ["reduction"], "expected_phones": {"us": "G AH1 N AH0"}}
        })
        .as_object()
        .cloned();
        check_item(&it).unwrap();
        let m = it.meta();
        assert_eq!(m["review_status"], "pending");
        assert_eq!(
            m["connected_speech"]["expected_phones"]["us"],
            "G AH1 N AH0"
        );
        assert_eq!(it.stress_marks(), Some(serde_json::json!([0])));
        let mut bad = it.clone();
        bad.extra_meta
            .as_mut()
            .unwrap()
            .insert("sentence_stress".into(), serde_json::json!([3]));
        assert!(check_item(&bad).is_err(), "index out of range");
        let mut bad = it.clone();
        bad.extra_meta.as_mut().unwrap().insert(
            "connected_speech".into(),
            serde_json::json!({"expected_phones": {"us": "G AH N"}}),
        );
        assert!(check_item(&bad).is_err(), "vowel without digit");
    }

    #[test]
    fn perception_needs_consistent_choices() {
        let mut it = item("S IH1 NG K");
        it.kind = "perception".into();
        it.text = "sink".into();
        it.extra_meta = serde_json::json!({"choices": ["think", "sink"], "answer_index": 1})
            .as_object()
            .cloned();
        check_item(&it).unwrap();
        it.extra_meta = serde_json::json!({"choices": ["think", "sink"], "answer_index": 0})
            .as_object()
            .cloned();
        assert!(check_item(&it).is_err());
        it.extra_meta = None;
        assert!(check_item(&it).is_err());
    }

    #[test]
    fn the_committed_bank_loads() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/bank");
        let items = load_bank(&dir).unwrap();
        assert!(items.len() >= 3000, "{} items", items.len());
        let n = |k: &str| items.iter().filter(|i| i.kind == k).count();
        assert!(n("minimal_pair") >= 300 && n("word") >= 300 && n("sentence") >= 200);
        assert!(n("phrase") > 0 && n("perception") > 0);
        assert!(items.iter().any(|i| i.stress_marks().is_some()));
    }
}
