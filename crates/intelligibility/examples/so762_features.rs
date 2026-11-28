//! Turn `so762_dump` rows into intelligibility features (and scores).
//!
//! ```text
//! cargo run --release -p clearspeak-intelligibility --example so762_features -- \
//!   --out features.jsonl [--model model.json] results_*.jsonl
//! ```
//!
//! Each output row is `{"utt", "split", "features", "score"}`, where `score`
//! is the model's [`IntelligibilityScore`](clearspeak_domain::IntelligibilityScore)
//! plus the unrounded `raw` and `calibrated` values (only with `--model`).
//! Rows without a result are skipped.

use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::{Context, Result};
use clearspeak_domain::ScoringResult;
use clearspeak_intelligibility::{IntelligibilityModel, features_from_read};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = None;
    let mut model = None;
    let mut inputs = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().cloned(),
            "--model" => {
                let p = it.next().context("--model takes a path")?;
                model = Some(IntelligibilityModel::load(Path::new(p))?);
            }
            _ => inputs.push(a.clone()),
        }
    }
    let out = out.context("--out is required")?;
    let mut w = std::io::BufWriter::new(std::fs::File::create(&out)?);
    let mut n = 0usize;
    for path in &inputs {
        let file = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
        for line in std::io::BufReader::new(file).lines() {
            let v: serde_json::Value = serde_json::from_str(&line?)?;
            if v["result"].is_null() {
                continue;
            }
            let r: ScoringResult = serde_json::from_value(v["result"].clone())?;
            let f = features_from_read(&r);
            let score = model.as_ref().map(|m| {
                let (raw, cal) = m.raw_and_calibrated(&f);
                serde_json::json!({"score": m.score(&f), "raw": raw, "calibrated": cal})
            });
            let row = serde_json::json!({"utt": v["utt"], "split": v["split"], "features": f, "score": score});
            writeln!(w, "{}", serde_json::to_string(&row)?)?;
            n += 1;
        }
    }
    w.flush()?;
    eprintln!("{n} rows -> {out}");
    Ok(())
}
