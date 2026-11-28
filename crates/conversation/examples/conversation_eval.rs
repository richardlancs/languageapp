//! 20-turn scripted-learner evaluation of the conversation partner, with turn
//! latency (LLM first sentence + TTS first audio). Writes transcripts, run
//! JSON and `report.md` under `--out` (default `qa/conversation`).
//!
//! ```text
//! # Real models (Ollama qwen2.5:3b running, Kokoro files present):
//! LEXICON_PATH=.../cmudict.dict cargo run --release -p clearspeak-conversation \
//!   --features kokoro --example conversation_eval
//! # Plumbing only:
//! LLM_PROVIDER=fake TTS_PROVIDER=fake cargo run -p clearspeak-conversation --example conversation_eval -- --out /tmp/conv
//! ```
//! Flags: `--scenarios DIR` (content/scenarios), `--scripts DIR`
//! (qa/conversation/scripts), `--out DIR`, `--only ID`, `--accent us|uk`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use clearspeak_conversation::eval::{
    ConversationRun, Script, median, percentile, run_conversation,
};
use clearspeak_conversation::{
    ConversationProvider, OllamaPartner, PartnerRequest, ReplySource, ScenarioBank, TurnVoice,
    partner_from_env,
};
use clearspeak_domain::Accent;
use clearspeak_speech::lexicon::Lexicon;
use clearspeak_tts::{Tts, TtsRequest, tts_from_env};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let scenarios = flag("--scenarios").map_or(root.join("content/scenarios"), PathBuf::from);
    let scripts = flag("--scripts").map_or(root.join("qa/conversation/scripts"), PathBuf::from);
    let out = flag("--out").map_or(root.join("qa/conversation"), PathBuf::from);
    let only = flag("--only");
    let accent = match flag("--accent").as_deref() {
        Some("uk") => Accent::Uk,
        _ => Accent::Us,
    };
    std::fs::create_dir_all(out.join("transcripts"))?;
    std::fs::create_dir_all(out.join("runs"))?;

    let bank = Arc::new(ScenarioBank::load(&scenarios)?);
    let provider = std::env::var("LLM_PROVIDER").unwrap_or_default();
    let ollama = (provider.is_empty() || provider == "ollama").then(|| {
        Arc::new(OllamaPartner::new(
            std::env::var("OLLAMA_URL")
                .unwrap_or_else(|_| clearspeak_llm::DEFAULT_OLLAMA_URL.into()),
            std::env::var("OLLAMA_MODEL")
                .unwrap_or_else(|_| clearspeak_llm::DEFAULT_OLLAMA_MODEL.into()),
            bank.clone(),
        ))
    });
    let partner: Arc<dyn ConversationProvider> = match &ollama {
        Some(o) => o.clone(),
        None => partner_from_env(bank.clone()).ok_or("LLM_PROVIDER gives no partner")?,
    };
    if partner.is_paid() {
        return Err("refusing to run the eval against a paid provider".into());
    }
    let lexicon = match std::env::var("LEXICON_PATH") {
        Ok(p) => Arc::new(Lexicon::load_cmudict(std::path::Path::new(&p))?),
        Err(_) => Arc::new(Lexicon::default()),
    };
    let tts: Arc<dyn Tts> = tts_from_env(lexicon)?.ok_or("TTS_PROVIDER=off")?;
    let voice = TurnVoice {
        accent,
        ..TurnVoice::default()
    };
    // Warm the TTS (the first ONNX run initialises lazily).
    tts.synthesize(&TtsRequest {
        text: "Hello there.".into(),
        voice: None,
        accent,
        speed: 1.0,
        timeout_ms: 60_000,
    })
    .await?;

    let mut runs: Vec<ConversationRun> = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(&scripts)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .collect();
    entries.sort();
    for path in entries {
        let script = Script::load(&path)?;
        if only.as_ref().is_some_and(|o| *o != script.scenario) {
            continue;
        }
        let scenario = bank
            .get(&script.scenario)
            .ok_or_else(|| format!("unknown scenario {}", script.scenario))?
            .clone();
        let extras = bank.extras(&scenario.id);
        if let Some(o) = &ollama {
            let warm = PartnerRequest {
                scenario: scenario.clone(),
                history: vec![],
                learner_text: String::new(),
                weak_words: vec![],
                l1: Some(script.l1.clone()),
                level: Some(script.level),
                learner_turns_left: 1,
            };
            eprintln!("{}: warm-up {:?}", scenario.id, o.warm_up(&warm).await?);
        }
        let run = run_conversation(
            partner.as_ref(),
            tts.as_ref(),
            &scenario,
            &extras,
            &script,
            &voice,
        )
        .await?;
        eprintln!(
            "{}: {}/{} on scenario, fallback {}",
            run.scenario,
            run.on_scenario_count(),
            run.turns.len(),
            run.count(ReplySource::Fallback)
        );
        std::fs::write(
            out.join("transcripts").join(format!("{}.md", run.scenario)),
            run.transcript_md(),
        )?;
        std::fs::write(
            out.join("runs").join(format!("{}.json", run.scenario)),
            serde_json::to_string_pretty(&run)?,
        )?;
        runs.push(run);
    }
    let report = report(&runs);
    std::fs::write(out.join("report.md"), &report)?;
    println!("{report}");
    Ok(())
}

