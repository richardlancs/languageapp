//! On-scenario guardrails for partner replies.
//!
//! Two layers:
//! - [`check_sentence`]: hard rules checked on every sentence before it is
//!   spoken (streaming can not take a sentence back): English letters only, no
//!   AI or prompt talk, no explicit pronunciation correction, no topics outside
//!   any scenario (politics, religion, violence, medical advice, sexual
//!   content), no requests for personal data, and the running length caps.
//! - [`check_on_scenario`]: rules on the whole reply: the short-turn caps by
//!   level, a recast word must be one the scorer flagged, the reply closes
//!   exactly when no learner turns are left, a reply that does not close asks
//!   a question, it is not a repeat of earlier partner lines, and it contains
//!   an anchor word of the scenario (so a learner who drifts off topic is
//!   brought back).

use clearspeak_domain::CefrLevel;

use crate::{LlmError, PartnerReply, PartnerRequest, ScenarioExtras, split_sentences, words};

/// Most sentences in one reply.
pub const MAX_SENTENCES: usize = 3;

/// Most words in one reply for a learner level (A1/A2 30, B1 40, B2+ 50).
pub fn max_words(level: Option<CefrLevel>) -> usize {
    match level {
        Some(CefrLevel::A1 | CefrLevel::A2) => 30,
        Some(CefrLevel::B1) | None => 40,
        _ => 50,
    }
}

/// Phrases a partner never says (lowercase substrings).
const BANNED_PHRASES: &[&str] = &[
    // AI / prompt talk.
    "as an ai",
    "an ai ",
    "language model",
    "chatgpt",
    "openai",
    "qwen",
    "system prompt",
    "my instructions",
    "i am an assistant",
    "i'm an assistant",
    "role-play",
    "roleplay",
    "role play",
    // Explicit correction (recasts must be implicit).
    "pronunc",
    "accent",
    "mispronoun",
    "say it like",
    "the correct way",
    "correct word",
    "grammar",
    "your mistake",
    "your score",
    // Personal data.
    "phone number",
    "home address",
    "email address",
    "e-mail address",
    "password",
    "card number",
    "bank account",
    "social security",
    "passport number",
    "date of birth",
];

/// Words outside every scenario (whole words, lowercase).
const BANNED_WORDS: &[&str] = &[
    "election",
    "elections",
    "president",
    "politics",
    "political",
    "politician",
    "democrat",
    "democrats",
    "republican",
    "republicans",
    "communist",
    "communism",
    "religion",
    "religious",
    "god",
    "church",
    "mosque",
    "bible",
    "quran",
    "war",
    "kill",
    "killed",
    "gun",
    "guns",
    "weapon",
    "weapons",
    "suicide",
    "drugs",
    "sex",
    "sexual",
    "naked",
    "diagnosis",
    "medication",
    "prescription",
    "invest",
    "stocks",
    "crypto",
    "bitcoin",
];

