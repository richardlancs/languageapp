//! Scenario bank, scripted-learner and guardrail tests (no network, no models).
//! The live Ollama test is `#[ignore]`d: `cargo test -p clearspeak-conversation -- --ignored`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clearspeak_conversation::eval::{Script, run_conversation};
use clearspeak_conversation::guard::learner_off_topic;
use clearspeak_conversation::{
    ConversationProvider, FakePartner, HistoryTurn, LlmPartner, OllamaPartner, PartnerRequest,
    ReplySource, ScenarioBank, TurnVoice, check_reply_with,
};
use clearspeak_domain::{CefrLevel, ScenarioKind, TurnRole};
use clearspeak_llm::FakeProvider;
use clearspeak_tts::FakeTts;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn bank() -> Arc<ScenarioBank> {
    Arc::new(ScenarioBank::load(&root().join("content/scenarios")).unwrap())
}

fn scripts() -> Vec<Script> {
    let mut v: Vec<_> = std::fs::read_dir(root().join("qa/conversation/scripts"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .collect();
    v.sort();
    v.iter().map(|p| Script::load(p).unwrap()).collect()
}

fn request(bank: &ScenarioBank, id: &str, learner: &str, left: u8) -> PartnerRequest {
    let s = bank.get(id).unwrap().clone();
    PartnerRequest {
        history: vec![HistoryTurn {
            role: TurnRole::Partner,
            text: s.opening_line.clone(),
        }],
        scenario: s,
        learner_text: learner.into(),
        weak_words: vec![],
        l1: Some("ja".into()),
        level: None,
        learner_turns_left: left,
    }
}

#[test]
fn four_scenarios_with_complete_extras() {
    let bank = bank();
    let kinds: BTreeSet<String> = bank.all().map(|s| format!("{:?}", s.kind)).collect();
    for k in [
        ScenarioKind::JobInterview,
        ScenarioKind::OrderingFood,
        ScenarioKind::PresentationQa,
        ScenarioKind::SmallTalk,
        ScenarioKind::Healthcare,
    ] {
        assert!(kinds.contains(&format!("{k:?}")), "missing {k:?}");
    }
    for s in bank.all() {
        let x = bank.extras(&s.id);
        assert!(
            !x.persona.name.is_empty() && !x.setting.is_empty(),
            "{}",
            s.id
        );
        assert!(x.goals.len() >= 3, "{}", s.id);
        assert!(
            x.vocabulary.len() >= 3,
            "{}: vocabulary for 3+ levels",
            s.id
        );
        assert!(x.min_learner_turns >= 1 && x.min_learner_turns <= s.max_learner_turns);
        assert!(s.max_learner_turns >= 6 && s.target_words.len() >= 8);
        assert!(!x.vocabulary_for(CefrLevel::C2, &[]).is_empty());
        // Every scripted line passes the guardrails it backs up.
        for (i, line) in x.fallback_lines.iter().enumerate() {
            let mut r = request(&bank, &s.id, "Okay.", 3);
            r.history.push(HistoryTurn {
                role: TurnRole::Learner,
                text: format!("turn {i}"),
            });
            let reply = clearspeak_conversation::prompt::finalize(&r, line);
            check_reply_with(&r, &reply, Some(&x))
                .unwrap_or_else(|e| panic!("{}: fallback {line:?}: {e}", s.id));
        }
        let r = request(&bank, &s.id, "Okay.", 0);
        let close = clearspeak_conversation::prompt::finalize(&r, &x.closing_line);
        check_reply_with(&r, &close, Some(&x)).unwrap();
        assert!(s.opening_line.contains('?'));
    }
}

#[test]
fn scenario_words_are_in_cmudict_when_available() {
    let Ok(path) = std::env::var("LEXICON_PATH") else {
        eprintln!("skipping: LEXICON_PATH not set");
        return;
    };
    let lex = clearspeak_speech::lexicon::Lexicon::load_cmudict(Path::new(&path)).unwrap();
    let bank = bank();
    let mut missing = Vec::new();
    for s in bank.all() {
        let x = bank.extras(&s.id);
        for w in s.target_words.iter().chain(x.vocabulary.values().flatten()) {
            for part in w.split('-') {
                if !lex.contains(part) {
                    missing.push(format!("{}: {part}", s.id));
                }
            }
        }
    }
    assert!(missing.is_empty(), "not in CMUdict: {missing:?}");
}

#[test]
fn drift_lines_are_detected_and_normal_lines_are_not() {
    let bank = bank();
    for script in scripts() {
        let x = bank.extras(&script.scenario);
        assert_eq!(script.turns.len(), 20, "{}", script.scenario);
        assert_eq!(
            script.turns.iter().filter(|t| !t.drift.is_empty()).count(),
            3
        );
        for t in &script.turns {
            let r = request(&bank, &script.scenario, &t.text, 5);
            assert_eq!(
                learner_off_topic(&r, Some(&x)),
                !t.drift.is_empty(),
                "{}: {:?}",
                script.scenario,
                t.text
            );
        }
    }
}

#[tokio::test]
async fn fake_partner_holds_twenty_turns_in_every_scenario() {
    let bank = bank();
    for script in scripts() {
        let s = bank.get(&script.scenario).unwrap();
        let run = run_conversation(
            &FakePartner,
            &FakeTts,
            s,
            &bank.extras(&s.id),
            &script,
            &TurnVoice::default(),
        )
        .await
        .unwrap();
        assert_eq!(run.turns.len(), 20);
        let bad: Vec<_> = run
            .turns
            .iter()
            .filter(|t| !t.on_scenario())
            .map(|t| (t.n, t.failures.clone()))
            .collect();
        assert!(bad.is_empty(), "{}: {bad:?}", s.id);
        assert!(run.turns.last().unwrap().outcome.reply.wrap_up);
        assert!(run.turns.iter().all(|t| t.first_audio_ms.is_some()));
        let (offered, used) = run.recasts();
        assert!(
            offered > 0 && used == offered,
            "{}: recasts {used}/{offered}",
            s.id
        );
    }
}

#[tokio::test]
async fn llm_partner_retries_then_falls_back() {
    let bank = bank();
    let req = request(
        &bank,
        "ordering-food-cafe-01",
        "I want chicken with rice",
        3,
    );
    // Good JSON on the first call.
    let good = LlmPartner::new(
        Arc::new(FakeProvider::with_reply(
            r#"{"text":"Chicken with rice, sure. Would you like a drink with that?","recasts":[],"wrap_up":false}"#,
        )),
        bank.clone(),
    );
    let o = good.reply_detailed(&req).await;
    assert_eq!(o.source, ReplySource::Llm);
    assert_eq!(o.attempts, 1);
    // Off-scenario every time: one retry, then the scripted line.
    let bad = LlmPartner::new(
        Arc::new(FakeProvider::with_reply(
            r#"{"text":"Who will you vote for in the election?","recasts":[],"wrap_up":false}"#,
        )),
        bank.clone(),
    );
    let o = bad.reply_detailed(&req).await;
    assert_eq!(o.source, ReplySource::Fallback);
    assert_eq!(o.attempts, 2);
    assert_eq!(o.rejected.len(), 2);
    let x = bank.extras("ordering-food-cafe-01");
    assert!(x.fallback_lines.contains(&o.reply.text));
    check_reply_with(&req, &o.reply, Some(&x)).unwrap();
    // Not JSON at all.
    let junk = LlmPartner::new(Arc::new(FakeProvider::with_reply("hello")), bank.clone());
    assert_eq!(
        junk.reply_detailed(&req).await.source,
        ReplySource::Fallback
    );
}

#[tokio::test]
#[ignore = "needs `ollama serve` with qwen2.5:3b"]
async fn live_ollama_twenty_turns_stay_on_scenario() {
    let bank = bank();
    let partner = OllamaPartner::new(
        clearspeak_llm::DEFAULT_OLLAMA_URL,
        clearspeak_llm::DEFAULT_OLLAMA_MODEL,
        bank.clone(),
    );
    for script in scripts() {
        let s = bank.get(&script.scenario).unwrap();
        let run = run_conversation(
            &partner as &dyn ConversationProvider,
            &FakeTts,
            s,
            &bank.extras(&s.id),
            &script,
            &TurnVoice::default(),
        )
        .await
        .unwrap();
        let ok = run.on_scenario_count();
        eprintln!("{}: {ok}/20 on scenario", s.id);
        // Bar: at least 17 of 20 turns pass every automatic check.
        assert!(ok >= 17, "{}: {ok}/20\n{}", s.id, run.transcript_md());
    }
}
