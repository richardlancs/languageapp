//! Phoneme spellings: ARPAbet symbols and IPA (from `content/phonemes.json`,
//! embedded at compile time) mapped back to [`Phoneme`].

use std::collections::HashMap;
use std::sync::OnceLock;

use clearspeak_domain::Phoneme;

const PHONEMES_JSON: &str = include_str!("../../../content/phonemes.json");

#[derive(serde::Deserialize)]
struct Inventory {
    phonemes: Vec<Entry>,
}

#[derive(serde::Deserialize)]
struct Entry {
    arpabet: String,
    ipa_us: String,
    #[serde(default)]
    ipa_uk_rp: Vec<String>,
}

struct Tables {
    ipa_of: HashMap<Phoneme, String>,
    by_ipa: HashMap<String, Phoneme>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let inv: Inventory = serde_json::from_str(PHONEMES_JSON).unwrap_or(Inventory {
            phonemes: Vec::new(),
        });
        let mut ipa_of = HashMap::new();
        let mut by_ipa = HashMap::new();
        // US symbols first so they win over UK variants (ə is AH, not ER).
        for e in &inv.phonemes {
            if let Ok(p) = e.arpabet.parse::<Phoneme>() {
                ipa_of.insert(p, e.ipa_us.clone());
                by_ipa.insert(e.ipa_us.clone(), p);
            }
        }
        for e in &inv.phonemes {
            if let Ok(p) = e.arpabet.parse::<Phoneme>() {
                for u in &e.ipa_uk_rp {
                    by_ipa.entry(u.clone()).or_insert(p);
                }
            }
        }
        // Common alternative spellings of the same phonemes.
        for (alt, p) in [
            ("r", Phoneme::R),
            ("ɚ", Phoneme::Er),
            ("ɜ", Phoneme::Er),
            ("ɜr", Phoneme::Er),
            ("g", Phoneme::G),
            ("ɐ", Phoneme::Ah),
            ("ɑr", Phoneme::Aa),
            ("ʧ", Phoneme::Ch),
            ("ʤ", Phoneme::Jh),
            ("y", Phoneme::Y),
        ] {
            by_ipa.entry(alt.to_owned()).or_insert(p);
        }
        Tables { ipa_of, by_ipa }
    })
}

/// IPA (General American) for a phoneme, without slashes: `θ` for `TH`.
pub fn ipa(p: Phoneme) -> String {
    tables()
        .ipa_of
        .get(&p)
        .cloned()
        .unwrap_or_else(|| p.as_str().to_owned())
}

/// Parse an ARPAbet symbol, case-insensitively (`th`, `TH`, `Th`), with an
/// optional stress digit.
pub fn parse_arpabet(s: &str) -> Option<Phoneme> {
    let s = s.trim().trim_end_matches(['0', '1', '2']);
    if s.is_empty() || s.len() > 2 || !s.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    s.to_ascii_uppercase().parse().ok()
}

/// Parse an IPA symbol (`θ`, `/θ/`, `[iː]`, `i:`).
pub fn parse_ipa(s: &str) -> Option<Phoneme> {
    let s = s
        .trim()
        .trim_matches(|c| matches!(c, '/' | '[' | ']'))
        .replace(':', "ː");
    let t = tables();
    if let Some(p) = t.by_ipa.get(&s) {
        return Some(*p);
    }
    let short = s.replace('ː', "");
    t.by_ipa.get(&short).copied()
}

/// Parse any phoneme spelling a model might use: ARPAbet or IPA.
pub fn parse_any(s: &str) -> Option<Phoneme> {
    parse_arpabet(s).or_else(|| parse_ipa(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings() {
        assert_eq!(parse_any("TH"), Some(Phoneme::Th));
        assert_eq!(parse_any("th"), Some(Phoneme::Th));
        assert_eq!(parse_any("/θ/"), Some(Phoneme::Th));
        assert_eq!(parse_any("iː"), Some(Phoneme::Iy));
        assert_eq!(parse_any("i:"), Some(Phoneme::Iy));
        assert_eq!(parse_any("ə"), Some(Phoneme::Ah));
        assert_eq!(parse_any("ɸ"), None);
        assert_eq!(ipa(Phoneme::Th), "θ");
        assert_eq!(parse_any("AH0"), Some(Phoneme::Ah));
        assert_eq!(parse_any("cat"), None);
    }
}