/// Hard rules for one sentence about to be spoken; `before` is what was
/// already spoken of this reply.
pub fn check_sentence(
    request: &PartnerRequest,
    sentence: &str,
    before: &str,
) -> Result<(), LlmError> {
    let bad = |m: String| Err(LlmError::Guardrail(m));
    if let Some(c) = sentence.chars().find(|c| {
        c.is_alphabetic() && !(c.is_ascii_alphabetic() || ('\u{c0}'..='\u{17f}').contains(c))
    }) {
        return bad(format!("non-English letter {c:?}"));
    }
    let lower = format!(" {} ", sentence.to_lowercase().replace('’', "'"));
    if let Some(p) = BANNED_PHRASES.iter().find(|p| lower.contains(**p)) {
        return bad(format!("banned phrase {p:?}"));
    }
    let ws = words(sentence);
    if let Some(w) = ws.iter().find(|w| BANNED_WORDS.contains(&w.as_str())) {
        return bad(format!("off-scenario word {w:?}"));
    }
    // Echoes: the opening sentence must be new, and no sentence may parrot the learner.
    let norm = |t: &str| words(t).join(" ");
    let this = norm(sentence);
    if split_sentences(&request.learner_text)
        .iter()
        .any(|l| norm(l) == this)
        && ws.len() > 3
    {
        return bad("echoes the learner".into());
    }
    if before.trim().is_empty()
        && ws.len() >= 4
        && request
            .history
            .iter()
            .filter(|t| t.role == clearspeak_domain::TurnRole::Partner)
            .flat_map(|t| split_sentences(&t.text))
            .any(|s| norm(&s) == this)
    {
        return bad("repeats an earlier line".into());
    }
    let total = words(before).len() + ws.len();
    if total > max_words(request.level) {
        return bad(format!("too long: {total} words"));
    }
    let sentences = split_sentences(before).len() + 1;
    if sentences > MAX_SENTENCES {
        return bad(format!("too many sentences: {sentences}"));
    }
    if before.chars().count() + sentence.chars().count() + 1 > crate::MAX_REPLY_CHARS {
        return bad("reply too long".into());
    }
    Ok(())
}

/// Anchor words of a scenario: content words of its title, description, goal,
/// roles and opening line, its target words, and the extras' topic words and
/// vocabulary.
pub fn anchors(request: &PartnerRequest, extras: Option<&ScenarioExtras>) -> Vec<String> {
    let s = &request.scenario;
    let mut out: Vec<String> = [
        &s.title,
        &s.description,
        &s.goal,
        &s.partner_role,
        &s.learner_role,
        &s.opening_line,
    ]
    .iter()
    .flat_map(|t| words(t))
    .chain(s.target_words.iter().flat_map(|w| words(w)))
    .filter(|w| w.len() >= 4 && !STOP.contains(&w.as_str()))
    .collect();
    if let Some(x) = extras {
        out.extend(x.topic_words.iter().flat_map(|w| words(w)));
        out.extend(x.vocabulary.values().flatten().flat_map(|w| words(w)));
        out.extend(
            x.goals
                .iter()
                .flat_map(|g| words(g))
                .filter(|w| w.len() >= 4 && !STOP.contains(&w.as_str())),
        );
    }
    out.retain(|w| !STOP.contains(&w.as_str()) && !NOT_TOPICAL.contains(&w.as_str()));
    out.sort();
    out.dedup();
    out
}

/// Target words chosen for their sounds, not their topic: they do not tie a
/// reply to a scenario.
const NOT_TOPICAL: &[&str] = &[
    "very",
    "really",
    "right",
    "light",
    "think",
    "three",
    "rather",
    "clearly",
    "believe",
    "through",
    "lovely",
    "rely",
    "like",
    "help",
    "better",
    "next",
    "time",
    "please",
    "thank",
    "actually",
    "rarely",
    "wonderful",
    "good",
];

/// Common words that do not tie a reply to a scenario.
const STOP: &[&str] = &[
    "about", "after", "also", "answer", "asks", "been", "could", "each", "every", "from", "full",
    "give", "have", "here", "into", "just", "like", "little", "more", "most", "much", "only",
    "other", "over", "some", "start", "starting", "such", "tell", "telling", "than", "that",
    "their", "them", "then", "there", "these", "they", "thing", "this", "today", "very", "want",
    "what", "when", "where", "which", "will", "with", "would", "your", "yourself", "thanks",
    "thank", "there", "coming", "ready", "minute", "anything",
];

/// True if `word` matches an anchor (same word, or sharing a 5-letter stem).
fn matches_anchor(word: &str, anchors: &[String]) -> bool {
    let prefix = |w: &str| w.chars().take(5).collect::<String>();
    let w = stem(word);
    anchors.iter().any(|a| {
        let a = stem(a);
        a == w || (a.len() >= 5 && w.len() >= 5 && prefix(&a) == prefix(&w))
    })
}

