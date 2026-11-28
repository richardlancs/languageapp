//! `scoring` binary.
//!
//! ```text
//! scoring [serve]                                   gRPC server on SCORING_GRPC_ADDR
//! scoring score --wav f.wav --text "..." [--l1 zh] [--expect "word=P1 P2"]...
//!                                                   print ScoringResult JSON
//! scoring bench [--n 50] [--data <speechocean762 dir>]
//!                                                   p50/p95 latency on so762 test clips
//! scoring mdd-eval [--split test] [--n N] [--data DIR] [--l1 zh] [--dump rows.jsonl] [--out summary.json]
//!                                                   P/R/F1/AUC of the Rust verdicts on so762
//! scoring prosody-eval [--split test] [--n N] [--shard K/M] [--data DIR] [--cache DIR] [--references DIR] [--dump rows.jsonl] [--out summary.json]
//!                                                   lexical-stress placement accuracy, rhythm
//!                                                   correlation and prosody latency on so762
//! ```
//! All subcommands read the model and lexicon from the environment (see
//! `clearspeak_scoring::config`). `bench` defaults `--data` to
//! `$CLEARSPEAK_ML_DIR/data/speechocean762`.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clearspeak_scoring::audio_source::{AudioSource, BlobAudioSource, FsAudioSource};
use clearspeak_scoring::config::Config;
use clearspeak_scoring::{
    ExpectedPhones, ScoreInput, ScoringService, mdd_eval, prosody_eval, so762,
};
use clearspeak_speech::audio;
use tracing_subscriber::EnvFilter;

struct Args(Vec<String>);

impl Args {
    fn value(&self, flag: &str) -> Option<&str> {
        self.0
            .iter()
            .position(|a| a == flag)
            .and_then(|i| self.0.get(i + 1))
            .map(String::as_str)
    }
    fn values(&self, flag: &str) -> Vec<&str> {
        self.0
            .windows(2)
            .filter(|w| w[0] == flag)
            .map(|w| w[1].as_str())
            .collect()
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,ort=warn")),
        )
        .with_writer(std::io::stderr)
        .init();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cmd = argv.first().map(String::as_str).unwrap_or("serve");
    let args = Args(argv.iter().skip(1).cloned().collect());
    match cmd {
        "serve" => serve(),
        "score" => score(&args),
        "bench" => bench(&args),
        "mdd-eval" => mdd_eval(&args),
        "prosody-eval" => prosody_eval(&args),
        "-h" | "--help" | "help" => {
            println!(
                "usage: scoring [serve | score --wav F --text T [--l1 L] [--expect 'word=PH PH'] | bench [--n N] [--data DIR]]"
            );
            Ok(())
        }
        other => bail!("unknown subcommand {other:?} (try --help)"),
    }
}

