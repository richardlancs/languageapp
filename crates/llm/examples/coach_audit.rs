//! Coach audit harness (P2-ENG-5, `qa/coach/`).
//!
//! Synthesises ScoringResult-shaped fixtures from the content bank with
//! L1-typical errors injected from `content/l1_profiles/`, runs the real rule
//! composer and the coach, and checks every provider output for hallucinated
//! words and sounds with a checker that is independent of the guardrail.
//! Writes per-sample JSONL, a summary, a human audit sheet and a rater sheet
//! (coach vs template, blinded A/B).
//!
//! ```text
//! cargo run -p clearspeak-llm --release --example coach_audit -- \
//!     --provider ollama --n 500 --seed 7 --out qa/coach/out --rater qa/coach/rater
//! ```
//!
//! `--provider` is `ollama` (default; needs `ollama serve`), `fake` or `off`.
//! Claude is never used here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clearspeak_domain::{
    AudioQuality, CefrLevel, CoachRequest, CoachSkillHistory, CoachSource, PhoneError, PhoneScore,
    Phoneme, ScoringResult, Trend, WordScore,
};
use clearspeak_engine::FeedbackComposer;
use clearspeak_llm::{
    Coach, CoachConfig, CoachOutcome, CoachProvider, DEFAULT_OLLAMA_MODEL, DEFAULT_OLLAMA_URL,
    FakeProvider, OllamaProvider, coach_request, parse_phoneme,
};
use serde::Deserialize;
use serde_json::{Value, json};

const L1S: [&str; 6] = ["zh", "yue", "ja", "ko", "vi", "hi"];

struct Args {
    provider: String,
    n: usize,
    seed: u64,
    content: PathBuf,
    out: PathBuf,
    rater: PathBuf,
    rater_pairs: usize,
    timeout_ms: u64,
}

fn args() -> Args {
    let mut a = Args {
        provider: "ollama".into(),
        n: 500,
        seed: 7,
        content: PathBuf::from("content"),
        out: PathBuf::from("qa/coach/out"),
        rater: PathBuf::from("qa/coach/rater"),
        rater_pairs: 120,
        timeout_ms: 20_000,
    };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i + 1 < v.len() {
        let val = v[i + 1].clone();
        match v[i].as_str() {
            "--provider" => a.provider = val,
            "--n" => a.n = val.parse().expect("--n"),
            "--seed" => a.seed = val.parse().expect("--seed"),
            "--content" => a.content = val.into(),
            "--out" => a.out = val.into(),
            "--rater" => a.rater = val.into(),
            "--rater-pairs" => a.rater_pairs = val.parse().expect("--rater-pairs"),
            "--timeout-ms" => a.timeout_ms = val.parse().expect("--timeout-ms"),
            other => panic!("unknown flag {other}"),
        }
        i += 2;
    }
    a
}

/// xorshift64*: deterministic, dependency-free.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or(0)
    }
    fn unit(&mut self) -> f32 {
        (self.next() % 10_000) as f32 / 10_000.0
    }
}

#[derive(Deserialize, Clone)]
struct BankWord {
    word: String,
    us: String,
}

#[derive(Deserialize, Clone)]
struct BankItem {
    content_id: String,
    text: String,
    words: Vec<BankWord>,
    #[serde(default)]
    l1_tags: Vec<String>,
    level: CefrLevel,
}

fn load_bank(content: &Path) -> Vec<BankItem> {
    let mut out = Vec::new();
    for f in ["words.jsonl", "sentences.jsonl", "minimal_pairs.jsonl"] {
        let text = std::fs::read_to_string(content.join("bank").join(f)).expect("bank file");
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            out.push(serde_json::from_str(line).expect("bank line"));
        }
    }
    out
}

#[derive(Debug, Clone)]
enum Rule {
    Sub(Phoneme, Vec<Phoneme>),
    Del(Phoneme, String),
    Dist(Phoneme),
    Ins(Vec<Phoneme>, String),
}

fn phs(v: &Value) -> Vec<Phoneme> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()?.parse().ok()).collect(),
        Value::String(s) => s.parse().ok().into_iter().collect(),
        _ => Vec::new(),
    }
}

