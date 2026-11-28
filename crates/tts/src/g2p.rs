//! Grapheme to phoneme for Kokoro: CMUdict ARPAbet mapped to Kokoro's token
//! vocabulary, with no espeak-ng.
//!
//! Kokoro-82M v1.0 was trained on misaki phonemes. Its 114-symbol vocabulary
//! (`config.json` `vocab` of the reference implementation, embedded here as
//! [`VOCAB`]) is IPA plus misaki's single-letter diphthongs:
//! `A` = eɪ, `I` = aɪ, `W` = aʊ, `Y` = ɔɪ, `O` = oʊ (US), `Q` = əʊ (UK), and the
//! affricates `ʧ`, `ʤ`. Stress marks `ˈ` / `ˌ` go immediately before the
//! stressed vowel (misaki style), taken from the CMUdict stress digit. US
//! r-coloured vowels are `ɜɹ` / `əɹ`; the UK mapping is non-rhotic with length
//! marks (`iː`, `uː`, `ɔː`, `ɑː`, `ɜː`), `ɒ` for LOT, `a` for TRAP and
//! centring diphthongs (`ɪə`, `ɛː`, `ʊə`).
//!
//! Words are looked up in the scoring lexicon ([`clearspeak_speech::lexicon::Lexicon`]).
//! Out-of-vocabulary words (LLM output can contain anything) go through, in
//! order: numbers spelled out; hyphen and compound splits; suffix stripping
//! (`-s`, `-ed`, `-ing`, `-er`, `-ly`, ...) over a listed stem; short
//! all-capital acronyms spelled letter by letter; and finally the
//! letter-to-sound rules in [`letter_to_sound`].

use std::sync::Arc;

use clearspeak_domain::{Accent, PhoneToken, Phoneme, Stress};
use clearspeak_speech::lexicon::Lexicon;
use clearspeak_speech::text::{lexicon_key, number_words};

/// Kokoro v1.0 token vocabulary: `(symbol, id)`. Id 0 is the pad/boundary token.
pub const VOCAB: &[(char, i64)] = &[
    (';', 1),
    (':', 2),
    (',', 3),
    ('.', 4),
    ('!', 5),
    ('?', 6),
    ('—', 9),
    ('…', 10),
    ('"', 11),
    ('(', 12),
    (')', 13),
    ('“', 14),
    ('”', 15),
    (' ', 16),
    ('\u{303}', 17),
    ('ʣ', 18),
    ('ʥ', 19),
    ('ʦ', 20),
    ('ʨ', 21),
    ('ᵝ', 22),
    ('ꭧ', 23),
    ('A', 24),
    ('I', 25),
    ('O', 31),
    ('Q', 33),
    ('S', 35),
    ('T', 36),
    ('W', 39),
    ('Y', 41),
    ('ᵊ', 42),
    ('a', 43),
    ('b', 44),
    ('c', 45),
    ('d', 46),
    ('e', 47),
    ('f', 48),
    ('h', 50),
    ('i', 51),
    ('j', 52),
    ('k', 53),
    ('l', 54),
    ('m', 55),
    ('n', 56),
    ('o', 57),
    ('p', 58),
    ('q', 59),
    ('r', 60),
    ('s', 61),
    ('t', 62),
    ('u', 63),
    ('v', 64),
    ('w', 65),
    ('x', 66),
    ('y', 67),
    ('z', 68),
    ('ɑ', 69),
    ('ɐ', 70),
    ('ɒ', 71),
    ('æ', 72),
    ('β', 75),
    ('ɔ', 76),
    ('ɕ', 77),
    ('ç', 78),
    ('ɖ', 80),
    ('ð', 81),
    ('ʤ', 82),
    ('ə', 83),
    ('ɚ', 85),
    ('ɛ', 86),
    ('ɜ', 87),
    ('ɟ', 90),
    ('ɡ', 92),
    ('ɥ', 99),
    ('ɨ', 101),
    ('ɪ', 102),
    ('ʝ', 103),
    ('ɯ', 110),
    ('ɰ', 111),
    ('ŋ', 112),
    ('ɳ', 113),
    ('ɲ', 114),
    ('ɴ', 115),
    ('ø', 116),
    ('ɸ', 118),
    ('θ', 119),
    ('œ', 120),
    ('ɹ', 123),
    ('ɾ', 125),
    ('ɻ', 126),
    ('ʁ', 128),
    ('ɽ', 129),
    ('ʂ', 130),
    ('ʃ', 131),
    ('ʈ', 132),
    ('ʧ', 133),
    ('ʊ', 135),
    ('ʋ', 136),
    ('ʌ', 138),
    ('ɣ', 139),
    ('ɤ', 140),
    ('χ', 142),
    ('ʎ', 143),
    ('ʒ', 147),
    ('ʔ', 148),
    ('ˈ', 156),
    ('ˌ', 157),
    ('ː', 158),
    ('ʰ', 162),
    ('ʲ', 164),
    ('↓', 169),
    ('→', 171),
    ('↗', 172),
    ('↘', 173),
    ('ᵻ', 177),
];

