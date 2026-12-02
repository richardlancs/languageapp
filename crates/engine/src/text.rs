//! Template catalog: key-based text with fallback to English.

use std::collections::HashMap;

use clearspeak_domain::Phoneme;

use crate::EngineError;
use crate::load::PhoneInfo;

const FALLBACK: &str = "en";

/// `lang -> flat key -> text`.
#[derive(Debug)]
pub(crate) struct Catalog {
    langs: HashMap<String, HashMap<String, String>>,
}

/// `"en-US"` / `"zh_CN"` -> `"en"` / `"zh"`.
pub(crate) fn primary_tag(code: &str) -> String {
    code.split(['-', '_'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

const REQUIRED: &[&str] = &[
    "error.substitution",
    "error.substitution_unknown",
    "error.deletion",
    "error.insertion",
    "error.insertion_unknown",
    "error.distortion",
    "error.accented",
    "l1.lead",
    "l1.generic",
    "context.deletion_coda",
    "context.deletion_cluster",
    "context.insertion",
    "positive.close",
    "tip.how",
    "tip.compared",
    "merged.more",
    "positive.perfect",
    "positive.good",
    "positive.try_again",
    "positive.keep_going",
    "hint.place",
    "hint.manner",
    "hint.voicing",
    "hint.height_up",
    "hint.height_down",
    "hint.backness_front",
    "hint.backness_back",
    "hint.rounded",
    "hint.unrounded",
    "hint.glide",
    "hint.steady",
    "hint.tense",
    "hint.lax",
    "hint.join",
    "voicing.voiced",
    "voicing.voiceless",
];

impl Catalog {
    pub(crate) fn new(langs: HashMap<String, HashMap<String, String>>) -> Self {
        Self { langs }
    }

    /// Choose the template language: the requested one if loaded, else English.
    pub(crate) fn pick(&self, ui_lang: &str) -> &str {
        // Full tag first (`zh-Hans` -> `zh-hans`), then the primary subtag.
        let full = ui_lang.trim().replace('_', "-").to_ascii_lowercase();
        let tag = primary_tag(ui_lang);
        self.langs
            .get_key_value(&full)
            .or_else(|| self.langs.get_key_value(&tag))
            .map_or(FALLBACK, |(k, _)| k.as_str())
    }

    /// Text for `key` in `lang`, falling back to English, then to "".
    pub(crate) fn get(&self, lang: &str, key: &str) -> &str {
        self.langs
            .get(lang)
            .and_then(|m| m.get(key))
            .or_else(|| self.langs.get(FALLBACK).and_then(|m| m.get(key)))
            .map_or("", String::as_str)
    }

    pub(crate) fn has_en(&self, key: &str) -> bool {
        self.langs
            .get(FALLBACK)
            .is_some_and(|m| m.contains_key(key))
    }

    /// Check that the English templates cover everything the composer asks for.
    pub(crate) fn validate(&self, phones: &HashMap<Phoneme, PhoneInfo>) -> Result<(), EngineError> {
        let mut missing: Vec<String> = REQUIRED
            .iter()
            .filter(|k| !self.has_en(k))
            .map(|k| (*k).to_owned())
            .collect();
        for ph in Phoneme::ALL {
            for suffix in ["how", "example"] {
                let k = format!("phone.{ph}.{suffix}");
                if !self.has_en(&k) {
                    missing.push(k);
                }
            }
            if let Some(info) = phones.get(&ph) {
                if let Some(p) = &info.place {
                    let k = format!("place.{p}");
                    if !self.has_en(&k) {
                        missing.push(k);
                    }
                }
                if let Some(m) = &info.manner {
                    let k = format!("manner.{}", m.replace(' ', "_"));
                    if !self.has_en(&k) {
                        missing.push(k);
                    }
                }
            }
        }
        missing.sort();
        missing.dedup();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(EngineError::Invalid(format!(
                "feedback/en.yaml is missing keys: {}",
                missing.join(", ")
            )))
        }
    }
}

/// Replace `{name}` placeholders in one pass. Unknown placeholders stay as
/// written, and substituted values are never re-scanned.
pub(crate) fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                match vars.iter().find(|(k, _)| *k == name) {
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Shorten to at most `max` characters.
pub(crate) fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push_str("...");
        t
    }
}

/// Make sure a part ends with sentence punctuation, with a capital first letter.
pub(crate) fn sentence(s: &str) -> String {
    let s = s.trim();
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out: String = first.to_uppercase().chain(chars).collect();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

/// Turn a content-team note into learner text: drop citation keys such as
/// `(LZ03)` and sentences that talk about the app's own modes or recognizer.
pub(crate) fn clean_note(note: &str) -> String {
    let mut stripped = String::with_capacity(note.len());
    let mut rest = note;
    while let Some(start) = rest.find('(') {
        let after = &rest[start + 1..];
        match after.find(')') {
            Some(end)
                if end >= 3
                    && after[..end]
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') =>
            {
                stripped.push_str(rest[..start].trim_end());
                rest = &after[end + 1..];
            }
            _ => {
                stripped.push_str(&rest[..=start]);
                rest = after;
            }
        }
    }
    stripped.push_str(rest);

    let internal = [
        "uk mode",
        "us mode",
        "recognizer",
        "flagged",
        "flag only",
        "accepted",
    ];
    let kept: Vec<&str> = stripped
        .split_inclusive(". ")
        .filter(|s| {
            let l = s.to_ascii_lowercase();
            !internal.iter().any(|w| l.contains(w))
        })
        .collect();
    kept.concat().trim().to_owned()
}

#[cfg(test)]
mod pick_tests {
    use super::*;

    #[test]
    fn full_tag_beats_primary_subtag() {
        let langs = ["en", "zh", "zh-hans", "zh-hant", "ja"]
            .iter()
            .map(|k| ((*k).to_owned(), HashMap::new()))
            .collect();
        let c = Catalog::new(langs);
        assert_eq!(c.pick("zh-Hans"), "zh-hans");
        assert_eq!(c.pick("zh_Hant"), "zh-hant");
        assert_eq!(c.pick("zh-TW"), "zh");
        assert_eq!(c.pick("ja-JP"), "ja");
        assert_eq!(c.pick("fr"), "en");
    }
}
