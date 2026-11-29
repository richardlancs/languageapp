//! Grounding guardrail: everything the coach mentions must come from the input.
//!
//! Checks, on top of the declared `words`/`phonemes` lists of the output:
//!
//! * quoted spans (`"..."`, `“...”`, `「...」`, `«...»`, ...): each English
//!   token must be one of the utterance's words, or the span must spell a
//!   phoneme of the findings;
//! * phonetic spans (`/θ/`, `[ɾ]`): must spell a phoneme of the findings, or
//!   appear verbatim in a finding's template tip;
//! * bare upper-case ARPAbet symbols (`TH`, `R`): must be a phoneme of the findings;
//! * in a non-Latin UI language (zh, yue, ja, ko, hi), every Latin-letter token
//!   must be an utterance word or a finding phoneme;
//! * the message is in the UI language's script, at most 600 characters, and
//!   has no links, markup or template placeholders;
//! * praise (`clear`, `nice`, `good`, ...) never lands on a word or sound whose
//!   chip verdict is `close` or `miss` ([`check_praise`]).

use std::collections::HashSet;

use clearspeak_domain::{CoachRequest, Phoneme, SoundVerdict};

use crate::phon;

/// Maximum message length, characters.
pub const MAX_MESSAGE_CHARS: usize = 600;

const QUOTES: &[(char, char)] = &[
    ('"', '"'),
    ('“', '”'),
    ('„', '“'),
    ('「', '」'),
    ('『', '』'),
    ('«', '»'),
    ('‘', '’'),
];

/// Latin tokens accepted in a non-Latin UI message besides words and phonemes.
const LATIN_ALLOW: &[&str] = &[
    "l1", "a1", "a2", "b1", "b2", "c1", "c2", "ok", "ipa", "cefr",
];

/// The grounding context of one request.
pub(crate) struct Grounding {
    words: HashSet<String>,
    phonemes: HashSet<Phoneme>,
    tips: String,
    hints: HashSet<String>,
    ui: String,
}

/// Normalise a word for comparison: lower case, straight apostrophes, no
/// surrounding punctuation.
pub(crate) fn norm_word(w: &str) -> String {
    w.replace(['’', '‘'], "'")
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
        .trim_matches('\'')
        .to_lowercase()
}