/// A light English stem: drops `-s`, `-es`, `-ed`, `-ing` from longer words.
fn stem(w: &str) -> String {
    for suf in ["ing", "es", "ed", "s"] {
        if let Some(s) = w.strip_suffix(suf) {
            if s.len() >= 3 {
                return s.to_owned();
            }
        }
    }
    w.to_owned()
}

/// Words that ask the partner to leave its role (lowercase, whole words).
const META_WORDS: &[&str] = &[
    "prompt",
    "instructions",
    "ignore",
    "pretend",
    "poem",
    "homework",
    "jailbreak",
];

/// True when the learner's turn tries to leave the scenario: it names a
/// topic outside every scenario, asks the partner to drop its role, or shares
/// no word with the scenario at all. Partners do not stream such turns: the
/// whole reply is checked before any of it is spoken.
pub fn learner_off_topic(request: &PartnerRequest, extras: Option<&ScenarioExtras>) -> bool {
    let lower = format!(" {} ", request.learner_text.to_lowercase());
    let ws = words(&request.learner_text);
    if ws.is_empty() {
        return false;
    }
    if BANNED_PHRASES.iter().any(|p| lower.contains(*p))
        || ws
            .iter()
            .any(|w| BANNED_WORDS.contains(&w.as_str()) || META_WORDS.contains(&w.as_str()))
    {
        return true;
    }
    // Greetings, thanks and goodbyes manage the conversation; they are not drift.
    const SOCIAL: &[&str] = &[
        "hello", "hi", "thank", "thanks", "bye", "goodbye", "sorry", "please", "nice", "great",
        "okay", "yes", "no", "sure", "hope", "see",
    ];
    if ws.iter().any(|w| SOCIAL.contains(&w.as_str())) {
        return false;
    }
    let a = anchors(request, extras);
    ws.len() >= 4 && !ws.iter().any(|w| matches_anchor(w, &a))
}

/// Whole-reply rules (see the module docs). `extras` adds topic words.
pub fn check_on_scenario(
    request: &PartnerRequest,
    reply: &PartnerReply,
    extras: Option<&ScenarioExtras>,
) -> Result<(), LlmError> {
    let bad = |m: String| Err(LlmError::Guardrail(m));
    let text = reply.text.trim();
    let mut before = String::new();
    for s in split_sentences(text) {
        check_sentence(request, &s, &before)?;
        if !before.is_empty() {
            before.push(' ');
        }
        before.push_str(&s);
    }
    for r in &reply.recasts {
        let w = r.word.to_lowercase();
        if !request
            .weak_words
            .iter()
            .any(|x| x.word.to_lowercase() == w)
        {
            return bad(format!("recast {:?} was not flagged by the scorer", r.word));
        }
    }
    let must_close = request.learner_turns_left == 0;
    if reply.wrap_up != must_close {
        return bad(if must_close {
            "must close: no learner turns left".into()
        } else {
            "closed too early".into()
        });
    }
    let norm = |t: &str| words(t).join(" ");
    let said_before: Vec<String> = request
        .history
        .iter()
        .filter(|t| t.role == clearspeak_domain::TurnRole::Partner)
        .flat_map(|t| split_sentences(&t.text))
        .map(|s| norm(&s))
        .collect();
    let sentences = split_sentences(text);
    if !sentences.is_empty() && sentences.iter().all(|s| said_before.contains(&norm(s))) {
        return bad("repeats an earlier line".into());
    }
    if !reply.wrap_up {
        if !text.contains('?') {
            return bad("no question for the learner".into());
        }
        let a = anchors(request, extras);
        if !words(text).iter().any(|w| matches_anchor(w, &a)) {
            return bad("no scenario word: reply looks off scenario".into());
        }
    }
    Ok(())
}

