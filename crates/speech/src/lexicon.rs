//! Pronunciation lexicon (spec: `content/lexicon.md`, "Lexicon loader spec").
//!
//! Phase 1 loads CMUdict and keeps every variant (`word`, `word(2)`, ...). UK
//! variants are derived from the CMUdict forms on lookup with the subset of the
//! CMUdict-to-UK rules that needs no curated word list (non-rhotic R, `ER0` ->
//! `AH0`, centring diphthongs). The BATH and yod lists, Britfone and
//! `overrides.tsv` are not loaded yet.
//!
//! The scoring service aligns against every variant and keeps the best one, so
//! a learner is never marked wrong for a standard US or UK form
//! (accent acceptance policy in `content/lexicon.md`).

use std::collections::HashMap;
use std::path::Path;

use clearspeak_domain::{PhoneToken, Phoneme, Stress};

use crate::SpeechError;
use crate::text::lexicon_key;

/// Which accent target a pronunciation belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Accent {
    /// General American.
    Us,
    /// Southern British (RP).
    Uk,
    /// Identical in both.
    Both,
}

/// Where a pronunciation came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// CMUdict.
    Cmudict,
    /// Derived from CMUdict by the UK rules.
    UkRule,
    /// Given by the caller (item `phones:` or `ScoreRequest.expected`).
    Override,
}

/// One pronunciation of a word.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pronunciation {
    /// Phones with stress on vowels.
    pub phones: Vec<PhoneToken>,
    /// Accent tag.
    pub accent: Accent,
    /// Provenance.
    pub source: Source,
}

/// The loaded lexicon.
#[derive(Debug, Clone, Default)]
pub struct Lexicon {
    entries: HashMap<String, Vec<Vec<PhoneToken>>>,
}

impl Lexicon {
    /// Load a CMUdict file (`word P1 P2 ...`, alternates as `word(2)`,
    /// `;;;` comments, trailing `# comment` stripped).
    pub fn load_cmudict(path: &Path) -> Result<Self, SpeechError> {
        let text = std::fs::read_to_string(path).map_err(|e| SpeechError::Lexicon {
            path: path.display().to_string(),
            reason: e.to_string(),
        })?;
        Self::parse_cmudict(&text).map_err(|reason| SpeechError::Lexicon {
            path: path.display().to_string(),
            reason,
        })
    }

    /// Parse CMUdict text. The error names the 1-based line.
    pub fn parse_cmudict(text: &str) -> Result<Self, String> {
        let mut lex = Lexicon::default();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with(";;;") {
                continue;
            }
            let (word, phones) = line
                .split_once(char::is_whitespace)
                .ok_or_else(|| format!("line {}: no phones", n + 1))?;
            let word = match word.find('(') {
                Some(i) if word.ends_with(')') => &word[..i],
                _ => word,
            };
            let phones = parse_phones(phones).map_err(|e| format!("line {}: {e}", n + 1))?;
            lex.insert(word, phones);
        }
        Ok(lex)
    }

    /// Add one pronunciation (duplicates are ignored).
    pub fn insert(&mut self, word: &str, phones: Vec<PhoneToken>) {
        let v = self.entries.entry(lexicon_key(word)).or_default();
        if !v.contains(&phones) {
            v.push(phones);
        }
    }

    /// Number of distinct words.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no words are loaded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether `word` (any case, normalised as a lexicon key) is listed.
    pub fn contains(&self, word: &str) -> bool {
        self.entries.contains_key(&lexicon_key(word))
    }

    /// Every pronunciation of `word`: the CMUdict variants first (in file order),
    /// then the UK rule variants that differ from all of them. Empty if unknown.
    pub fn variants(&self, word: &str) -> Vec<Pronunciation> {
        let Some(us) = self.entries.get(&lexicon_key(word)) else {
            return Vec::new();
        };
        let mut out: Vec<Pronunciation> = Vec::new();
        for p in us {
            let uk = uk_variant(p);
            let accent = if &uk == p { Accent::Both } else { Accent::Us };
            out.push(Pronunciation {
                phones: p.clone(),
                accent,
                source: Source::Cmudict,
            });
        }
        for p in us {
            let uk = uk_variant(p);
            if !out.iter().any(|o| o.phones == uk) {
                out.push(Pronunciation {
                    phones: uk,
                    accent: Accent::Uk,
                    source: Source::UkRule,
                });
            }
        }
        out
    }
}