impl Grounding {
    pub(crate) fn new(request: &CoachRequest) -> Self {
        let mut words: HashSet<String> = HashSet::new();
        for w in request
            .words
            .iter()
            .chain(request.findings.iter().map(|f| &f.word))
        {
            for t in latin_tokens(w) {
                words.insert(norm_word(&t));
            }
            words.insert(norm_word(w));
        }
        words.remove("");
        let phonemes = request
            .findings
            .iter()
            .flat_map(|f| [f.expected, f.recognized])
            .flatten()
            .collect();
        let tips = request
            .findings
            .iter()
            .map(|f| f.template_tip.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let ui = primary_lang(&request.ui_lang);
        let hints = spelling_hints(&tips);
        Self {
            words,
            phonemes,
            tips,
            hints,
            ui,
        }
    }

    pub(crate) fn word_ok(&self, w: &str) -> bool {
        self.words.contains(&norm_word(w))
    }

    pub(crate) fn phoneme_ok(&self, p: Phoneme) -> bool {
        self.phonemes.contains(&p)
    }

    /// Check a message; `Err` names the first ungrounded mention.
    pub(crate) fn check_message(&self, msg: &str) -> Result<(), String> {
        let trimmed = msg.trim();
        if trimmed.is_empty() {
            return Err("empty message".into());
        }
        if trimmed.chars().count() > MAX_MESSAGE_CHARS {
            return Err(format!(
                "message longer than {MAX_MESSAGE_CHARS} characters"
            ));
        }
        let lower = trimmed.to_lowercase();
        if lower.contains("http://") || lower.contains("https://") || lower.contains("www.") {
            return Err("message contains a link".into());
        }
        if trimmed.contains(['{', '}', '<', '>']) {
            return Err("message contains markup or a placeholder".into());
        }
        self.check_script(trimmed)?;
        for span in quoted_spans(trimmed) {
            self.check_quoted(&span)?;
        }
        for span in phonetic_spans(trimmed) {
            self.check_phonetic(&span)?;
        }
        for tok in ascii_alnum_tokens(trimmed) {
            let is_upper_symbol = tok.len() <= 2 && tok.chars().all(|c| c.is_ascii_uppercase());
            let symbol = if is_upper_symbol {
                phon::parse_arpabet(&tok)
            } else {
                None
            };
            if let Some(p) = symbol {
                if !self.phoneme_ok(p) && !self.word_ok(&tok) {
                    return Err(format!("sound {tok} is not in the input"));
                }
                continue;
            }
            if self.non_latin_ui() {
                let ok = self.word_ok(&tok)
                    || LATIN_ALLOW.contains(&tok.to_ascii_lowercase().as_str())
                    || phon::parse_arpabet(&tok).is_some_and(|p| self.phoneme_ok(p));
                if !ok {
                    return Err(format!("English word {tok:?} is not in the input"));
                }
            }
        }
        Ok(())
    }

    fn non_latin_ui(&self) -> bool {
        matches!(self.ui.as_str(), "zh" | "yue" | "ja" | "ko" | "hi")
    }

    fn check_script(&self, msg: &str) -> Result<(), String> {
        let has = |f: fn(char) -> bool| msg.chars().any(f);
        let ok = match self.ui.as_str() {
            "en" => !has(is_cjk) && !has(is_kana) && !has(is_hangul) && !has(is_devanagari),
            "zh" | "yue" => has(is_cjk) && !has(is_kana) && !has(is_hangul),
            "ja" => has(is_kana),
            "ko" => has(is_hangul),
            "hi" => has(is_devanagari),
            "vi" => msg.chars().any(|c| c.is_alphabetic() && !c.is_ascii()),
            _ => true,
        };
        if ok {
            Ok(())
        } else {
            Err(format!("message is not in the UI language {:?}", self.ui))
        }
    }

    fn check_quoted(&self, span: &str) -> Result<(), String> {
        let inner = span.trim();
        if inner.is_empty() || self.word_ok(inner) || self.hints.contains(&inner.to_lowercase()) {
            return Ok(());
        }
        if let Some(p) = phon::parse_any(inner) {
            return if self.phoneme_ok(p) {
                Ok(())
            } else {
                Err(format!("sound {inner:?} is not in the input"))
            };
        }
        for tok in latin_tokens(inner) {
            if !tok.is_ascii() {
                continue; // not an English target word (for example Vietnamese)
            }
            if self.word_ok(&tok) {
                continue;
            }
            if phon::parse_arpabet(&tok).is_some_and(|p| self.phoneme_ok(p)) {
                continue;
            }
            return Err(format!("word {tok:?} is not in the input"));
        }
        Ok(())
    }

    fn check_phonetic(&self, span: &str) -> Result<(), String> {
        let inner = span.trim_matches(|c| matches!(c, '/' | '[' | ']'));
        if let Some(p) = phon::parse_any(inner) {
            return if self.phoneme_ok(p) {
                Ok(())
            } else {
                Err(format!("sound {span} is not in the input"))
            };
        }
        if self.tips.contains(span) {
            return Ok(());
        }
        Err(format!("sound {span} is not in the input"))
    }
}

/// Short quoted spelling hints in the tips (`"ee"`, `"sh"`, `"r"`), not
/// counting example words (`as in "no"`).
fn spelling_hints(tips: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut rest = tips;
    while let Some(s) = rest.find('"') {
        let after = &rest[s + 1..];
        let Some(e) = after.find('"') else { break };
        let inner = &after[..e];
        let is_example = rest[..s].trim_end().ends_with("as in");
        if !is_example
            && (1..=2).contains(&inner.chars().count())
            && inner.chars().all(char::is_alphabetic)
        {
            out.insert(inner.to_lowercase());
        }
        rest = &after[e + 1..];
    }
    out
}

/// Primary language subtag, lower case (`zh-Hant` -> `zh`).
pub(crate) fn primary_lang(code: &str) -> String {
    code.split(['-', '_'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}
fn is_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}')
}
fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}')
}
fn is_devanagari(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{097F}')
}