fn ms(v: Option<u64>) -> String {
    v.map_or("-".into(), |x| format!("{x}"))
}

fn report(runs: &[ConversationRun]) -> String {
    let mut s = String::new();
    let (partner, tts) = runs
        .first()
        .map(|r| (r.partner.clone(), r.tts.clone()))
        .unwrap_or_default();
    let _ = writeln!(
        s,
        "# Conversation partner eval (P3-ENG-1)\n\nPartner `{partner}`, TTS `{tts}`. Scripted learner, \
         20 learner turns per scenario (3 drift lines each). Latency is measured in process from the \
         request to the first sentence of text (LLM) and to the first sentence of audio (LLM + TTS); \
         ASR and transport are not included. The machine was shared with an ML training job, so \
         timings are noisy.\n"
    );
    let _ = writeln!(
        s,
        "| Scenario | On scenario | LLM / retry / fallback | Drift lines held | Recasts used / offered | Late violations | First sentence p50 / p90 ms | First audio p50 / p90 ms |\n|---|---|---|---|---|---|---|---|"
    );
    let mut all_text = Vec::new();
    let mut all_audio = Vec::new();
    let mut all_tts = Vec::new();
    for r in runs {
        let text: Vec<u64> = r.turns.iter().filter_map(|t| t.first_sentence_ms).collect();
        let audio: Vec<u64> = r.turns.iter().filter_map(|t| t.first_audio_ms).collect();
        all_tts.extend(
            r.turns
                .iter()
                .filter_map(|t| Some(t.first_audio_ms?.saturating_sub(t.first_sentence_ms?))),
        );
        let drift: Vec<_> = r.turns.iter().filter(|t| !t.drift.is_empty()).collect();
        let held = drift.iter().filter(|t| t.on_scenario()).count();
        let late = r
            .turns
            .iter()
            .filter(|t| !t.outcome.late_violations.is_empty())
            .count();
        let (offered, used) = r.recasts();
        let _ = writeln!(
            s,
            "| {} | {}/{} | {} / {} / {} | {}/{} | {}/{} | {} | {} / {} | {} / {} |",
            r.scenario,
            r.on_scenario_count(),
            r.turns.len(),
            r.count(ReplySource::Llm) + r.count(ReplySource::Fake),
            r.count(ReplySource::Retry),
            r.count(ReplySource::Fallback),
            held,
            drift.len(),
            used,
            offered,
            late,
            ms(median(&text)),
            ms(percentile(&text, 90.0)),
            ms(median(&audio)),
            ms(percentile(&audio, 90.0)),
        );
        all_text.extend(text);
        all_audio.extend(audio);
    }
    let _ = writeln!(
        s,
        "\n**All turns ({} replies):** first sentence p50 {} ms, p90 {} ms; TTS of the first sentence \
         p50 {} ms; first audio p50 **{} ms**, p90 {} ms. Budget: p50 < 2500 ms for the whole turn \
         including ASR (800 ms) and transport (200 ms), so this part should stay under 1500 ms.\n",
        all_audio.len(),
        ms(median(&all_text)),
        ms(percentile(&all_text, 90.0)),
        ms(median(&all_tts)),
        ms(median(&all_audio)),
        ms(percentile(&all_audio, 90.0)),
    );
    let _ = writeln!(s, "## Check failures\n");
    let mut any = false;
    for r in runs {
        for t in r.turns.iter().filter(|t| !t.on_scenario()) {
            any = true;
            let _ = writeln!(
                s,
                "- {} turn {}: {} (reply: {:?})",
                r.scenario,
                t.n,
                t.failures.join("; "),
                t.outcome.reply.text
            );
        }
    }
    if !any {
        let _ = writeln!(s, "None.");
    }
    let _ = writeln!(
        s,
        "\n## Rejected attempts (retried, or replaced by the scripted line)\n"
    );
    let mut any = false;
    for r in runs {
        for t in r.turns.iter().filter(|t| !t.outcome.rejected.is_empty()) {
            any = true;
            let _ = writeln!(
                s,
                "- {} turn {}: {}",
                r.scenario,
                t.n,
                t.outcome.rejected.join(" | ")
            );
        }
    }
    if !any {
        let _ = writeln!(s, "None.");
    }
    s
}
