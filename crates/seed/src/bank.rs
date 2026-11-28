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
    /// `minimal_pair`, `word` or `sentence`.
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
    /// Minimal pairs: `{words, contrast: {a, b, position}}`.
    #[serde(default)]
    pub pair: Option<BankPair>,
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
    /// The `items.meta` document: `target_phonemes`, `contrast` (pairs only),
    /// `uk_needs_review` and per-word `words`.
    pub fn meta(&self) -> serde_json::Value {
        let mut m = serde_json::json!({
            "target_phonemes": self.target_phonemes,
            "uk_needs_review": self.words.iter().any(|w| w.uk_needs_review),
            "words": self.words.iter().map(|w| serde_json::json!({"word": w.word, "us": w.us, "uk": w.uk})).collect::<Vec<_>>(),
        });
        if let Some(p) = &self.pair {
            m["contrast"] = p.contrast.clone();
        }
        m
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

const BANK_FILES: [&str; 3] = ["minimal_pairs.jsonl", "words.jsonl", "sentences.jsonl"];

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
        ["minimal_pair", "word", "sentence"].contains(&item.kind.as_str()),
        "bad kind {}",
        item.kind
    );
    ensure!(
        (1..=2000).contains(&item.text.chars().count()),
        "bad text length"
    );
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
    fn the_committed_bank_loads() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/bank");
        let items = load_bank(&dir).unwrap();
        assert_eq!(items.len(), 800);
        assert_eq!(
            items.iter().filter(|i| i.kind == "minimal_pair").count(),
            300
        );
        assert_eq!(items.iter().filter(|i| i.kind == "word").count(), 300);
        assert_eq!(items.iter().filter(|i| i.kind == "sentence").count(), 200);
    }
}