/// Most tokens Kokoro takes in one call (without the two boundary pads).
pub const MAX_TOKENS: usize = 510;

/// Token id of one symbol, if Kokoro knows it.
pub fn token_id(c: char) -> Option<i64> {
    VOCAB.iter().find(|(s, _)| *s == c).map(|(_, i)| *i)
}

/// Phoneme string to token ids; symbols outside the vocabulary are dropped.
pub fn tokenize(phonemes: &str) -> Vec<i64> {
    phonemes.chars().filter_map(token_id).collect()
}

/// How a word's phones were found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordSource {
    /// Listed in the lexicon (whole word, or every hyphen/number part).
    Lexicon,
    /// Stem in the lexicon plus a suffix, or two listed words joined.
    Morphology,
    /// Acronym spelled letter by letter.
    SpelledOut,
    /// Letter-to-sound rules.
    Rules,
}

/// One phonemised word (for logs and tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct G2pWord {
    /// The word as written.
    pub text: String,
    /// ARPAbet phones.
    pub phones: Vec<PhoneToken>,
    /// Where they came from.
    pub source: WordSource,
}

/// Text to Kokoro phonemes over the scoring lexicon.
#[derive(Debug, Clone)]
pub struct G2p {
    lexicon: Arc<Lexicon>,
}

impl G2p {
    /// A G2P over a loaded CMUdict lexicon.
    pub fn new(lexicon: Arc<Lexicon>) -> Self {
        Self { lexicon }
    }

    /// The lexicon.
    pub fn lexicon(&self) -> &Lexicon {
        &self.lexicon
    }

    /// Phonemise `text` for `accent`: words joined by spaces, punctuation kept.
    pub fn phonemize(&self, text: &str, accent: Accent) -> String {
        self.phonemize_detailed(text, accent).0
    }

    /// Like [`G2p::phonemize`], also returning each word's phones and source.
    pub fn phonemize_detailed(&self, text: &str, accent: Accent) -> (String, Vec<G2pWord>) {
        let mut out = String::new();
        let mut words = Vec::new();
        for piece in split_text(text) {
            match piece {
                Piece::Word(w) => {
                    for g in self.word(&w) {
                        if !out.is_empty() && !out.ends_with(' ') {
                            out.push(' ');
                        }
                        out.push_str(&to_kokoro(&g.phones, accent));
                        words.push(g);
                    }
                }
                Piece::Punct(p) => {
                    let trimmed = out.trim_end().len();
                    out.truncate(trimmed);
                    out.push(p);
                    out.push(' ');
                }
            }
        }
        (out.trim().to_owned(), words)
    }

