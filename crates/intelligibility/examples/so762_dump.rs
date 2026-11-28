//! Score speechocean762 with the Rust read-speech pipeline and dump one
//! `ScoringResult` per utterance (P3-ML-2 training data).
//!
//! ```text
//! MODEL_PATH=.../A.onnx LEXICON_PATH=.../cmudict.dict \
//!   cargo run --release -p clearspeak-intelligibility --example so762_dump -- \
//!   --data .../speechocean762 --split train [--shard 0/4] [--n N] --out results_train.jsonl
//! ```
//!
//! Every utterance is scored against its corpus phones (as `scoring mdd-eval`
//! does), with `l1 = zh` (all so762 speakers are Mandarin L1). Rows are
//! `{"utt", "split", "result"}`; utterances the scorer rejects are written with
//! `"result": null` and an `"error"` string.

use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clearspeak_scoring::config::Config;
use clearspeak_scoring::{ScoreInput, so762};
use clearspeak_speech::audio;

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = PathBuf::from(arg(&args, "--data").context("--data is required")?);
    let split = arg(&args, "--split").unwrap_or_else(|| "train".into());
    let out = arg(&args, "--out").context("--out is required")?;
    let n: usize = arg(&args, "--n")
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(usize::MAX);
    let (k, m) = match arg(&args, "--shard") {
        Some(s) => {
            let (k, m) = s.split_once('/').context("--shard k/m")?;
            (k.parse::<usize>()?, m.parse::<usize>()?)
        }
        None => (0, 1),
    };
    let scorer = Config::from_env()?.build_scorer()?;
    let utts = so762::load(&data, &split, n)?;
    let mut file = std::io::BufWriter::new(std::fs::File::create(&out)?);
    let mut done = 0usize;
    for (i, u) in utts.iter().enumerate() {
        if i % m != k {
            continue;
        }
        let samples = audio::decode_wav(&std::fs::read(&u.wav)?)
            .with_context(|| format!("decode {}", u.wav.display()))?;
        let input = ScoreInput {
            attempt_id: Default::default(),
            samples,
            text: String::new(),
            expected: u.words.clone(),
            l1: Some("zh".into()),
            ..Default::default()
        };
        let row = match scorer.score(&input) {
            Ok(r) => serde_json::json!({"utt": u.id, "split": split, "result": r}),
            Err(e) => {
                serde_json::json!({"utt": u.id, "split": split, "result": null, "error": e.to_string()})
            }
        };
        writeln!(file, "{}", serde_json::to_string(&row)?)?;
        done += 1;
        if done.is_multiple_of(100) {
            eprintln!("{split} shard {k}/{m}: {done}");
            file.flush()?;
        }
    }
    file.flush()?;
    eprintln!("{split} shard {k}/{m}: {done} utterances -> {out}");
    Ok(())
}