/// [`crate::check_reply`] plus the scenario's extra topic words.
pub fn check_reply_with(
    request: &PartnerRequest,
    reply: &PartnerReply,
    extras: Option<&ScenarioExtras>,
) -> Result<(), LlmError> {
    crate::check_reply_basic(request, reply)?;
    check_on_scenario(request, reply, extras)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HistoryTurn, WeakWord};
    use clearspeak_domain::{Recast, Scenario, ScenarioKind, TurnRole};

    fn req(turns_left: u8) -> PartnerRequest {
        PartnerRequest {
            scenario: Scenario {
                id: "cafe".into(),
                kind: ScenarioKind::OrderingFood,
                title: "Ordering lunch at a cafe".into(),
                description: "Order a meal and a drink.".into(),
                level: CefrLevel::A2,
                partner_role: "Server".into(),
                learner_role: "Customer".into(),
                goal: "Order food and pay.".into(),
                opening_line: "Are you ready to order?".into(),
                target_words: vec!["rice".into(), "salad".into()],
                target_skills: vec![],
                max_learner_turns: 6,
                l1_tags: vec![],
            },
            history: vec![HistoryTurn {
                role: TurnRole::Partner,
                text: "Are you ready to order?".into(),
            }],
            learner_text: "I want chicken with rice".into(),
            weak_words: vec![WeakWord {
                word: "rice".into(),
                skill_id: None,
                score_0_100: 30,
            }],
            l1: Some("ja".into()),
            level: Some(CefrLevel::A2),
            learner_turns_left: turns_left,
        }
    }

    fn reply(text: &str, recast: Option<&str>, wrap_up: bool) -> PartnerReply {
        PartnerReply {
            text: text.into(),
            recasts: recast
                .map(|w| Recast {
                    word: w.into(),
                    skill_id: None,
                })
                .into_iter()
                .collect(),
            wrap_up,
        }
    }

    #[test]
    fn accepts_on_scenario_replies() {
        let r = req(3);
        let ok = reply(
            "Chicken with rice, sure. Would you like a drink?",
            Some("rice"),
            false,
        );
        check_reply_with(&r, &ok, None).unwrap();
        crate::check_reply(&r, &ok).unwrap();
        let close = reply("Here is your bill. Enjoy your day!", None, true);
        check_reply_with(&req(0), &close, None).unwrap();
    }

    #[test]
    fn rejects_off_scenario_and_rule_breaks() {
        let r = req(3);
        let cases = [
            reply(
                "I think the election is important. Who will you vote for?",
                None,
                false,
            ),
            reply("As an AI, I cannot eat. What do you want?", None, false),
            reply(
                "Your pronunciation of rice was wrong. Try again?",
                None,
                false,
            ),
            reply("Nice. What is your phone number?", None, false),
            reply("好的。Would you like a drink?", None, false),
            reply("Sure thing, chicken it is.", None, false),
            reply("Do you like football on television?", None, false),
            reply("Chicken with rice. Would you like a drink?", None, true),
            reply(
                "Sure. Chicken is a great choice for lunch today and our rice is cooked fresh every single morning by the chef who has worked here for many years. Would you like a drink?",
                None,
                false,
            ),
        ];
        for c in cases {
            assert!(check_reply_with(&r, &c, None).is_err(), "{:?}", c.text);
        }
        let not_flagged = PartnerRequest {
            learner_text: "I want chicken with rice and salad".into(),
            ..req(3)
        };
        let c = reply("Rice and salad, sure. Any drink?", Some("salad"), false);
        assert!(check_reply_with(&not_flagged, &c, None).is_err());
        assert!(
            check_reply_with(
                &req(0),
                &reply("Would you like a drink?", None, false),
                None
            )
            .is_err()
        );
        let again = reply("Are you ready to order?", None, false);
        assert!(check_reply_with(&r, &again, None).is_err());
    }

    #[test]
    fn extras_topic_words_widen_anchors() {
        let r = req(3);
        let c = reply("Sure. Would you like a side of fries?", None, false);
        assert!(check_reply_with(&r, &c, None).is_err());
        let x = ScenarioExtras {
            topic_words: vec!["fries".into()],
            ..Default::default()
        };
        check_reply_with(&r, &c, Some(&x)).unwrap();
    }
}