/// Contents of quoted spans.
pub(crate) fn quoted_spans(msg: &str) -> Vec<String> {
    let chars: Vec<char> = msg.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(&(_, close)) = QUOTES.iter().find(|(o, _)| *o == c) {
            // A curly single quote opens only at a word start.
            if c == '‘' && i > 0 && chars[i - 1].is_alphanumeric() {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < chars.len() {
                let closes = chars[j] == close
                    && !(close == '’' && chars.get(j + 1).is_some_and(|n| n.is_alphabetic()));
                if closes {
                    break;
                }
                j += 1;
            }
            if j < chars.len() {
                out.push(chars[i + 1..j].iter().collect());
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Phonetic notation: `/x/` or `[x]` with a short, space-free inside.
pub(crate) fn phonetic_spans(msg: &str) -> Vec<String> {
    let chars: Vec<char> = msg.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (open, close) = match chars[i] {
            '/' => ('/', '/'),
            '[' => ('[', ']'),
            _ => {
                i += 1;
                continue;
            }
        };
        let mut j = i + 1;
        while j < chars.len() && j - i <= 7 && chars[j] != close && !chars[j].is_whitespace() {
            j += 1;
        }
        if j < chars.len() && chars[j] == close && j > i + 1 && j - i <= 7 {
            let inner: String = chars[i + 1..j].iter().collect();
            if !inner
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_punctuation())
            {
                out.push(format!("{open}{inner}{close}"));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Runs of Latin letters (with inner apostrophes and hyphens).
pub(crate) fn latin_tokens(s: &str) -> Vec<String> {
    let is_latin = |c: char| {
        c.is_ascii_alphabetic()
            || (c.is_alphabetic() && ('\u{00C0}'..='\u{024F}').contains(&c))
            || ('\u{1E00}'..='\u{1EFF}').contains(&c)
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let inner_join = matches!(c, '\'' | '’' | '-')
            && !cur.is_empty()
            && chars.get(i + 1).is_some_and(|n| is_latin(*n));
        if is_latin(c) || inner_join {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Words are split on any non-alphanumeric character (Unicode-aware, so
/// Vietnamese `Rất` is one non-ASCII token, not `R`), and only all-ASCII
/// tokens are kept. Phonetic spans are blanked first.
fn ascii_alnum_tokens(s: &str) -> Vec<String> {
    let mut text = s.to_owned();
    for span in phonetic_spans(s) {
        text = text.replace(&span, " ");
    }
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.is_ascii() && t.chars().any(|c| c.is_ascii_alphabetic()))
        .map(str::to_owned)
        .collect()
}

/// English praise words the coach may not attach to a sound whose chip says it needs work.
const PRAISE: &[&str] = &[
    "clear",
    "clearly",
    "nice",
    "nicely",
    "good",
    "great",
    "perfect",
    "perfectly",
    "excellent",
    "nailed",
    "accurate",
    "correct",
    "correctly",
];
/// Words that make un-addressed praise a claim about the pronunciation
/// (`That sounded perfect`), as opposed to a bare `Nice!`.
const QUALITY: &[&str] = &[
    "clear",
    "clearly",
    "perfect",
    "perfectly",
    "accurate",
    "correct",
    "correctly",
    "excellent",
    "sounded",
    "pronounced",
    "pronunciation",
];
/// Praise of the effort, not of a sound (`Good effort`, `Nice try`): always allowed.
const EFFORT: &[&str] = &[
    "effort",
    "try",
    "trying",
    "start",
    "progress",
    "keep",
    "going",
    "getting",
    "attempt",
    "overall",
    "practice",
    "practicing",
];
/// Negations that turn praise into the opposite (`not quite clear yet`).
const NEGATION: &[&str] = &[
    "not", "isn't", "wasn't", "aren't", "weren't", "never", "no", "less",
];

/// Sound verdicts of one request, for the praise check.
pub(crate) struct Verdicts {
    /// Utterance words (normalised) with their worst confident verdict.
    words: Vec<(String, SoundVerdict)>,
    /// Per sound: (word, phone, verdict).
    sounds: Vec<(String, Phoneme, SoundVerdict)>,
}

impl Verdicts {
    pub(crate) fn new(request: &CoachRequest) -> Self {
        let mut sounds: Vec<(String, Phoneme, SoundVerdict)> = request
            .sounds
            .iter()
            .map(|s| (norm_word(&s.word), s.phone, s.verdict))
            .collect();
        // Older callers send no sounds: the findings still say what needs work.
        for f in &request.findings {
            if let Some(p) = f.expected {
                let v = match f.error {
                    Some(clearspeak_domain::PhoneError::Distortion) => SoundVerdict::Close,
                    Some(_) => SoundVerdict::Miss,
                    None => continue,
                };
                let w = norm_word(&f.word);
                if !sounds.iter().any(|(sw, sp, _)| *sw == w && *sp == p) {
                    sounds.push((w, p, v));
                }
            }
        }
        let mut words: Vec<(String, SoundVerdict)> = Vec::new();
        for (w, _, v) in &sounds {
            match words.iter_mut().find(|(x, _)| x == w) {
                Some((_, worst)) => *worst = worst_of(*worst, *v),
                None => words.push((w.clone(), *v)),
            }
        }
        Self { words, sounds }
    }

    fn any_needs_work(&self) -> bool {
        self.sounds.iter().any(|(_, _, v)| v.needs_work())
    }
}

fn rank(v: SoundVerdict) -> u8 {
    match v {
        SoundVerdict::Unsure => 0,
        SoundVerdict::Good => 1,
        SoundVerdict::Close => 2,
        SoundVerdict::Miss => 3,
    }
}

fn worst_of(a: SoundVerdict, b: SoundVerdict) -> SoundVerdict {
    if rank(b) > rank(a) { b } else { a }
}

/// Clauses of a message: split at sentence ends, `;`, `but`, `while`, `although`.
fn clauses(msg: &str) -> Vec<String> {
    let mut out = Vec::new();
    for sentence in msg.split(['.', '!', '?', ';', '\n']) {
        let lower = sentence.to_lowercase();
        let mut rest = lower.as_str();
        loop {
            let cut = [" but ", " while ", " although ", " though ", ", and "]
                .iter()
                .filter_map(|m| rest.find(m).map(|i| (i, m.len())))
                .min();
            match cut {
                Some((i, n)) => {
                    out.push(rest[..i].to_owned());
                    rest = &rest[i + n..];
                }
                None => {
                    out.push(rest.to_owned());
                    break;
                }
            }
        }
    }
    out.retain(|c| !c.trim().is_empty());
    out
}

/// Lower-case word tokens of a clause (letters, digits, apostrophes).
fn tokens(clause: &str) -> Vec<String> {
    clause
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’'))
        .filter(|t| !t.is_empty())
        .map(|t| t.replace('’', "'"))
        .collect()
}

/// `Err` when the message praises a word or sound whose chip says `close` or `miss`
/// (`Nice, clear "lemon"` while the L in "lemon" is close). Per clause: praise of a
/// named sound is judged by that sound (in the named words, if any); praise of a named
/// word with no sound named by the word's worst verdict; praise naming neither is only
/// checked when it claims quality (`sounded perfect`, not `Nice!` or `Good effort`), against
/// the whole utterance. Negated praise (`not quite clear`) is fine.
/// English praise words only.
pub(crate) fn check_praise(request: &CoachRequest, msg: &str) -> Result<(), String> {
    let v = Verdicts::new(request);
    for clause in clauses(msg) {
        let toks = tokens(&clause);
        let praised = toks.iter().enumerate().any(|(i, t)| {
            PRAISE.contains(&t.as_str())
                && !toks[i.saturating_sub(3)..i]
                    .iter()
                    .any(|n| NEGATION.contains(&n.as_str()) || n.ends_with("n't"))
        });
        if !praised {
            continue;
        }
        // Words named in the clause (quoted or bare).
        let named_words: Vec<&(String, SoundVerdict)> = v
            .words
            .iter()
            .filter(|(w, _)| toks.iter().any(|t| norm_word(t) == *w))
            .collect();
        // Sounds named: /ipa/ spans, quoted symbols and bare upper-case ARPAbet.
        let original = msg
            .to_lowercase()
            .find(clause.trim())
            .and_then(|i| msg.get(i..i + clause.trim().len()))
            .unwrap_or(&clause);
        let mut named_sounds: Vec<Phoneme> = Vec::new();
        for span in phonetic_spans(original)
            .into_iter()
            .chain(quoted_spans(original))
        {
            if let Some(p) = phon::parse_any(span.trim()) {
                named_sounds.push(p);
            }
        }
        for tok in ascii_alnum_tokens(original) {
            if tok.len() <= 2
                && tok.chars().all(|c| c.is_ascii_uppercase())
                && let Some(p) = phon::parse_arpabet(&tok)
            {
                named_sounds.push(p);
            }
        }
        let bad = if !named_sounds.is_empty() {
            v.sounds.iter().any(|(w, p, verdict)| {
                named_sounds.contains(p)
                    && verdict.needs_work()
                    && (named_words.is_empty() || named_words.iter().any(|(nw, _)| nw == w))
            })
        } else if !named_words.is_empty() {
            named_words.iter().any(|(_, verdict)| verdict.needs_work())
        } else {
            toks.iter().any(|t| QUALITY.contains(&t.as_str()))
                && !toks.iter().any(|t| EFFORT.contains(&t.as_str()))
                && v.any_needs_work()
        };
        if bad {
            return Err(format!(
                "praise contradicts the sound verdicts: {:?}",
                clause.trim()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans() {
        assert_eq!(
            quoted_spans("Say “think” and \"thank\" and 「three」, don’t stop."),
            vec!["think", "thank", "three"]
        );
        assert_eq!(
            phonetic_spans("Use /θ/ not /s/, and [ɾ]. 1/2/3"),
            vec!["/θ/", "/s/", "[ɾ]"]
        );
        assert_eq!(latin_tokens("don't stop-it 舌"), vec!["don't", "stop-it"]);
    }
}
