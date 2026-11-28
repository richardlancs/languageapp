//! Partner prompt: the system prompt per scenario and level
//! (`content/conversation/system_prompt.md` plus the few-shot examples in
//! `content/conversation/examples.json`), the per-turn user message, the JSON
//! output schema, output parsing and the scripted fallback.
//!
//! Only scenario text, this conversation's turn texts, the learner's L1 and
//! level are sent. The system prompt is identical for every turn of a
//! conversation, so Ollama reuses its prompt cache across turns.

use std::sync::OnceLock;

use clearspeak_domain::{CefrLevel, Recast, TurnRole};
use serde::{Deserialize, Serialize};

use crate::guard::max_words;
use crate::{LlmError, PartnerReply, PartnerRequest, ScenarioExtras, WeakWord, words};

const SYSTEM_TEMPLATE: &str = include_str!("../../../content/conversation/system_prompt.md");
const EXAMPLES_JSON: &str = include_str!("../../../content/conversation/examples.json");

/// Words never used as recasts (too short or function words).
const NO_RECAST: &[&str] = &[
    "the", "and", "you", "your", "that", "this", "with", "have", "for", "are", "was", "were",
    "but", "not", "can", "will", "would", "could", "there", "they", "them", "what", "when", "very",
    "just", "like", "about", "from", "yes", "okay",
];

#[derive(Deserialize)]
struct Example {
    input: String,
    output: String,
}

fn examples() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        let ex: Vec<Example> = serde_json::from_str(EXAMPLES_JSON).unwrap_or_default();
        let mut s = String::new();
        if !ex.is_empty() {
            s.push_str("\n\nExamples from other scenes (do not reuse their content):");
            for (i, e) in ex.iter().enumerate() {
                s.push_str(&format!(
                    "\nInput {n}: {}\nOutput {n}: {}",
                    e.input,
                    e.output,
                    n = i + 1
                ));
            }
        }
        s
    })
}

/// The learner level the prompt targets: the request's, else the scenario's.
pub fn effective_level(request: &PartnerRequest) -> CefrLevel {
    request.level.unwrap_or(request.scenario.level)
}

/// The system prompt for this scenario, level and L1.
pub fn system_prompt(request: &PartnerRequest, extras: &ScenarioExtras) -> String {
    let s = &request.scenario;
    let level = effective_level(request);
    let vocab = extras.vocabulary_for(level, &s.target_words);
    let goals = if extras.goals.is_empty() {
        format!("1. {}", s.goal)
    } else {
        extras
            .goals
            .iter()
            .enumerate()
            .map(|(i, g)| format!("{}. {g}", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let name = if extras.persona.name.is_empty() {
        "the partner"
    } else {
        extras.persona.name.as_str()
    };
    let setting = if extras.setting.is_empty() {
        s.description.as_str()
    } else {
        extras.setting.as_str()
    };
    let mut out = SYSTEM_TEMPLATE
        .trim()
        .replace("{persona_name}", name)
        .replace("{partner_role}", &s.partner_role.to_lowercase())
        .replace("{persona_description}", extras.persona.description.trim())
        .replace("{setting}", setting)
        .replace("{learner_role}", &s.learner_role)
        .replace("{goal}", &s.goal)
        .replace("{goals}", &goals)
        .replace("{level}", &format!("{level:?}"))
        .replace("{vocabulary}", &vocab.join(", "))
        .replace(
            "{max_words}",
            &max_words(Some(level)).saturating_sub(5).to_string(),
        );
    if let Some(l1) = request.l1.as_deref() {
        out.push_str(&format!(
            "\nThe learner's first language is {}; use words they are likely to know.",
            clearspeak_llm::l1_name(l1)
        ));
    }
    out.push_str(examples());
    out
}

/// One prior turn in the user message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTurn {
    /// `partner` or `learner`.
    pub role: TurnRole,
    /// Text.
    pub text: String,
}

/// The per-turn input block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnInput {
    /// Earlier turns, oldest first.
    pub history: Vec<PromptTurn>,
    /// The learner's latest turn.
    pub learner_said: String,
    /// The word to recast, if any.
    pub recast_word: Option<String>,
    /// Learner turns left after this reply.
    pub turns_left: u8,
    /// Set when the learner's turn leaves the scene (see `guard::learner_off_topic`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off_topic: bool,
}

/// Whether a flagged word can be recast (a content word of 3+ letters).
pub fn recastable(word: &str) -> bool {
    let l = word.to_lowercase();
    l.len() >= 3 && !NO_RECAST.contains(&l.as_str())
}

/// The weak word to recast: the worst-scored flagged word that the learner
/// actually said and that is a content word.
pub fn recast_candidate(request: &PartnerRequest) -> Option<&WeakWord> {
    let said = words(&request.learner_text);
    request
        .weak_words
        .iter()
        .filter(|w| recastable(&w.word) && said.contains(&w.word.to_lowercase()))
        .min_by_key(|w| w.score_0_100)
}

/// The user message for one reply.
pub fn user_message(
    request: &PartnerRequest,
    extras: &ScenarioExtras,
    hint: Option<&str>,
) -> String {
    let input = TurnInput {
        history: request
            .history
            .iter()
            .rev()
            .take(12)
            .rev()
            .map(|t| PromptTurn {
                role: t.role,
                text: t.text.clone(),
            })
            .collect(),
        learner_said: request.learner_text.trim().to_owned(),
        recast_word: recast_candidate(request).map(|w| w.word.to_lowercase()),
        turns_left: request.learner_turns_left,
        off_topic: crate::guard::learner_off_topic(request, Some(extras)),
    };
    let mut s = serde_json::to_string(&input).unwrap_or_default();
    s.push_str("\nWrite your next line as JSON.");
    if input.off_topic {
        s.push_str(
            " The learner left the scene: do not answer or discuss what they asked. \
             Say one short friendly phrase, then ask a question about the scene.",
        );
    }
    if let Some(h) = hint {
        s.push_str(&format!(
            " Your previous answer broke a rule ({h}). Follow every rule this time."
        ));
    }
    s
}

/// JSON Schema of the model output (`text` first so it streams early).
pub fn output_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "required": ["text", "recasts", "wrap_up"],
        "additionalProperties": false,
        "properties": {
            "text": { "type": "string", "minLength": 1, "maxLength": crate::MAX_REPLY_CHARS },
            "recasts": { "type": "array", "items": { "type": "string" }, "maxItems": 1 },
            "wrap_up": { "type": "boolean" }
        }
    })
}