fn serve() -> Result<()> {
    let cfg = Config::from_env()?;
    let scorer = Arc::new(cfg.build_scorer()?);
    // Prefer the object store when it is configured; fall back to a local directory.
    let audio: Option<Arc<dyn AudioSource>> = match (
        std::env::var("S3_ENDPOINT").ok().filter(|v| !v.is_empty()),
        std::env::var("S3_BUCKET_AUDIO")
            .ok()
            .filter(|v| !v.is_empty()),
    ) {
        (Some(_), Some(bucket)) => {
            let store = clearspeak_blobstore::S3BlobStore::from_env(&bucket)?;
            Some(Arc::new(BlobAudioSource::new(Arc::new(store))) as Arc<dyn AudioSource>)
        }
        _ => cfg
            .audio_dir
            .as_ref()
            .map(|d| Arc::new(FsAudioSource::new(d)) as Arc<dyn AudioSource>),
    };
    // Reference recordings (intonation): the reference bucket, else SCORING_REFERENCE_DIR.
    let reference: Option<Arc<dyn AudioSource>> = match (
        std::env::var("S3_ENDPOINT").ok().filter(|v| !v.is_empty()),
        std::env::var("S3_BUCKET_REFERENCE")
            .ok()
            .filter(|v| !v.is_empty()),
    ) {
        (Some(_), Some(bucket)) => {
            let store = clearspeak_blobstore::S3BlobStore::from_env(&bucket)?;
            Some(Arc::new(BlobAudioSource::reference(Arc::new(store))) as Arc<dyn AudioSource>)
        }
        _ => std::env::var("SCORING_REFERENCE_DIR")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|d| Arc::new(FsAudioSource::new(d)) as Arc<dyn AudioSource>),
    };
    if reference.is_none() {
        tracing::warn!("no reference audio source: intonation is not scored");
    }
    let secret = std::env::var("SCORING_SHARED_SECRET")
        .ok()
        .filter(|v| !v.is_empty());
    if secret.is_none() {
        tracing::warn!("SCORING_SHARED_SECRET unset: scoring gRPC accepts unauthenticated calls");
    }
    let svc = ScoringService::new(scorer.clone(), audio)
        .with_reference(reference)
        .into_authenticated_server(secret.clone());
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async move {
        tracing::info!(addr = %cfg.grpc_addr, "scoring gRPC listening");
        tonic::transport::Server::builder()
            .add_service(svc)
            .add_service(
                clearspeak_freespeech::FreeSpeechService::from_env(Arc::new(ReadSpeech(
                    scorer.clone(),
                )))
                .into_authenticated_server(secret.clone()),
            )
            .serve_with_shutdown(cfg.grpc_addr, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
    })?;
    Ok(())
}

/// The read-speech scorer as the free-speech pipeline's `SegmentScorer`
/// (the impl lives here because `clearspeak-freespeech` cannot depend on this crate).
struct ReadSpeech(Arc<clearspeak_scoring::Scorer>);

impl clearspeak_freespeech::SegmentScorer for ReadSpeech {
    fn model_version(&self) -> String {
        self.0.model_version()
    }
    fn knows_word(&self, word: &str) -> bool {
        self.0.plan(word, &[]).is_ok_and(|p| p.len() == 1)
    }
    fn score_segment(
        &self,
        r: &clearspeak_freespeech::SegmentRequest<'_>,
    ) -> Result<clearspeak_domain::ScoringResult, clearspeak_freespeech::SegmentError> {
        use clearspeak_freespeech::SegmentError;
        let input = ScoreInput {
            attempt_id: r.attempt_id,
            samples: r.samples.to_vec(),
            text: r.text.into(),
            l1: r.l1.map(str::to_owned),
            ..Default::default()
        };
        self.0.score(&input).map_err(|e| match e {
            clearspeak_scoring::ScoreError::InvalidArgument(m) => SegmentError::Rejected(m),
            clearspeak_scoring::ScoreError::Internal(m) => SegmentError::Failed(m),
        })
    }
}