    /// Phones for one written word (several for numbers and acronyms).
    pub fn word(&self, written: &str) -> Vec<G2pWord> {
        let key = lexicon_key(written);
        if key.is_empty() {
            return Vec::new();
        }
        if key.chars().all(|c| c.is_ascii_digit()) {
            let parts = key
                .parse::<u64>()
                .ok()
                .and_then(number_words)
                .unwrap_or_else(|| key.chars().map(digit_word).map(str::to_owned).collect());
            return parts.iter().flat_map(|p| self.word(p)).collect();
        }
        if let Some(p) = self.listed(&key) {
            return vec![G2pWord {
                text: written.to_owned(),
                phones: p,
                source: WordSource::Lexicon,
            }];
        }
        if key.contains('-') {
            return key
                .split('-')
                .filter(|p| !p.is_empty())
                .flat_map(|p| self.word(p))
                .collect();
        }
        let is_acronym = written.chars().count() <= 5
            && written.chars().filter(|c| c.is_alphabetic()).count() >= 2
            && written
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if is_acronym {
            return vec![G2pWord {
                text: written.to_owned(),
                phones: spell_out(&key),
                source: WordSource::SpelledOut,
            }];
        }
        if let Some(p) = self.morphology(&key) {
            return vec![G2pWord {
                text: written.to_owned(),
                phones: p,
                source: WordSource::Morphology,
            }];
        }
        vec![G2pWord {
            text: written.to_owned(),
            phones: letter_to_sound(&key),
            source: WordSource::Rules,
        }]
    }

    fn listed(&self, key: &str) -> Option<Vec<PhoneToken>> {
        self.lexicon
            .variants(key)
            .into_iter()
            .next()
            .map(|p| p.phones)
    }

    /// Suffix stripping over a listed stem, then a two-word compound split.
    fn morphology(&self, key: &str) -> Option<Vec<PhoneToken>> {
        let key = key.trim_end_matches("'s").trim_end_matches('\'');
        if let Some(p) = self.listed(key) {
            return Some(p);
        }
        // (suffix, stem endings to try, phones appended)
        const SUFFIXES: &[(&str, &[&str], &str)] = &[
            ("ing", &["", "e"], "IH0 NG"),
            ("ed", &["", "e"], "D"),
            ("es", &[""], "IH0 Z"),
            ("s", &[""], "Z"),
            ("ers", &["", "e"], "ER0 Z"),
            ("er", &["", "e"], "ER0"),
            ("est", &["", "e"], "AH0 S T"),
            ("ly", &["", "le"], "L IY0"),
            ("ness", &[""], "N AH0 S"),
            ("ment", &[""], "M AH0 N T"),
            ("ments", &[""], "M AH0 N T S"),
            ("ful", &[""], "F AH0 L"),
            ("less", &[""], "L AH0 S"),
            ("able", &["", "e"], "AH0 B AH0 L"),
            ("ity", &["", "e"], "AH0 T IY0"),
            ("ish", &["", "e"], "IH0 SH"),
            ("y", &["", "e"], "IY0"),
        ];
        for (suffix, endings, phones) in SUFFIXES {
            let Some(stem) = key.strip_suffix(suffix) else {
                continue;
            };
            if stem.len() < 2 {
                continue;
            }
            let mut stems: Vec<String> = endings.iter().map(|e| format!("{stem}{e}")).collect();
            // Doubled final consonant: "stopped" -> "stop".
            let b = stem.as_bytes();
            if b.len() >= 3 && b[b.len() - 1] == b[b.len() - 2] {
                stems.push(stem[..stem.len() - 1].to_owned());
            }
            // "-ies"/"-ied" -> "-y".
            if let ("es" | "ed", Some(s)) = (*suffix, stem.strip_suffix('i')) {
                stems.push(format!("{s}y"));
            }
            for s in stems {
                if let Some(mut p) = self.listed(&s) {
                    p.extend(suffix_phones(phones, suffix, &p));
                    return Some(p);
                }
            }
        }
        // Compound of two listed words, each at least 3 letters.
        let chars: Vec<char> = key.chars().collect();
        for i in 3..chars.len().saturating_sub(2) {
            let (a, b): (String, String) =
                (chars[..i].iter().collect(), chars[i..].iter().collect());
            if let (Some(mut pa), Some(mut pb)) = (self.listed(&a), self.listed(&b)) {
                demote_stress(&mut pb);
                pa.extend(pb);
                return Some(pa);
            }
        }
        None
    }
}