/// Parse space-separated ARPAbet phones (vowels may carry a stress digit),
/// rejecting anything outside the 39-phone inventory.
pub fn parse_phones(s: &str) -> Result<Vec<PhoneToken>, String> {
    let v: Vec<PhoneToken> = s
        .split_whitespace()
        .map(|t| t.to_ascii_uppercase().parse::<PhoneToken>())
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    if v.is_empty() {
        return Err("no phones".into());
    }
    Ok(v)
}

fn is_vowel(p: &PhoneToken) -> bool {
    p.phoneme.is_vowel()
}

/// Apply the list-free CMUdict-to-UK rules from `content/lexicon.md`:
/// `ER0` -> `AH0`; an R after a vowel and not before a vowel is dropped, or
/// after IH, EH or UH becomes `AH0` (centring diphthongs NEAR, SQUARE, CURE).
pub fn uk_variant(p: &[PhoneToken]) -> Vec<PhoneToken> {
    let schwa = PhoneToken {
        phoneme: Phoneme::Ah,
        stress: Some(Stress::Unstressed),
    };
    let mut out = Vec::with_capacity(p.len());
    for (i, ph) in p.iter().enumerate() {
        if ph.phoneme == Phoneme::Er && ph.stress == Some(Stress::Unstressed) {
            out.push(schwa);
            continue;
        }
        if ph.phoneme == Phoneme::R {
            let after_vowel = i > 0 && is_vowel(&p[i - 1]);
            let before_vowel = p.get(i + 1).is_some_and(is_vowel);
            if after_vowel && !before_vowel {
                if matches!(p[i - 1].phoneme, Phoneme::Ih | Phoneme::Eh | Phoneme::Uh) {
                    out.push(schwa);
                }
                continue;
            }
        }
        out.push(*ph);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DICT: &str = ";;; comment\n\
        car K AA1 R\n\
        either IY1 DH ER0\n\
        either(2) AY1 DH ER0\n\
        here HH IY1 R\n\
        care K EH1 R # note\n\
        red R EH1 D\n\
        caring K EH1 R IH0 NG\n";

    fn phones(s: &str) -> Vec<PhoneToken> {
        parse_phones(s).unwrap()
    }

    #[test]
    fn keeps_all_variants_and_adds_uk() {
        let lex = Lexicon::parse_cmudict(DICT).unwrap();
        assert_eq!(lex.len(), 6);
        let v = lex.variants("Either");
        let forms: Vec<_> = v.iter().map(|p| (p.phones.clone(), p.accent)).collect();
        assert_eq!(
            forms,
            vec![
                (phones("IY1 DH ER0"), Accent::Us),
                (phones("AY1 DH ER0"), Accent::Us),
                (phones("IY1 DH AH0"), Accent::Uk),
                (phones("AY1 DH AH0"), Accent::Uk),
            ]
        );
    }

    #[test]
    fn uk_rules() {
        assert_eq!(uk_variant(&phones("K AA1 R")), phones("K AA1"));
        assert_eq!(uk_variant(&phones("HH IY1 R")), phones("HH IY1"));
        assert_eq!(uk_variant(&phones("K EH1 R")), phones("K EH1 AH0"));
        // Linking R before a vowel and word-initial R are kept.
        assert_eq!(
            uk_variant(&phones("K EH1 R IH0 NG")),
            phones("K EH1 R IH0 NG")
        );
        assert_eq!(uk_variant(&phones("R EH1 D")), phones("R EH1 D"));
        let lex = Lexicon::parse_cmudict(DICT).unwrap();
        assert_eq!(lex.variants("red")[0].accent, Accent::Both);
        assert_eq!(lex.variants("red").len(), 1);
    }

    #[test]
    fn rejects_bad_phones_with_line_number() {
        let err = Lexicon::parse_cmudict("ok OW1 K EY1\nbad T1 AA1\n").unwrap_err();
        assert!(err.starts_with("line 2"), "{err}");
        let err = Lexicon::parse_cmudict("bad XX\n").unwrap_err();
        assert!(err.contains("XX"), "{err}");
    }

    #[test]
    fn unknown_word_is_empty() {
        let lex = Lexicon::parse_cmudict(DICT).unwrap();
        assert!(lex.variants("zyzzyva").is_empty());
    }
}
