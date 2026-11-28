//! Item-text normaliser and tokenizer.
//!
//! Rules (from `content/lexicon.md`, "Normalisation"): Unicode NFC, lowercase,
//! curly apostrophes become `'`, leading and trailing punctuation is stripped,
//! internal apostrophes are kept, a hyphenated word is looked up whole first
//! and then split on the hyphen. Whole numbers (digits, optionally with
//! thousands commas) are spelled out in words. Anything else that is not in the
//! lexicon is an error: there is no neural G2P in v1, so callers must pass the
//! phones of such words in `ScoreRequest.expected`.

use clearspeak_domain::PhoneToken;
use unicode_normalization::UnicodeNormalization;

use crate::SpeechError;
use crate::lexicon::Lexicon;

/// Maximum number of pronunciations kept for one written word after combining
/// the variants of its parts (hyphen or number parts).
pub const MAX_VARIANTS: usize = 16;

/// One written word of the item text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextWord {
    /// The word as written, without surrounding punctuation.
    pub text: String,
    /// Lexicon key of the whole word.
    pub key: String,
    /// Lexicon keys of its parts (hyphen parts or spelled-out number words),
    /// used when the whole word is not in the lexicon. Empty if not splittable.
    pub parts: Vec<String>,
}

/// Normalise one written word into a lexicon key.
pub fn lexicon_key(word: &str) -> String {
    let s: String = word
        .nfc()
        .flat_map(char::to_lowercase)
        .map(|c| {
            if c == '\u{2019}' || c == '\u{2018}' {
                '\''
            } else {
                c
            }
        })
        .collect();
    s.trim_matches(|c: char| !c.is_alphanumeric()).to_owned()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}' || c == '-'
}

/// Split item text into words. Punctuation-only tokens are dropped.
pub fn tokenize(text: &str) -> Vec<TextWord> {
    let text: String = text.nfc().collect();
    // Drop thousands separators so "1,000" stays one token.
    let chars: Vec<char> = text.chars().collect();
    let mut cleaned = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let digit_around = i > 0
            && chars[i - 1].is_ascii_digit()
            && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if c == ',' && digit_around {
            continue;
        }
        cleaned.push(c);
    }
    cleaned
        .split(|c: char| !is_word_char(c))
        .filter_map(|raw| {
            let written = raw.trim_matches(|c: char| !c.is_alphanumeric());
            if written.is_empty() {
                return None;
            }
            let key = lexicon_key(written);
            let parts = if key.chars().all(|c| c.is_ascii_digit()) {
                key.parse::<u64>()
                    .ok()
                    .and_then(number_words)
                    .unwrap_or_default()
            } else if key.contains('-') {
                key.split('-')
                    .map(lexicon_key)
                    .filter(|p| !p.is_empty())
                    .collect()
            } else {
                Vec::new()
            };
            Some(TextWord {
                text: written.to_owned(),
                key,
                parts,
            })
        })
        .collect()
}

/// All pronunciations of `word`: the whole word's lexicon variants if it is
/// listed, otherwise the concatenation of its parts' variants (capped at
/// [`MAX_VARIANTS`]). Fails with [`SpeechError::UnknownWord`] otherwise.
pub fn pronounce(lex: &Lexicon, word: &TextWord) -> Result<Vec<Vec<PhoneToken>>, SpeechError> {
    let whole = lex.variants(&word.key);
    if !whole.is_empty() {
        return Ok(whole.into_iter().map(|p| p.phones).collect());
    }
    if word.parts.is_empty() {
        return Err(SpeechError::UnknownWord(word.text.clone()));
    }
    let mut acc: Vec<Vec<PhoneToken>> = vec![Vec::new()];
    for part in &word.parts {
        let vs = lex.variants(part);
        if vs.is_empty() {
            return Err(SpeechError::UnknownWord(word.text.clone()));
        }
        let mut next = Vec::new();
        for a in &acc {
            for v in &vs {
                if next.len() >= MAX_VARIANTS {
                    break;
                }
                let mut p = a.clone();
                p.extend_from_slice(&v.phones);
                next.push(p);
            }
        }
        acc = next;
    }
    Ok(acc)
}

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// Spell out a whole number below one billion as lexicon keys
/// (`42` -> `["forty", "two"]`). `None` if it is too large.
pub fn number_words(n: u64) -> Option<Vec<String>> {
    fn below_thousand(n: u64, out: &mut Vec<&'static str>) {
        let (h, r) = (n / 100, n % 100);
        if h > 0 {
            out.push(ONES[h as usize]);
            out.push("hundred");
        }
        if r >= 20 {
            out.push(TENS[(r / 10) as usize]);
            if r % 10 > 0 {
                out.push(ONES[(r % 10) as usize]);
            }
        } else if r > 0 || h == 0 {
            out.push(ONES[r as usize]);
        }
    }
    if n >= 1_000_000_000 {
        return None;
    }
    let mut out = Vec::new();
    let (m, rest) = (n / 1_000_000, n % 1_000_000);
    let (k, r) = (rest / 1000, rest % 1000);
    if m > 0 {
        below_thousand(m, &mut out);
        out.push("million");
    }
    if k > 0 {
        below_thousand(k, &mut out);
        out.push("thousand");
    }
    if r > 0 || out.is_empty() {
        below_thousand(r, &mut out);
    }
    Some(out.into_iter().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(lexicon_key("Don\u{2019}t,"), "don't");
        assert_eq!(lexicon_key("\"Hello!\""), "hello");
        assert_eq!(lexicon_key("Caf\u{0065}\u{0301}"), "caf\u{e9}");
    }

    #[test]
    fn tokenizes_punctuation_and_hyphens() {
        let w = tokenize("Well\u{2014}it's a  well-known fact, isn't it?");
        let texts: Vec<_> = w.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Well", "it's", "a", "well-known", "fact", "isn't", "it"]
        );
        assert_eq!(w[3].parts, ["well", "known"]);
        assert!(tokenize(" ... , !").is_empty());
    }

    #[test]
    fn numbers() {
        assert_eq!(number_words(0).unwrap(), ["zero"]);
        assert_eq!(number_words(42).unwrap(), ["forty", "two"]);
        assert_eq!(number_words(115).unwrap(), ["one", "hundred", "fifteen"]);
        assert_eq!(
            number_words(2_001_300).unwrap(),
            ["two", "million", "one", "thousand", "three", "hundred"]
        );
        let w = tokenize("It costs 1,000 dollars");
        assert_eq!(w[2].text, "1000");
        assert_eq!(w[2].parts, ["one", "thousand"]);
    }

    #[test]
    fn pronounce_falls_back_to_parts_then_errors() {
        let lex =
            Lexicon::parse_cmudict("well W EH1 L\nknown N OW1 N\nforty F AO1 R T IY0\ntwo T UW1\n")
                .unwrap();
        let w = &tokenize("well-known")[0];
        let p = pronounce(&lex, w).unwrap();
        assert_eq!(p[0].len(), 6);
        let w = &tokenize("42")[0];
        assert!(!pronounce(&lex, w).unwrap().is_empty());
        let w = &tokenize("Zxqv")[0];
        let e = pronounce(&lex, w).unwrap_err();
        assert!(matches!(e, SpeechError::UnknownWord(ref s) if s == "Zxqv"));
    }
}
