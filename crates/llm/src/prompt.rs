//! Prompt construction. The system prompt and few-shot examples live in
//! `content/coach/` and are embedded at compile time, so the system prompt is
//! byte-stable (provider-side prompt caching works) and needs no I/O.

use std::sync::OnceLock;

use clearspeak_domain::{
    CefrLevel, CoachRequest, PhoneError, Phoneme, SoundVerdict, TipSeverity, Trend,
};
use serde::{Deserialize, Serialize};

use crate::guard::primary_lang;
use crate::phon;

const SYSTEM_PROMPT: &str = include_str!("../../../content/coach/system_prompt.md");
const EXAMPLES_JSON: &str = include_str!("../../../content/coach/examples.json");

/// Opening marker of the input block in the user message.
pub const INPUT_OPEN: &str = "<coach_input>";
/// Closing marker of the input block in the user message.
pub const INPUT_CLOSE: &str = "</coach_input>";

/// A sound as shown to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSound {
    /// ARPAbet symbol.
    pub arpabet: String,
    /// IPA with slashes, as in the rule templates.
    pub ipa: String,
}

impl PromptSound {
    fn of(p: Phoneme) -> Self {
        Self {
            arpabet: p.as_str().to_owned(),
            ipa: format!("/{}/", phon::ipa(p)),
        }
    }
}

/// One finding as shown to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptFinding {
    /// Word as written.
    pub word: String,
    /// Expected sound.
    pub expected_sound: Option<PromptSound>,
    /// Sound heard (`null` = left out or word-level).
    pub heard_sound: Option<PromptSound>,
    /// Error kind.
    pub error: Option<PhoneError>,
    /// Severity.
    pub severity: TipSeverity,
    /// The rule template's tip (the model's factual source).
    pub rule_tip: String,
}

/// One sound of a word with the verdict its chip shows the learner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSoundVerdict {
    /// The sound.
    #[serde(flatten)]
    pub sound: PromptSound,
    /// `good`, `close` (almost), `miss` or `unsure` (no verdict shown).
    pub verdict: SoundVerdict,
}

/// A word of a finding with every sound's verdict (what the learner sees on the chips).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptWordVerdicts {
    /// Word as written.
    pub word: String,
    /// Its sounds in order.
    pub sounds: Vec<PromptSoundVerdict>,
}

/// One skill's history as shown to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptHistory {
    /// Skill ID.
    pub skill: String,
    /// Mastery as a percentage, if known.
    pub mastery_percent: Option<u8>,
    /// Attempts so far.
    pub attempts: u32,
    /// Seven-day trend.
    pub trend: Option<Trend>,
}

/// The whole model input. Only scores, words, L1, level and UI language: no
/// attempt or user IDs, audio, names or email.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptInput {
    /// L1 name in English (`Japanese`), if known.
    pub learner_l1: Option<String>,
    /// CEFR level.
    pub level: Option<CefrLevel>,
    /// Language the message must be written in, in English (`Japanese`).
    pub ui_language: String,
    /// Item text.
    pub item_text: String,
    /// Words of the utterance.
    pub words: Vec<String>,
    /// Overall score, 0 to 100.
    pub overall_score: u8,
    /// Errors to explain.
    pub findings: Vec<PromptFinding>,
    /// History of the finding skills.
    pub history: Vec<PromptHistory>,
    /// The finding words' sounds with their chip verdicts. Never call a word or sound
    /// clear, nice or good when its verdict is `close` or `miss`.
    #[serde(default)]
    pub sound_verdicts: Vec<PromptWordVerdicts>,
}

#[derive(Deserialize)]
struct Example {
    input: serde_json::Value,
    output: serde_json::Value,
}

/// English name of an L1 code.
pub fn l1_name(code: &str) -> String {
    match primary_lang(code).as_str() {
        "zh" => "Mandarin Chinese",
        "yue" => "Cantonese",
        "ja" => "Japanese",
        "ko" => "Korean",
        "vi" => "Vietnamese",
        "hi" => "Hindi",
        "th" => "Thai",
        "id" => "Indonesian",
        other => return other.to_owned(),
    }
    .to_owned()
}

/// English name of a UI language tag.
pub fn ui_language_name(tag: &str) -> String {
    let lower = tag.to_ascii_lowercase();
    if lower.starts_with("zh-hant") || lower == "zh-tw" || lower == "zh-hk" {
        return "Traditional Chinese".to_owned();
    }
    match primary_lang(tag).as_str() {
        "en" | "" => "English",
        "zh" => "Simplified Chinese",
        "yue" => "Cantonese (Traditional Chinese characters)",
        "ja" => "Japanese",
        "ko" => "Korean",
        "vi" => "Vietnamese",
        "hi" => "Hindi",
        "th" => "Thai",
        "id" => "Indonesian",
        other => return other.to_owned(),
    }
    .to_owned()
}