/// The phones for a suffix, adjusting `-s` and `-ed` to the stem's last sound.
fn suffix_phones(phones: &str, suffix: &str, stem: &[PhoneToken]) -> Vec<PhoneToken> {
    let last = stem.last().map(|p| p.phoneme);
    let voiceless = matches!(
        last,
        Some(
            Phoneme::P
                | Phoneme::K
                | Phoneme::F
                | Phoneme::Th
                | Phoneme::S
                | Phoneme::Sh
                | Phoneme::Ch
        )
    );
    let text = match suffix {
        "s" | "es" => match last {
            Some(
                Phoneme::S | Phoneme::Z | Phoneme::Sh | Phoneme::Zh | Phoneme::Ch | Phoneme::Jh,
            ) => "IH0 Z",
            _ if voiceless => "S",
            _ => "Z",
        },
        "ed" => match last {
            Some(Phoneme::T | Phoneme::D) => "IH0 D",
            _ if voiceless => "T",
            _ => "D",
        },
        _ => phones,
    };
    parse(text)
}

/// The second part of a compound loses its primary stress (becomes secondary).
fn demote_stress(second: &mut [PhoneToken]) {
    for p in second {
        if p.stress == Some(Stress::Primary) {
            p.stress = Some(Stress::Secondary);
        }
    }
}

fn parse(s: &str) -> Vec<PhoneToken> {
    s.split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect()
}

fn digit_word(c: char) -> &'static str {
    match c {
        '0' => "zero",
        '1' => "one",
        '2' => "two",
        '3' => "three",
        '4' => "four",
        '5' => "five",
        '6' => "six",
        '7' => "seven",
        '8' => "eight",
        _ => "nine",
    }
}

/// Letter names, for acronyms.
pub fn spell_out(word: &str) -> Vec<PhoneToken> {
    let mut out = Vec::new();
    for c in word.chars() {
        let p = match c.to_ascii_lowercase() {
            'a' => "EY1",
            'b' => "B IY1",
            'c' => "S IY1",
            'd' => "D IY1",
            'e' => "IY1",
            'f' => "EH1 F",
            'g' => "JH IY1",
            'h' => "EY1 CH",
            'i' => "AY1",
            'j' => "JH EY1",
            'k' => "K EY1",
            'l' => "EH1 L",
            'm' => "EH1 M",
            'n' => "EH1 N",
            'o' => "OW1",
            'p' => "P IY1",
            'q' => "K Y UW1",
            'r' => "AA1 R",
            's' => "EH1 S",
            't' => "T IY1",
            'u' => "Y UW1",
            'v' => "V IY1",
            'w' => "D AH1 B AH0 L Y UW0",
            'x' => "EH1 K S",
            'y' => "W AY1",
            'z' => "Z IY1",
            d if d.is_ascii_digit() => match d {
                '0' => "Z IH1 R OW0",
                '1' => "W AH1 N",
                '2' => "T UW1",
                '3' => "TH R IY1",
                '4' => "F AO1 R",
                '5' => "F AY1 V",
                '6' => "S IH1 K S",
                '7' => "S EH1 V AH0 N",
                '8' => "EY1 T",
                _ => "N AY1 N",
            },
            _ => "",
        };
        out.extend(parse(p));
    }
    out
}