/// The raw model JSON.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RawOutput {
    /// Reply text.
    pub text: String,
    /// Recast words the model claims.
    #[serde(default)]
    pub recasts: Vec<String>,
    /// Whether the model closes.
    #[serde(default)]
    pub wrap_up: bool,
}

/// Parse the model's JSON (tolerating a code fence or text around it).
pub fn parse_output(raw: &str) -> Result<RawOutput, LlmError> {
    let start = raw.find('{');
    let end = raw.rfind('}');
    let body = match (start, end) {
        (Some(a), Some(b)) if b > a => &raw[a..=b],
        _ => return Err(LlmError::BadResponse("no JSON object".into())),
    };
    serde_json::from_str(body).map_err(|e| LlmError::BadResponse(e.to_string()))
}

/// Turn model text into a reply. Recasts and `wrap_up` are decided here, not
/// trusted from the model: the recast is the candidate word when the reply
/// really contains it, and the reply closes exactly when no turns are left.
pub fn finalize(request: &PartnerRequest, text: &str) -> PartnerReply {
    let text = up_to_first_question(&clean_text(text));
    let replied = words(&text);
    let recasts = recast_candidate(request)
        .filter(|w| replied.contains(&w.word.to_lowercase()))
        .map(|w| Recast {
            word: w.word.to_lowercase(),
            skill_id: w.skill_id.clone(),
        })
        .into_iter()
        .collect();
    PartnerReply {
        text,
        recasts,
        wrap_up: request.learner_turns_left == 0,
    }
}

/// One question per turn: drop everything after the first real question
/// (three or more words; "Really?" does not count).
pub fn up_to_first_question(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for s in crate::split_sentences(text) {
        let q = is_real_question(&s);
        out.push(s);
        if q {
            break;
        }
    }
    out.join(" ")
}

/// A sentence that asks something (ends with `?`, three or more words).
pub fn is_real_question(s: &str) -> bool {
    s.trim_end().ends_with('?') && words(s).len() >= 3
}

/// Collapse whitespace and strip quotes or a leading speaker label
/// (`"Laura: Hello."` -> `"Hello."`).
pub fn clean_text(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim().trim_matches('"').trim();
    if let Some((label, rest)) = t.split_once(':') {
        let is_name = label.len() <= 16
            && label.chars().all(char::is_alphabetic)
            && label.chars().next().is_some_and(char::is_uppercase);
        if is_name && !rest.trim().is_empty() {
            return rest.trim().trim_matches('"').trim().to_owned();
        }
    }
    t.to_owned()
}

/// The scripted reply used when the model fails twice.
pub fn fallback_reply(request: &PartnerRequest, extras: &ScenarioExtras) -> PartnerReply {
    let s = &request.scenario;
    let text = if request.learner_turns_left == 0 {
        if extras.closing_line.is_empty() {
            "Thank you, that is all for today. It was nice talking to you.".to_owned()
        } else {
            extras.closing_line.clone()
        }
    } else if extras.fallback_lines.is_empty() {
        let anchor = s.target_words.first().map_or("that", String::as_str);
        format!("I see. Could you tell me more about the {anchor}?")
    } else {
        // Rotate by turn, skipping lines already said in this conversation.
        let said: Vec<&str> = request.history.iter().map(|t| t.text.as_str()).collect();
        let n = extras.fallback_lines.len();
        let start = request.history.len() / 2;
        (0..n)
            .map(|k| &extras.fallback_lines[(start + k) % n])
            .find(|l| !said.contains(&l.as_str()))
            .unwrap_or(&extras.fallback_lines[start % n])
            .clone()
    };
    PartnerReply {
        text,
        recasts: Vec::new(),
        wrap_up: request.learner_turns_left == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_json_and_cleans_labels() {
        let r = parse_output("```json\n{\"text\":\"Hi.\",\"recasts\":[],\"wrap_up\":false}\n```")
            .unwrap();
        assert_eq!(r.text, "Hi.");
        assert!(parse_output("nope").is_err());
        assert_eq!(
            clean_text("Laura: Nice to meet you. Shall we start?"),
            "Nice to meet you. Shall we start?"
        );
        assert_eq!(
            clean_text("  \"Sure,  one   moment.\" "),
            "Sure, one moment."
        );
    }
}