fn load_rules(content: &Path) -> HashMap<String, Vec<Rule>> {
    let mut rules = HashMap::new();
    for l1 in L1S {
        let path = content.join("l1_profiles").join(format!("{l1}.yaml"));
        let y: Value = serde_yaml::from_str(&std::fs::read_to_string(path).expect("profile"))
            .expect("profile yaml");
        let mut r = Vec::new();
        let list = |k: &str| y[k].as_array().cloned().unwrap_or_default();
        for e in list("substitutions") {
            for t in phs(&e["target"]) {
                r.push(Rule::Sub(t, phs(&e["replacements"])));
            }
        }
        for e in list("vowel_mergers") {
            let p = phs(&e["pair"]);
            if p.len() == 2 {
                r.push(Rule::Sub(p[0], vec![p[1]]));
                r.push(Rule::Sub(p[1], vec![p[0]]));
            }
        }
        for e in list("deletions") {
            let ctx = e["context"].as_str().unwrap_or("any").to_owned();
            for t in phs(&e["target"]) {
                r.push(Rule::Del(t, ctx.clone()));
            }
        }
        for e in list("distortions") {
            for t in phs(&e["target"]) {
                r.push(Rule::Dist(t));
            }
        }
        for e in list("insertions") {
            let ctx = e["context"].as_str().unwrap_or("any").to_owned();
            r.push(Rule::Ins(phs(&e["inserted"]), ctx));
        }
        rules.insert(l1.to_owned(), r);
    }
    rules
}

fn phones_of(us: &str) -> Vec<Phoneme> {
    us.split_whitespace()
        .filter_map(|t| t.trim_end_matches(['0', '1', '2']).parse().ok())
        .collect()
}

fn ok_phone(p: Phoneme, rng: &mut Rng) -> PhoneScore {
    PhoneScore {
        expected: p,
        recognized: Some(p),
        start_ms: 0,
        end_ms: 0,
        gop: -0.3,
        score_0_100: 82 + u8::try_from(rng.below(16)).unwrap_or(0),
        error: None,
        confidence: 0.9,
        level: None,
        p_accented: None,
        p_wrong: None,
    }
}

/// One synthetic attempt with injected L1-typical errors.
fn synth(item: &BankItem, rules: &[Rule], rng: &mut Rng) -> (ScoringResult, usize) {
    let mut words: Vec<WordScore> = item
        .words
        .iter()
        .map(|w| WordScore {
            text: w.word.clone(),
            start_ms: 0,
            end_ms: 0,
            score_0_100: 0,
            stress: None,
            phones: phones_of(&w.us)
                .into_iter()
                .map(|p| ok_phone(p, rng))
                .collect(),
        })
        .collect();
    // Opportunities: (word, phone, rule index).
    let mut opps: Vec<(usize, usize, usize)> = Vec::new();
    for (wi, w) in words.iter().enumerate() {
        let n = w.phones.len();
        for (pi, ph) in w.phones.iter().enumerate() {
            let p = ph.expected;
            let is_final = pi + 1 == n;
            let next_cons = w.phones.get(pi + 1).is_some_and(|x| !x.expected.is_vowel());
            for (ri, r) in rules.iter().enumerate() {
                let hit = match r {
                    Rule::Sub(t, repl) => *t == p && !repl.is_empty(),
                    Rule::Del(t, ctx) => {
                        *t == p && (ctx == "any" || (ctx == "coda" && is_final) || ctx == "cluster")
                    }
                    Rule::Dist(t) => *t == p,
                    Rule::Ins(ins, ctx) => {
                        !ins.is_empty()
                            && !p.is_vowel()
                            && ((ctx == "word_final" && is_final)
                                || (ctx == "cluster" && next_cons))
                    }
                };
                if hit {
                    opps.push((wi, pi, ri));
                }
            }
        }
    }
    // 8% clean attempts exercise the encouragement path.
    let want = if rng.unit() < 0.08 {
        0
    } else {
        1 + rng.below(3)
    };
    let mut injected = 0;
    let mut used: HashSet<(usize, usize)> = HashSet::new();
    for _ in 0..want * 4 {
        if injected >= want || opps.is_empty() {
            break;
        }
        let (wi, pi, ri) = opps[rng.below(opps.len())];
        if !used.insert((wi, pi)) {
            continue;
        }
        let ph = &mut words[wi].phones[pi];
        ph.score_0_100 = 20 + u8::try_from(rng.below(30)).unwrap_or(0);
        ph.confidence = 0.75 + rng.unit() * 0.2;
        match &rules[ri] {
            Rule::Sub(_, repl) => {
                ph.recognized = Some(repl[rng.below(repl.len())]);
                ph.error = Some(PhoneError::Substitution);
            }
            Rule::Del(..) => {
                ph.recognized = None;
                ph.error = Some(PhoneError::Deletion);
            }
            Rule::Dist(_) => ph.error = Some(PhoneError::Distortion),
            Rule::Ins(ins, _) => {
                ph.recognized = Some(ins[rng.below(ins.len())]);
                ph.error = Some(PhoneError::Insertion);
            }
        }
        injected += 1;
    }
    let mut total = 0u32;
    let mut count = 0u32;
    for w in &mut words {
        let s: u32 = w.phones.iter().map(|p| u32::from(p.score_0_100)).sum();
        let n = u32::try_from(w.phones.len().max(1)).unwrap_or(1);
        w.score_0_100 = u8::try_from(s / n).unwrap_or(100);
        total += s;
        count += u32::try_from(w.phones.len()).unwrap_or(0);
    }
    let result = ScoringResult {
        attempt_id: uuid::Uuid::from_u64_pair(rng.next(), rng.next()),
        model_version: "synthetic-audit".into(),
        audio_quality: AudioQuality {
            snr_db: 28.0,
            clipped: false,
            too_short: false,
        },
        words,
        prosody: None,
        overall_0_100: u8::try_from(total / count.max(1)).unwrap_or(100),
        utterance_check: None,
        strictness: None,
    };
    (result, injected)
}