/// Letter-to-sound rules for words no other step could place: longest-match
/// graphemes with a few context rules (soft `c`/`g`, magic `e`, silent final
/// `e`, initial `kn`/`wr`), primary stress on the first vowel.
pub fn letter_to_sound(word: &str) -> Vec<PhoneToken> {
    let w: Vec<char> = word
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let n = w.len();
    if n == 0 {
        return Vec::new();
    }
    let is_v = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u');
    let at = |i: usize| w.get(i).copied();
    // Final silent e (not in 2-letter words, not "-le").
    let silent_e =
        n > 2 && w[n - 1] == 'e' && !is_v(w[n - 2]) && !(w[n - 2] == 'l' && !is_v(w[n - 3]));
    let end = if silent_e { n - 1 } else { n };
    let mut out: Vec<&str> = Vec::new();
    let mut i = 0;
    const MULTI: &[(&str, &str)] = &[
        ("tion", "SH AH N"),
        ("sion", "ZH AH N"),
        ("ture", "CH ER"),
        ("eigh", "EY"),
        ("ough", "AO"),
        ("augh", "AO"),
        ("igh", "AY"),
        ("tch", "CH"),
        ("dge", "JH"),
        ("sch", "S K"),
        ("ph", "F"),
        ("sh", "SH"),
        ("ch", "CH"),
        ("th", "TH"),
        ("wh", "W"),
        ("ck", "K"),
        ("ng", "NG"),
        ("qu", "K W"),
        ("gh", ""),
        ("ee", "IY"),
        ("ea", "IY"),
        ("oo", "UW"),
        ("ou", "AW"),
        ("ow", "OW"),
        ("oa", "OW"),
        ("ai", "EY"),
        ("ay", "EY"),
        ("ei", "EY"),
        ("ey", "IY"),
        ("oi", "OY"),
        ("oy", "OY"),
        ("au", "AO"),
        ("aw", "AO"),
        ("ew", "UW"),
        ("ie", "IY"),
        ("ue", "UW"),
        ("ar", "AA R"),
        ("er", "ER"),
        ("ir", "ER"),
        ("ur", "ER"),
        ("or", "AO R"),
    ];
    'outer: while i < end {
        if i == 0 && n > 2 && ((w[0] == 'k' && w[1] == 'n') || (w[0] == 'w' && w[1] == 'r')) {
            i = 1;
            continue;
        }
        for (g, p) in MULTI {
            let gl = g.len();
            if i + gl <= end && w[i..i + gl].iter().copied().eq(g.chars()) {
                if !p.is_empty() {
                    out.push(p);
                }
                i += gl;
                continue 'outer;
            }
        }
        let c = w[i];
        let next = at(i + 1);
        // Doubled consonant: pronounce once.
        if !is_v(c) && next == Some(c) {
            i += 1;
            continue;
        }
        // Magic e: V C e at the end makes the vowel long.
        let magic = silent_e && i + 2 == n - 1 && !is_v(w[i + 1]);
        let p = match c {
            'a' if magic => "EY",
            'e' if magic => "IY",
            'i' if magic => "AY",
            'o' if magic => "OW",
            'u' if magic => "UW",
            'a' => "AE",
            'e' => "EH",
            'i' => "IH",
            'o' => "AA",
            'u' => "AH",
            'y' if i == 0 => "Y",
            'y' if i + 1 == end => "IY",
            'y' => "IH",
            'c' if matches!(next, Some('e' | 'i' | 'y')) => "S",
            'g' if matches!(next, Some('e' | 'i' | 'y')) => "JH",
            'c' | 'k' | 'q' => "K",
            'x' => "K S",
            'j' => "JH",
            'h' => "HH",
            'b' => "B",
            'd' => "D",
            'f' => "F",
            'g' => "G",
            'l' => "L",
            'm' => "M",
            'n' => "N",
            'p' => "P",
            'r' => "R",
            's' => "S",
            't' => "T",
            'v' => "V",
            'w' => "W",
            'z' => "Z",
            _ => "",
        };
        if !p.is_empty() {
            out.push(p);
        }
        i += 1;
    }
    let mut phones = parse(&out.join(" "));
    let mut first = true;
    for p in &mut phones {
        if p.phoneme.is_vowel() {
            p.stress = Some(if first {
                Stress::Primary
            } else {
                Stress::Unstressed
            });
            first = false;
        }
    }
    phones
}