fn score(args: &Args) -> Result<()> {
    let wav = args.value("--wav").context("--wav is required")?;
    let text = args.value("--text").unwrap_or("");
    let expected = args
        .values("--expect")
        .into_iter()
        .map(|e| {
            let (w, p) = e
                .split_once('=')
                .context("--expect takes 'word=PH PH ...'")?;
            Ok(ExpectedPhones {
                text: w.trim().into(),
                phones: p.split_whitespace().map(str::to_owned).collect(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let bytes = std::fs::read(wav).with_context(|| format!("read {wav}"))?;
    let samples = audio::decode_wav(&bytes)?;
    let scorer = Config::from_env()?.build_scorer()?;
    let input = ScoreInput {
        attempt_id: args
            .value("--attempt-id")
            .map(str::parse)
            .transpose()?
            .unwrap_or_default(),
        samples,
        text: text.into(),
        expected,
        l1: args.value("--l1").map(str::to_owned),
        ..Default::default()
    };
    let (result, t) = scorer.score_timed(&input)?;
    result.validate()?;
    eprintln!(
        "timing: plan {:.1} ms, inference {:.1} ms, align+gop+classify {:.2} ms",
        ms(t.plan),
        ms(t.inference),
        ms(t.align)
    );
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((p / 100.0) * (sorted.len() - 1) as f64).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn so762_dir(args: &Args) -> Result<PathBuf> {
    Ok(match args.value("--data") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(
            std::env::var("CLEARSPEAK_ML_DIR").context("pass --data or set CLEARSPEAK_ML_DIR")?,
        )
        .join("data/speechocean762"),
    })
}

fn mdd_eval(args: &Args) -> Result<()> {
    let n: usize = args
        .value("--n")
        .map(str::parse)
        .transpose()?
        .unwrap_or(usize::MAX);
    let split = args.value("--split").unwrap_or("test");
    let l1 = args.value("--l1").unwrap_or("zh");
    let l1 = (l1 != "none").then_some(l1);
    let data = so762_dir(args)?;
    let cfg = Config::from_env()?;
    let scorer = cfg.build_scorer()?;
    let utts = so762::load(&data, split, n)?;
    let run = mdd_eval::run(&scorer, &utts, l1)?;
    if let Some(path) = args.value("--dump") {
        let mut s = String::new();
        for r in &run.rows {
            s.push_str(&serde_json::to_string(r)?);
            s.push('\n');
        }
        std::fs::write(path, s).with_context(|| format!("write {path}"))?;
    }
    let m = mdd_eval::metrics(&run.rows);
    let (mut total, mut align) = (run.total_ms.clone(), run.align_ms.clone());
    total.sort_by(f64::total_cmp);
    align.sort_by(f64::total_cmp);
    let k = run.total_ms.len().max(1) as f64;
    let mean_secs = run.audio_secs / k;
    let summary = serde_json::json!({
        "model_version": scorer.model_version(),
        "split": split,
        "utterances": run.total_ms.len(),
        "skipped": run.skipped,
        "l1": l1,
        "metrics": m,
        "latency_ms": {
            "mean_audio_secs": mean_secs,
            "score_p50": pct(&total, 50.0),
            "score_p95": pct(&total, 95.0),
            "align_gop_classify_p50": pct(&align, 50.0),
            "align_gop_classify_p95": pct(&align, 95.0),
        },
    });
    let text = serde_json::to_string_pretty(&summary)?;
    if let Some(path) = args.value("--out") {
        std::fs::write(path, &text).with_context(|| format!("write {path}"))?;
    }
    println!("{text}");
    Ok(())
}

fn prosody_eval(args: &Args) -> Result<()> {
    let n: usize = args
        .value("--n")
        .map(str::parse)
        .transpose()?
        .unwrap_or(usize::MAX);
    let split = args.value("--split").unwrap_or("test");
    let data = so762_dir(args)?;
    let scorer = Config::from_env()?.build_scorer()?;
    let version = scorer
        .prosody_model()
        .map(|m| m.version.clone())
        .context("prosody is off (PROSODY_MODEL_PATH=off)")?;
    let mut utts = so762::load(&data, split, n)?;
    // `--shard k/m` keeps every m-th utterance from k (to fill the cache in parallel).
    if let Some((k, m)) = args.value("--shard").and_then(|v| v.split_once('/')) {
        let (k, m): (usize, usize) = (k.parse()?, m.parse()?);
        utts = utts
            .into_iter()
            .enumerate()
            .filter(|(i, _)| i % m == k)
            .map(|(_, u)| u)
            .collect();
    }
    let model = scorer.prosody_model().cloned().context("prosody is off")?;
    let cache = args.value("--cache").map(PathBuf::from);
    if let Some(c) = &cache {
        std::fs::create_dir_all(c)?;
    }
    let refs = args.value("--references").map(PathBuf::from);
    let rows = prosody_eval::run(&scorer, &model, &utts, cache.as_deref(), refs.as_deref())?;
    if let Some(path) = args.value("--dump") {
        let mut s = String::new();
        for r in &rows {
            s.push_str(&serde_json::to_string(r)?);
            s.push('\n');
        }
        std::fs::write(path, s).with_context(|| format!("write {path}"))?;
    }
    let summary = serde_json::json!({
        "prosody_model": version,
        "split": split,
        "metrics": prosody_eval::metrics(&rows),
    });
    let text = serde_json::to_string_pretty(&summary)?;
    if let Some(path) = args.value("--out") {
        std::fs::write(path, &text).with_context(|| format!("write {path}"))?;
    }
    println!("{text}");
    Ok(())
}

fn bench(args: &Args) -> Result<()> {
    let n: usize = args.value("--n").unwrap_or("50").parse()?;
    let data = so762_dir(args)?;
    let cfg = Config::from_env()?;
    let scorer = cfg.build_scorer()?;
    let utts = so762::load(&data, "test", n)?;
    let (mut total, mut per4s, mut inf, mut ali) = (vec![], vec![], vec![], vec![]);
    let mut pros4s = vec![];
    let mut secs = 0.0;
    let mut lexicon_fallbacks = 0;
    for u in &utts {
        let samples = audio::decode_wav(&std::fs::read(&u.wav)?)?;
        let dur = samples.len() as f64 / 16_000.0;
        let mut input = ScoreInput {
            attempt_id: Default::default(),
            samples,
            text: u.text.clone(),
            expected: Vec::new(),
            l1: Some("zh".into()),
            ..Default::default()
        };
        // Full path (lexicon + variants); fall back to the corpus phones for OOV words.
        if scorer.plan(&input.text, &[]).is_err() {
            input.expected = u.words.clone();
            input.text.clear();
            lexicon_fallbacks += 1;
        }
        let t = Instant::now();
        let (r, tm) = scorer.score_timed(&input)?;
        let el = ms(t.elapsed());
        r.validate()?;
        total.push(el);
        per4s.push(el * 4.0 / dur);
        inf.push(ms(tm.inference));
        ali.push(ms(tm.plan + tm.align));
        pros4s.push(ms(tm.prosody) * 4.0 / dur);
        secs += dur;
    }
    for v in [&mut total, &mut per4s, &mut inf, &mut ali, &mut pros4s] {
        v.sort_by(f64::total_cmp);
    }
    let k = utts.len();
    println!(
        "model: {} | threads: {} | clips: {k} (speechocean762 test, mean {:.2} s audio, {lexicon_fallbacks} used corpus phones for OOV)",
        scorer.model_version(),
        cfg.model.intra_threads,
        secs / k.max(1) as f64
    );
    println!(
        "end-to-end score() per clip: p50 {:.1} ms  p95 {:.1} ms  max {:.1} ms",
        pct(&total, 50.0),
        pct(&total, 95.0),
        pct(&total, 100.0)
    );
    println!(
        "normalised to a 4 s clip:    p50 {:.1} ms  p95 {:.1} ms",
        pct(&per4s, 50.0),
        pct(&per4s, 95.0)
    );
    println!(
        "  inference:                 p50 {:.1} ms  p95 {:.1} ms",
        pct(&inf, 50.0),
        pct(&inf, 95.0)
    );
    println!(
        "  text+align+gop+classify:   p50 {:.2} ms  p95 {:.2} ms",
        pct(&ali, 50.0),
        pct(&ali, 95.0)
    );
    println!(
        "  prosody per 4 s of audio:  p50 {:.2} ms  p95 {:.2} ms  max {:.2} ms (P2-ML-1 budget 30 ms)",
        pct(&pros4s, 50.0),
        pct(&pros4s, 95.0),
        pct(&pros4s, 100.0)
    );
    println!(
        "budget (docs/02-system-architecture.md, ~4 s clip): G2P+alignment 150 + recognition 150 + GOP/classify 30 = 330 ms; P0-ML-2 target < 300 ms"
    );
    Ok(())
}