/// The model input for a request.
pub fn prompt_input(request: &CoachRequest) -> PromptInput {
    PromptInput {
        learner_l1: request.l1.as_deref().map(l1_name),
        level: request.level,
        ui_language: ui_language_name(&request.ui_lang),
        item_text: request.item_text.clone(),
        words: request.words.clone(),
        overall_score: request.overall_0_100,
        findings: request
            .findings
            .iter()
            .take(3)
            .map(|f| PromptFinding {
                word: f.word.clone(),
                expected_sound: f.expected.map(PromptSound::of),
                heard_sound: f
                    .recognized
                    .filter(|r| Some(*r) != f.expected)
                    .map(PromptSound::of),
                error: f.error,
                severity: f.severity,
                rule_tip: clean_tip(&f.template_tip),
            })
            .collect(),
        history: request
            .history
            .iter()
            .map(|h| PromptHistory {
                skill: h.skill_id.to_string(),
                mastery_percent: h
                    .p_mastery
                    .filter(|p| p.is_finite())
                    .map(|p| (p.clamp(0.0, 1.0) * 100.0).round() as u8),
                attempts: h.attempts,
                trend: h.trend,
            })
            .collect(),
        sound_verdicts: word_verdicts(request),
    }
}

/// Per finding word (first occurrence, at most 3 words), its sounds and verdicts.
fn word_verdicts(request: &CoachRequest) -> Vec<PromptWordVerdicts> {
    let mut idx: Vec<u32> = Vec::new();
    for f in request.findings.iter().take(3) {
        if !idx.contains(&f.word_index) {
            idx.push(f.word_index);
        }
    }
    idx.into_iter()
        .filter_map(|wi| {
            let sounds: Vec<PromptSoundVerdict> = request
                .sounds
                .iter()
                .filter(|s| s.word_index == wi)
                .map(|s| PromptSoundVerdict {
                    sound: PromptSound::of(s.phone),
                    verdict: s.verdict,
                })
                .collect();
            let word = request
                .sounds
                .iter()
                .find(|s| s.word_index == wi)?
                .word
                .clone();
            Some(PromptWordVerdicts { word, sounds })
        })
        .collect()
}

/// Remove example words from a rule tip (`(as in "father")`, `as in "see"`):
/// they are not part of the utterance, so the model must not repeat them.
pub fn clean_tip(tip: &str) -> String {
    let mut s = tip.to_owned();
    for open in ["(as in \"", "(like \"", "as in \"", "like in \""] {
        while let Some(start) = s.find(open) {
            let after = start + open.len();
            let Some(q) = s[after..].find('"') else { break };
            let mut end = after + q + 1;
            if let (true, Some(p)) = (open.starts_with('('), s[end..].find(')')) {
                end += p + 1;
            }
            s.replace_range(start..end, "");
        }
    }
    s.replace(" :", ":")
        .replace("  ", " ")
        .replace(" ,", ",")
        .replace(" .", ".")
}

/// The system prompt with the few-shot examples appended.
pub fn system_prompt() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        let mut s = SYSTEM_PROMPT.trim().to_owned();
        let examples: Vec<Example> = serde_json::from_str(EXAMPLES_JSON).unwrap_or_default();
        if !examples.is_empty() {
            s.push_str(
                "\n\nExamples (their words belong to those examples only; never reuse them):",
            );
            for (i, e) in examples.iter().enumerate() {
                s.push_str(&format!(
                    "\n\nExample {n} input:\n{inp}\nExample {n} output:\n{out}",
                    n = i + 1,
                    inp = e.input,
                    out = e.output
                ));
            }
        }
        s
    })
}

/// The user message: the input JSON between markers, then the instruction.
pub fn user_message(input: &PromptInput) -> String {
    let json = serde_json::to_string_pretty(input).unwrap_or_default();
    format!(
        "{INPUT_OPEN}\n{json}\n{INPUT_CLOSE}\nWrite the coach JSON for this input. \
         The message must be in {lang}.",
        lang = input.ui_language
    )
}

/// Parse the input block back out of a user message (used by the fake provider).
pub fn parse_user_message(user: &str) -> Option<PromptInput> {
    let start = user.find(INPUT_OPEN)? + INPUT_OPEN.len();
    let end = user.find(INPUT_CLOSE)?;
    serde_json::from_str(user.get(start..end)?.trim()).ok()
}