/// ARPAbet phones of one word to a Kokoro (misaki) phoneme string.
pub fn to_kokoro(phones: &[PhoneToken], accent: Accent) -> String {
    let mut s = String::new();
    let is_vowel_at = |i: usize| phones.get(i).is_some_and(|p| p.phoneme.is_vowel());
    let mut i = 0;
    while i < phones.len() {
        let p = phones[i];
        if p.phoneme.is_vowel() {
            let stressed = matches!(p.stress, Some(Stress::Primary | Stress::Secondary));
            match p.stress {
                Some(Stress::Primary) => s.push('ˈ'),
                Some(Stress::Secondary) => s.push('ˌ'),
                _ => {}
            }
            // UK: a following R that is not before a vowel colours the vowel and is dropped.
            let r_next =
                phones.get(i + 1).is_some_and(|n| n.phoneme == Phoneme::R) && !is_vowel_at(i + 2);
            let (v, eat_r) = vowel(p.phoneme, stressed, accent, r_next);
            s.push_str(v);
            i += if eat_r { 2 } else { 1 };
            continue;
        }
        if p.phoneme == Phoneme::R && accent == Accent::Uk {
            let after_vowel = i > 0 && phones[i - 1].phoneme.is_vowel();
            if after_vowel && !is_vowel_at(i + 1) {
                i += 1;
                continue;
            }
        }
        s.push_str(consonant(p.phoneme));
        i += 1;
    }
    s
}

/// Vowel symbol, and whether it absorbed a following R (UK only).
fn vowel(p: Phoneme, stressed: bool, accent: Accent, r_next: bool) -> (&'static str, bool) {
    use Phoneme as P;
    match accent {
        Accent::Us => (
            match p {
                P::Aa => "ɑ",
                P::Ae => "æ",
                P::Ah if stressed => "ʌ",
                P::Ah => "ə",
                P::Ao => "ɔ",
                P::Aw => "W",
                P::Ay => "I",
                P::Eh => "ɛ",
                P::Er if stressed => "ɜɹ",
                P::Er => "əɹ",
                P::Ey => "A",
                P::Ih => "ɪ",
                P::Iy => "i",
                P::Ow => "O",
                P::Oy => "Y",
                P::Uh => "ʊ",
                P::Uw => "u",
                _ => "",
            },
            false,
        ),
        Accent::Uk => match (p, r_next) {
            (P::Aa, true) => ("ɑː", true),
            (P::Aa, false) => ("ɒ", false),
            (P::Ae, _) => ("a", false),
            (P::Ah, _) if stressed => ("ʌ", false),
            (P::Ah, true) => ("ə", true),
            (P::Ah, false) => ("ə", false),
            (P::Ao, r) => ("ɔː", r),
            (P::Aw, _) => ("W", false),
            (P::Ay, r) => (if r { "Iə" } else { "I" }, r),
            (P::Eh, true) => ("ɛː", true),
            (P::Eh, false) => ("ɛ", false),
            (P::Er, _) if stressed => ("ɜː", false),
            (P::Er, _) => ("ə", false),
            (P::Ey, true) => ("ɛː", true),
            (P::Ey, false) => ("A", false),
            (P::Ih, true) => ("ɪə", true),
            (P::Ih, false) => ("ɪ", false),
            (P::Iy, true) => ("ɪə", true),
            (P::Iy, false) => ("iː", false),
            (P::Ow, _) => ("Q", false),
            (P::Oy, _) => ("Y", false),
            (P::Uh, true) => ("ʊə", true),
            (P::Uh, false) => ("ʊ", false),
            (P::Uw, true) => ("ʊə", true),
            (P::Uw, false) => ("uː", false),
            _ => ("", false),
        },
    }
}

fn consonant(p: Phoneme) -> &'static str {
    use Phoneme as P;
    match p {
        P::B => "b",
        P::Ch => "ʧ",
        P::D => "d",
        P::Dh => "ð",
        P::F => "f",
        P::G => "ɡ",
        P::Hh => "h",
        P::Jh => "ʤ",
        P::K => "k",
        P::L => "l",
        P::M => "m",
        P::N => "n",
        P::Ng => "ŋ",
        P::P => "p",
        P::R => "ɹ",
        P::S => "s",
        P::Sh => "ʃ",
        P::T => "t",
        P::Th => "θ",
        P::V => "v",
        P::W => "w",
        P::Y => "j",
        P::Z => "z",
        P::Zh => "ʒ",
        _ => "",
    }
}

enum Piece {
    Word(String),
    Punct(char),
}

