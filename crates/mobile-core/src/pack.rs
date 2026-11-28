//! Drill packs (Phase 4 interface 1): parse the manifest, index its items and
//! check the cached reference audio.
//!
//! Reference audio is content-addressed on the device: the app stores each
//! `audio[]` entry as `<dir>/<sha256>` (lowercase hex, no extension).
//! [`load`] checks size and SHA-256 of every entry and reports the missing or
//! corrupt ones so the app can re-download them.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use clearspeak_domain::{Item, ItemKind};
use clearspeak_engine::bank::ItemBank;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::CoreError;
use crate::score::ExpectedPhones;

#[derive(Deserialize)]
struct Manifest {
    pack_id: serde_json::Value,
    version: serde_json::Value,
    #[serde(default)]
    items: Vec<serde_json::Value>,
    #[serde(default)]
    audio: Vec<AudioEntry>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    expires_at: Option<OffsetDateTime>,
}

#[derive(Deserialize)]
struct AudioEntry {
    item_id: Uuid,
    accent: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    bytes: Option<u64>,
}

/// Optional per-word phones on a pack item (the bank's `words` field). The
/// frozen manifest carries plain `Item`s; when a backend adds this, the device
/// scores exactly the server's expected phones without a lexicon.
#[derive(Deserialize, Default)]
struct ItemWords {
    #[serde(default)]
    words: Vec<BankWord>,
}

#[derive(Deserialize)]
struct BankWord {
    word: String,
    #[serde(default)]
    us: Option<String>,
    #[serde(default)]
    uk: Option<String>,
}

/// One cached reference recording.
#[derive(Debug, Clone)]
pub(crate) struct AudioRef {
    pub item_id: Uuid,
    pub accent: String,
    pub path: PathBuf,
    pub ok: bool,
}

/// A loaded pack.
#[derive(Debug)]
pub(crate) struct Pack {
    pub id: String,
    pub version: String,
    pub bank: ItemBank,
    /// Expected phones per item (from `words`, or derived from `phones`), when known.
    pub expected: HashMap<Uuid, Vec<ExpectedPhones>>,
    pub audio: Vec<AudioRef>,
}

/// Summary returned by `MobileCore::load_pack`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PackInfo {
    /// `pack_id` from the manifest.
    pub pack_id: String,
    /// `version` from the manifest (as a string).
    pub version: String,
    /// Number of items.
    pub items: u32,
    /// Reference recordings present with the right size and SHA-256.
    pub audio_ok: u32,
    /// Item ids whose reference audio is missing or corrupt under `dir`.
    pub missing_audio: Vec<String>,
    /// True when `expires_at` has passed (the pack still works offline; refresh when online).
    pub expired: bool,
}

fn json_str(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn file_ok(path: &Path, sha256: &str, bytes: Option<u64>) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    if let (Some(n), Ok(meta)) = (bytes, f.metadata())
        && meta.len() != n
    {
        return false;
    }
    if sha256.is_empty() {
        return true;
    }
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    hex.eq_ignore_ascii_case(sha256)
}

/// Per-word phones the device can take from the item alone: the bank `words`
/// field (for `accent`, falling back to `us`), else a single-word item's
/// `phones`, else `/`-separated `phones` with one part per word (minimal pairs).
fn expected_for(item: &Item, words: &[BankWord], accent: &str) -> Option<Vec<ExpectedPhones>> {
    if !words.is_empty() {
        let out: Vec<ExpectedPhones> = words
            .iter()
            .filter_map(|w| {
                let p = if accent == "uk" {
                    w.uk.as_deref().or(w.us.as_deref())
                } else {
                    w.us.as_deref()
                }?;
                Some(ExpectedPhones {
                    text: w.word.clone(),
                    phones: p.split_whitespace().map(str::to_owned).collect(),
                })
            })
            .collect();
        if out.len() == words.len() {
            return Some(out);
        }
    }
    let text_words = clearspeak_speech::text::tokenize(&item.text);
    let parts: Vec<&str> = item
        .phones
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let fits = match item.kind {
        ItemKind::Word | ItemKind::Perception => text_words.len() == 1 && parts.len() == 1,
        _ => parts.len() > 1 && parts.len() == text_words.len(),
    };
    fits.then(|| {
        text_words
            .iter()
            .zip(&parts)
            .map(|(w, p)| ExpectedPhones {
                text: w.text.clone(),
                phones: p.split_whitespace().map(str::to_owned).collect(),
            })
            .collect()
    })
}

/// Parse a manifest and check its audio under `dir`.
pub(crate) fn load(manifest_json: &str, dir: &Path, accent: &str) -> Result<(Pack, PackInfo), CoreError> {
    let bad = |reason: String| CoreError::Pack { reason };
    let m: Manifest =
        serde_json::from_str(manifest_json).map_err(|e| bad(format!("manifest: {e}")))?;
    let mut items = Vec::with_capacity(m.items.len());
    let mut expected = HashMap::new();
    for (i, v) in m.items.iter().enumerate() {
        let item: Item =
            serde_json::from_value(v.clone()).map_err(|e| bad(format!("items[{i}]: {e}")))?;
        let words: ItemWords = serde_json::from_value(v.clone()).unwrap_or_default();
        if let Some(e) = expected_for(&item, &words.words, accent) {
            expected.insert(item.id, e);
        }
        items.push(item);
    }
    let bank = ItemBank::new(items);
    for a in &m.audio {
        if bank.get(a.item_id).is_none() {
            return Err(bad(format!("audio entry for unknown item {}", a.item_id)));
        }
    }
    let audio: Vec<AudioRef> = m
        .audio
        .iter()
        .map(|a| {
            let path = dir.join(a.sha256.to_ascii_lowercase());
            AudioRef {
                item_id: a.item_id,
                accent: a.accent.clone(),
                ok: !a.sha256.is_empty() && file_ok(&path, &a.sha256, a.bytes),
                path,
            }
        })
        .collect();
    let mut missing: Vec<String> = audio
        .iter()
        .filter(|a| !a.ok)
        .map(|a| a.item_id.to_string())
        .collect();
    missing.dedup();
    let info = PackInfo {
        pack_id: json_str(&m.pack_id),
        version: json_str(&m.version),
        items: bank.len() as u32,
        audio_ok: audio.iter().filter(|a| a.ok).count() as u32,
        missing_audio: missing,
        expired: m
            .expires_at
            .is_some_and(|t| t <= OffsetDateTime::now_utc()),
    };
    Ok((
        Pack {
            id: info.pack_id.clone(),
            version: info.version.clone(),
            bank,
            expected,
            audio,
        },
        info,
    ))
}