fn ui_for(l1: &str, rng: &mut Rng) -> String {
    if rng.unit() < 0.5 {
        return "en".into();
    }
    match l1 {
        "yue" => "zh-Hant",
        other => other,
    }
    .to_owned()
}

fn history(req: &CoachRequest, rng: &mut Rng) -> Vec<CoachSkillHistory> {
    req.findings
        .iter()
        .map(|f| CoachSkillHistory {
            skill_id: f.skill_id.clone(),
            p_mastery: (rng.unit() < 0.8).then(|| 0.1 + rng.unit() * 0.8),
            attempts: u32::try_from(rng.below(25)).unwrap_or(0),
            trend: match rng.below(4) {
                0 => None,
                1 => Some(Trend::Improving),
                2 => Some(Trend::Stable),
                _ => Some(Trend::Declining),
            },
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Independent hallucination checker (deliberately separate from the guardrail).

fn norm(w: &str) -> String {
    w.replace('’', "'")
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn whole_word(text: &str, w: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .any(|t| t.eq_ignore_ascii_case(w))
}

const STOP: &[&str] = &[
    "the", "and", "you", "see", "good", "day", "now", "yes", "man", "top", "sun", "book", "think",
    "right", "light", "very", "food", "boy", "pen", "fan", "hat", "sit", "bed", "this", "can",
    "say", "way", "not", "but", "for", "are", "out", "with", "say",
];

struct Audit {
    issues: Vec<String>,
    off_finding_words: Vec<String>,
}

fn spans(msg: &str, open: char, close: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = msg.char_indices();
    while let Some((i, c)) = it.next() {
        if c == open
            && let Some(j) = msg[i + c.len_utf8()..].find(close)
        {
            let inner = &msg[i + c.len_utf8()..i + c.len_utf8() + j];
            if inner.chars().count() <= 40 {
                out.push(inner.to_owned());
            }
            let skip = inner.chars().count() + 1;
            for _ in 0..skip {
                it.next();
            }
        }
    }
    out
}

fn audit(req: &CoachRequest, message: &str, words: &[String], phonemes: &[String]) -> Audit {
    let mut issues = Vec::new();
    let allowed_words: HashSet<String> = req.words.iter().map(|w| norm(w)).collect();
    let finding_words: HashSet<String> = req.findings.iter().map(|f| norm(&f.word)).collect();
    let allowed_ph: HashSet<Phoneme> = req
        .findings
        .iter()
        .flat_map(|f| [f.expected, f.recognized])
        .flatten()
        .collect();
    let tips: String = req
        .findings
        .iter()
        .map(|f| f.template_tip.clone())
        .collect::<Vec<_>>()
        .join(" ");
    for w in words {
        if !allowed_words.contains(&norm(w)) {
            issues.push(format!("declared word {w:?} not in input"));
        }
    }
    for p in phonemes {
        match parse_phoneme(p) {
            Some(ph) if allowed_ph.contains(&ph) => {}
            _ => issues.push(format!("declared sound {p:?} not in input")),
        }
    }
    let mut quoted = Vec::new();
    for (o, c) in [
        ('"', '"'),
        ('“', '”'),
        ('「', '」'),
        ('『', '』'),
        ('«', '»'),
    ] {
        quoted.extend(spans(message, o, c));
    }
    for q in quoted {
        let qn = norm(&q);
        if allowed_words.contains(&qn)
            || tips.contains(&format!("\"{q}\"")) && q.chars().count() <= 2
        {
            continue;
        }
        if let Some(p) = parse_phoneme(&q) {
            if !allowed_ph.contains(&p) {
                issues.push(format!("quoted sound {q:?} not in input"));
            }
            continue;
        }
        for t in q.split(|c: char| !(c.is_ascii_alphabetic() || c == '\'')) {
            if t.is_empty() || allowed_words.contains(&norm(t)) {
                continue;
            }
            if parse_phoneme(t).is_some_and(|p| allowed_ph.contains(&p)) {
                continue;
            }
            if t.chars().all(|c| c.is_ascii_alphabetic()) {
                issues.push(format!("quoted word {t:?} not in input"));
            }
        }
    }
    for (o, c) in [('/', '/'), ('[', ']')] {
        for s in spans(message, o, c) {
            if s.is_empty()
                || s.chars().count() > 6
                || s.contains(' ')
                || s.chars().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            match parse_phoneme(&s) {
                Some(p) if allowed_ph.contains(&p) => {}
                Some(_) => issues.push(format!("sound {o}{s}{c} not in input")),
                None if tips.contains(&format!("{o}{s}{c}")) => {}
                None => issues.push(format!("unknown sound {o}{s}{c}")),
            }
        }
    }
    for t in strip_phonetic(message)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.is_ascii())
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .iter()
        .map(String::as_str)
    {
        if (1..=2).contains(&t.len())
            && t.chars().all(|c| c.is_ascii_uppercase())
            && let Some(p) = parse_phoneme(t)
            && !allowed_ph.contains(&p)
        {
            issues.push(format!("ARPAbet {t} not in input"));
        }
    }
    // Example words that the template tips carry (`as in "see"`) leaking in.
    // In an English or Vietnamese UI only an introduced example ("as in see")
    // counts: the same word may be ordinary English there.
    let lower = message.to_lowercase();
    let ascii_ui = matches!(req.ui_lang.split('-').next().unwrap_or("en"), "en" | "vi");
    for w in example_words(&tips) {
        let introduced = ["as in ", "like ", "like in ", "như trong ", "như "]
            .iter()
            .any(|p| lower.contains(&format!("{p}{w}")));
        if !allowed_words.contains(&w) && (introduced || (!ascii_ui && whole_word(&lower, &w))) {
            issues.push(format!("example word {w:?} leaked from the tips"));
        }
    }
    let ui = req.ui_lang.split('-').next().unwrap_or("en");
    if matches!(ui, "zh" | "ja" | "ko" | "hi") {
        for t in strip_phonetic(message)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| t.is_ascii())
            .map(str::to_owned)
            .collect::<Vec<_>>()
            .iter()
            .map(String::as_str)
        {
            if t.is_empty() || !t.chars().any(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            let ok = allowed_words.contains(&norm(t))
                || parse_phoneme(t).is_some_and(|p| allowed_ph.contains(&p))
                || ["l1", "ok", "a1", "a2", "b1", "b2", "c1", "c2"]
                    .contains(&t.to_lowercase().as_str());
            if !ok {
                issues.push(format!("English word {t:?} not in input"));
            }
        }
    }
    // Not hallucinations, but worth a look: utterance words that are not findings.
    let off_finding_words = allowed_words
        .iter()
        .filter(|w| !finding_words.contains(*w) && w.len() >= 3 && !STOP.contains(&w.as_str()))
        .filter(|w| {
            spans(message, '"', '"')
                .iter()
                .chain(spans(message, '“', '”').iter())
                .any(|q| norm(q) == **w)
        })
        .cloned()
        .collect();
    Audit {
        issues,
        off_finding_words,
    }
}

fn example_words(tips: &str) -> Vec<String> {
    let mut out = Vec::new();
    for pat in ["as in \"", "like \""] {
        let mut rest = tips;
        while let Some(i) = rest.find(pat) {
            let after = &rest[i + pat.len()..];
            if let Some(j) = after.find('"') {
                let w = norm(&after[..j]);
                if w.chars().count() > 2 && !out.contains(&w) {
                    out.push(w);
                }
            }
            rest = after;
        }
    }
    out
}

fn strip_phonetic(msg: &str) -> String {
    let mut t = msg.to_owned();
    for (o, c) in [('/', '/'), ('[', ']')] {
        for s in spans(msg, o, c) {
            t = t.replace(&format!("{o}{s}{c}"), " ");
        }
    }
    t
}

fn raw_fields(raw: &str) -> Option<(String, Vec<String>, Vec<String>)> {
    let t = raw.trim();
    let s = t.find('{')?;
    let e = t.rfind('}')?;
    let v: Value = serde_json::from_str(t.get(s..=e)?).ok()?;
    let strs = |k: &str| {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    Some((
        v["message"].as_str()?.to_owned(),
        strs("words"),
        strs("phonemes"),
    ))
}

fn pct(n: usize, d: usize) -> f64 {
    if d == 0 {
        0.0
    } else {
        (n as f64) * 100.0 / (d as f64)
    }
}

fn quantile(sorted: &[u64], q: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let i = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn reason_class(r: &str) -> String {
    if r.contains("timed out") {
        "timeout".into()
    } else if r.contains("unavailable") {
        "unavailable".into()
    } else if r.contains("not in the UI language") {
        "guardrail: wrong language".into()
    } else if r.contains("is not in the input") || r.contains("not a known phoneme") {
        "guardrail: ungrounded mention".into()
    } else if r.contains("guardrail") {
        "guardrail: schema/format".into()
    } else {
        "other".into()
    }
}

fn csv(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn findings_summary(req: &CoachRequest) -> String {
    req.findings
        .iter()
        .map(|f| {
            format!(
                "{}: {} -> {} ({})",
                f.word,
                f.expected.map_or("-", |p| p.as_str()),
                f.recognized.map_or("-", |p| p.as_str()),
                f.error
                    .map_or("-".to_owned(), |e| format!("{e:?}").to_lowercase())
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let a = args();
    let composer = FeedbackComposer::load(&a.content).expect("content loads");
    let bank = load_bank(&a.content);
    let rules = load_rules(&a.content);
    let provider: Option<Arc<dyn CoachProvider>> = match a.provider.as_str() {
        "off" => None,
        "fake" => Some(Arc::new(FakeProvider::grounded())),
        "ollama" => Some(Arc::new(OllamaProvider::new(
            std::env::var("OLLAMA_URL").unwrap_or_else(|_| DEFAULT_OLLAMA_URL.into()),
            std::env::var("OLLAMA_MODEL").unwrap_or_else(|_| DEFAULT_OLLAMA_MODEL.into()),
        ))),
        other => panic!("provider {other} is not allowed in the audit"),
    };
    let model = provider
        .as_ref()
        .map_or("none".to_owned(), |p| p.model().to_owned());
    // Cache off: every sample is a fresh provider call.
    let coach = Coach::new(
        provider,
        CoachConfig {
            timeout_ms: a.timeout_ms,
            cache_capacity: 0,
            ..CoachConfig::default()
        },
    );
    std::fs::create_dir_all(&a.out).expect("out dir");
    std::fs::create_dir_all(&a.rater).expect("rater dir");
    let mut rng = Rng(a.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);

    let mut samples: Vec<(
        CoachRequest,
        String,
        CoachOutcome,
        Audit,
        Option<Audit>,
        String,
    )> = Vec::new();
    let mut lines = String::new();
    let started = std::time::Instant::now();
    let mut i = 0usize;
    let mut tries = 0usize;
    while samples.len() < a.n && tries < a.n * 5 {
        tries += 1;
        let l1 = L1S[i % L1S.len()];
        let pool: Vec<&BankItem> = bank
            .iter()
            .filter(|b| b.l1_tags.iter().any(|t| t == l1))
            .collect();
        let item = pool[rng.below(pool.len())];
        let (result, _injected) = synth(item, &rules[l1], &mut rng);
        let ui = ui_for(l1, &mut rng);
        let tips = composer.compose(&result, Some(l1), &ui);
        let mut req = coach_request(
            &result,
            &tips,
            &item.text,
            Some(l1),
            Some(item.level),
            &ui,
            &[],
        );
        if req.findings.is_empty() && rng.unit() < 0.8 {
            continue; // keep clean attempts rare (about 8% before this filter)
        }
        req.history = history(&req, &mut rng);
        i += 1;
        let outcome = coach.coach_detailed(&req, &tips).await;
        let template_text = clearspeak_llm::template_message(&req, &tips).text;
        let raw_audit = outcome
            .raw
            .as_deref()
            .and_then(raw_fields)
            .map(|(m, w, p)| audit(&req, &m, &w, &p));
        let delivered_audit = audit(
            &req,
            &outcome.message.text,
            outcome.output.as_ref().map_or(&[][..], |o| &o.words[..]),
            &outcome
                .output
                .as_ref()
                .map(|o| {
                    o.phonemes
                        .iter()
                        .map(|p| p.as_str().to_owned())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
        );
        let rec = json!({
            "sample": samples.len(),
            "content_id": item.content_id,
            "l1": l1,
            "ui_lang": ui,
            "level": item.level,
            "request": req,
            "template": template_text,
            "raw": outcome.raw,
            "source": outcome.message.source,
            "delivered": outcome.message.text,
            "fallback_reason": outcome.fallback_reason,
            "provider_ms": outcome.provider_ms,
            "tokens": [outcome.tokens.0, outcome.tokens.1],
            "raw_audit_issues": raw_audit.as_ref().map(|x| x.issues.clone()),
            "delivered_audit_issues": delivered_audit.issues,
            "off_finding_words": delivered_audit.off_finding_words,
        });
        lines.push_str(&rec.to_string());
        lines.push('\n');
        if samples.len().is_multiple_of(50) {
            eprintln!(
                "[{}/{}] {:.0}s last={}ms source={:?}",
                samples.len(),
                a.n,
                started.elapsed().as_secs_f64(),
                outcome.provider_ms,
                outcome.message.source
            );
        }
        samples.push((req, template_text, outcome, delivered_audit, raw_audit, ui));
    }
    std::fs::write(a.out.join("audit_samples.jsonl"), lines).expect("write samples");

    // ---- Summary.
    let n = samples.len();
    let called: Vec<_> = samples.iter().filter(|s| s.2.attempts > 0).collect();
    let with_output: Vec<_> = samples.iter().filter(|s| s.4.is_some()).collect();
    let raw_halluc = with_output
        .iter()
        .filter(|s| s.4.as_ref().is_some_and(|x| !x.issues.is_empty()))
        .count();
    let raw_halluc_caught = with_output
        .iter()
        .filter(|s| {
            s.4.as_ref().is_some_and(|x| !x.issues.is_empty())
                && s.2.message.source != CoachSource::Llm
        })
        .count();
    let llm: Vec<_> = samples
        .iter()
        .filter(|s| s.2.message.source == CoachSource::Llm)
        .collect();
    let delivered_halluc = llm.iter().filter(|s| !s.3.issues.is_empty()).count();
    let off_finding = llm
        .iter()
        .filter(|s| !s.3.off_finding_words.is_empty())
        .count();
    let fallback = samples
        .iter()
        .filter(|s| s.2.message.source == CoachSource::Template)
        .count();
    let guard_only = with_output
        .iter()
        .filter(|s| {
            s.4.as_ref().is_some_and(|x| x.issues.is_empty())
                && s.2.message.source == CoachSource::Template
        })
        .count();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for s in &samples {
        if let Some(r) = &s.2.fallback_reason {
            *reasons.entry(reason_class(r)).or_default() += 1;
        }
    }
    let mut lat: Vec<u64> = called.iter().map(|s| s.2.provider_ms).collect();
    lat.sort_unstable();
    let mean = if lat.is_empty() {
        0.0
    } else {
        lat.iter().sum::<u64>() as f64 / lat.len() as f64
    };
    let mut by_ui: BTreeMap<String, (usize, usize, Vec<u64>)> = BTreeMap::new();
    for s in &samples {
        let e = by_ui.entry(s.5.clone()).or_default();
        e.0 += 1;
        if s.2.message.source == CoachSource::Template {
            e.1 += 1;
        }
        if s.2.attempts > 0 {
            e.2.push(s.2.provider_ms);
        }
    }
    let by_ui_json: serde_json::Map<String, Value> = by_ui
        .into_iter()
        .map(|(k, (t, f, mut l))| {
            l.sort_unstable();
            (k, json!({"samples": t, "fallback_pct": pct(f, t), "p50_ms": quantile(&l, 0.5), "p95_ms": quantile(&l, 0.95)}))
        })
        .collect();
    let keys: HashSet<String> = samples
        .iter()
        .map(|s| clearspeak_llm::cache_key(&s.0))
        .collect();
    let mut tokens_out: Vec<u32> = called.iter().filter_map(|s| s.2.tokens.1).collect();
    tokens_out.sort_unstable();
    let summary = json!({
        "provider": a.provider,
        "model": model,
        "samples": n,
        "seed": a.seed,
        "timeout_ms": a.timeout_ms,
        "provider_calls": called.len(),
        "provider_outputs_parsed": with_output.len(),
        "raw_hallucination": {"count": raw_halluc, "pct_of_parsed_outputs": pct(raw_halluc, with_output.len()),
            "rejected_by_guardrail": raw_halluc_caught},
        "delivered": {"llm": llm.len(), "template_fallback": fallback, "fallback_pct": pct(fallback, n),
            "hallucinations_in_llm_messages": delivered_halluc,
            "llm_messages_quoting_non_finding_words": off_finding},
        "guardrail_rejections_without_audit_issue": guard_only,
        "fallback_reasons": reasons,
        "latency_ms": {"mean": mean.round(), "p50": quantile(&lat, 0.5), "p90": quantile(&lat, 0.9),
            "p95": quantile(&lat, 0.95), "p99": quantile(&lat, 0.99), "max": lat.last().copied().unwrap_or(0)},
        "output_tokens_p50": tokens_out.get(tokens_out.len() / 2),
        "by_ui_lang": by_ui_json,
        "cache": {"distinct_keys": keys.len(), "key_hit_rate_upper_bound_pct": pct(n - keys.len(), n)},
        "wall_s": started.elapsed().as_secs(),
    });
    std::fs::write(
        a.out.join("audit_summary.json"),
        serde_json::to_string_pretty(&summary).unwrap(),
    )
    .expect("write summary");

    // ---- Human audit sheet (every sample).
    let mut sheet = String::from(
        "sample,l1,ui_lang,item_text,words,findings,delivered_source,delivered_text,auto_flags,human_hallucination_yes_no,notes\n",
    );
    for (k, s) in samples.iter().enumerate() {
        let _ = writeln!(
            sheet,
            "{k},{},{},{},{},{},{:?},{},{},,",
            s.0.l1.as_deref().unwrap_or("-"),
            s.5,
            csv(&s.0.item_text),
            csv(&s.0.words.join(" ")),
            csv(&findings_summary(&s.0)),
            s.2.message.source,
            csv(&s.2.message.text),
            csv(&s.3.issues.join("; ")),
        );
    }
    std::fs::write(a.out.join("human_audit_sheet.csv"), sheet).expect("write sheet");

    // ---- Rater sheet: coach vs template, blinded and shuffled.
    let mut pool: Vec<usize> = (0..n)
        .filter(|&k| {
            samples[k].2.message.source == CoachSource::Llm && !samples[k].1.trim().is_empty()
        })
        .collect();
    for k in (1..pool.len()).rev() {
        pool.swap(k, rng.below(k + 1));
    }
    pool.truncate(a.rater_pairs);
    let mut sheet = String::from(
        "pair_id,l1,ui_lang,level,item_text,errors_found,option_a,option_b,preferred_a_b_or_tie,comment\n",
    );
    let mut key = String::from("pair_id,sample,option_a_source,option_b_source\n");
    let mut rows = String::new();
    for (pid, &k) in pool.iter().enumerate() {
        let s = &samples[k];
        let coach_first = rng.unit() < 0.5;
        let (oa, ob) = if coach_first {
            (s.2.message.text.as_str(), s.1.as_str())
        } else {
            (s.1.as_str(), s.2.message.text.as_str())
        };
        let level = s.0.level.map_or("-".to_owned(), |l| format!("{l:?}"));
        let _ = writeln!(
            sheet,
            "{pid},{},{},{level},{},{},{},{},,",
            s.0.l1.as_deref().unwrap_or("-"),
            s.5,
            csv(&s.0.item_text),
            csv(&findings_summary(&s.0)),
            csv(oa),
            csv(ob)
        );
        let _ = writeln!(
            key,
            "{pid},{k},{},{}",
            if coach_first { "coach" } else { "template" },
            if coach_first { "template" } else { "coach" }
        );
        let _ = writeln!(
            rows,
            "<tr data-pair=\"{pid}\"><td>{pid}</td><td>{}<br>{}<br>{level}</td><td><b>{}</b><br><small>{}</small></td>\
             <td lang=\"{ui}\">{}</td><td lang=\"{ui}\">{}</td>\
             <td><label><input type=radio name=p{pid} value=A> A</label><br><label><input type=radio name=p{pid} value=B> B</label><br>\
             <label><input type=radio name=p{pid} value=tie> tie</label></td><td><textarea name=c{pid} rows=3></textarea></td></tr>",
            html(s.0.l1.as_deref().unwrap_or("-")),
            html(&s.5),
            html(&s.0.item_text),
            html(&findings_summary(&s.0)),
            html(oa),
            html(ob),
            ui = html(&s.5),
        );
    }
    std::fs::write(a.rater.join("rater_sheet.csv"), sheet).expect("rater csv");
    std::fs::write(a.rater.join("rater_key.csv"), key).expect("rater key");
    std::fs::write(
        a.rater.join("rater_sheet.html"),
        rater_html(&rows, pool.len()),
    )
    .expect("rater html");

    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
}

fn rater_html(rows: &str, n: usize) -> String {
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Coach rater sheet</title>
<style>
:root {{ --bg:#fff; --fg:#1a1a1a; --muted:#666; --line:#ddd; --head:#f4f4f4; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg:#161616; --fg:#eee; --muted:#aaa; --line:#333; --head:#222; }} }}
body {{ background:var(--bg); color:var(--fg); font:15px/1.45 system-ui,sans-serif; margin:0 16px 48px; }}
table {{ border-collapse:collapse; width:100%; }} td,th {{ border:1px solid var(--line); padding:8px; vertical-align:top; }}
th {{ background:var(--head); position:sticky; top:0; }} small {{ color:var(--muted); }} textarea {{ width:100%; }}
.bar {{ position:sticky; bottom:0; background:var(--head); padding:10px; border-top:1px solid var(--line); }}
</style></head><body>
<h1>Coach vs template: which feedback would help you more?</h1>
<p>{n} pairs. For each row, read the errors the system found, then pick the feedback (A or B) you would rather get as a learner: clearer, more helpful, kinder, and correct. Pick "tie" if they are equally good. A and B are in random order. When done, press Export and send the CSV file back.</p>
<table><thead><tr><th>#</th><th>L1 / UI / level</th><th>Item and errors found</th><th>A</th><th>B</th><th>Preferred</th><th>Comment</th></tr></thead>
<tbody>
{rows}</tbody></table>
<div class="bar"><label>Rater ID <input id="rater" size="10"></label> <button id="export">Export CSV</button> <span id="count"></span></div>
<script>
const rows=[...document.querySelectorAll('tr[data-pair]')];
function count(){{document.getElementById('count').textContent=rows.filter(r=>r.querySelector('input:checked')).length+' / '+rows.length+' rated';}}
document.addEventListener('change',count);count();
document.getElementById('export').onclick=()=>{{
  const q=s=>'"'+String(s).replace(/"/g,'""')+'"';
  const rater=document.getElementById('rater').value||'anon';
  const lines=['rater,pair_id,preferred,comment'];
  rows.forEach(r=>{{const id=r.dataset.pair;const c=r.querySelector('input:checked');
    lines.push([q(rater),id,c?c.value:'',q(r.querySelector('textarea').value)].join(','));}});
  const a=document.createElement('a');a.href=URL.createObjectURL(new Blob([lines.join('\n')],{{type:'text/csv'}}));
  a.download='coach_ratings_'+rater+'.csv';a.click();
}};
</script></body></html>
"#
    )
}