/// Split text into words and the punctuation Kokoro uses for prosody.
fn split_text(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    let flush = |cur: &mut String, out: &mut Vec<Piece>| {
        let w = cur.trim_matches(|c: char| c == '\'' || c == '-' || c == '\u{2019}');
        if !w.is_empty() {
            out.push(Piece::Word(w.to_owned()));
        }
        cur.clear();
    };
    for (i, &c) in chars.iter().enumerate() {
        let digit_around = i > 0
            && chars[i - 1].is_ascii_digit()
            && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if c.is_alphanumeric() || c == '\'' || c == '\u{2019}' || c == '-' {
            cur.push(c);
        } else if (c == ',' || c == '.') && digit_around {
            // "1,000" stays one number; "2.5" is read as "2 point 5".
            if c == '.' {
                flush(&mut cur, &mut out);
                out.push(Piece::Word("point".into()));
            }
        } else {
            flush(&mut cur, &mut out);
            let p = match c {
                '.' | '!' | '?' | ',' | ';' | ':' | '—' | '…' => Some(c),
                '–' => Some('—'),
                _ => None,
            };
            if let Some(p) = p {
                out.push(Piece::Punct(p));
            }
        }
    }
    flush(&mut cur, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g2p() -> G2p {
        let dict = "hello HH AH0 L OW1\nhello(2) HH EH0 L OW1\nworld W ER1 L D\n\
            car K AA1 R\nnear N IH1 R\nthank TH AE1 NG K\nyou Y UW1\nrice R AY1 S\n\
            job JH AA1 B\nplay P L EY1\nstop S T AA1 P\nteam T IY1 M\nwork W ER1 K\n\
            the DH AH0\nbetter B EH1 T ER0\n";
        G2p::new(Arc::new(Lexicon::parse_cmudict(dict).unwrap()))
    }

    #[test]
    fn us_and_uk_mappings() {
        let g = g2p();
        assert_eq!(g.phonemize("Hello, world!", Accent::Us), "həlˈO, wˈɜɹld!");
        assert_eq!(g.phonemize("Hello, world!", Accent::Uk), "həlˈQ, wˈɜːld!");
        assert_eq!(g.phonemize("car near", Accent::Us), "kˈɑɹ nˈɪɹ");
        assert_eq!(g.phonemize("car near", Accent::Uk), "kˈɑː nˈɪə");
        assert_eq!(g.phonemize("the better job", Accent::Uk), "ðə bˈɛtə ʤˈɒb");
        assert_eq!(g.phonemize("Thank you.", Accent::Us), "θˈæŋk jˈu.");
    }

    #[test]
    fn every_symbol_is_in_the_vocab() {
        let g = g2p();
        for accent in [Accent::Us, Accent::Uk] {
            let s = g.phonemize(
                "Hello world, car near thank you rice job? playing stopped teamwork 42 CV xylophone",
                accent,
            );
            for c in s.chars() {
                assert!(token_id(c).is_some(), "{c:?} not in vocab ({s})");
            }
        }
    }

    #[test]
    fn oov_fallbacks() {
        let g = g2p();
        let src = |w: &str| g.word(w)[0].source;
        assert_eq!(src("playing"), WordSource::Morphology);
        assert_eq!(src("stopped"), WordSource::Morphology);
        assert_eq!(src("teamwork"), WordSource::Morphology);
        assert_eq!(src("CV"), WordSource::SpelledOut);
        assert_eq!(src("zorblat"), WordSource::Rules);
        assert_eq!(g.word("42").len(), 2);
        let stopped: Vec<String> = g.word("stopped")[0]
            .phones
            .iter()
            .map(|p| p.to_string())
            .collect();
        assert_eq!(stopped, ["S", "T", "AA1", "P", "T"]);
        assert_eq!(to_kokoro(&letter_to_sound("shine"), Accent::Us), "ʃˈIn");
        assert_eq!(to_kokoro(&letter_to_sound("knight"), Accent::Us), "nˈIt");
    }

    #[test]
    fn tokenize_drops_unknown_symbols() {
        assert_eq!(tokenize("hˈA!"), vec![50, 156, 24, 5]);
        assert_eq!(tokenize("a\nb"), vec![43, 44]);
    }
}
