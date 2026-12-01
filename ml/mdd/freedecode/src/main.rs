//! Dump every expected phone's classifier inputs, computed exactly as the
//! scoring service does (`crates/scoring/src/scorer.rs::score_detailed`):
//! `AcousticModel::log_posteriors` -> `align_utterance` -> `segment_features`,
//! plus the PA-ML-3 free decode (`recognise`, `forced_vs_free`) turned into
//! per-phone columns by `clearspeak_mdd::free_features`.
//!
//! Input JSONL, one clip per line: `{"id", "wav" (absolute path), "words": [{"text", "phones"}]}`.
//! Output JSONL, one row per expected phone (the `scoring mdd-eval --dump` fields plus `free`).
//!
//! `MODEL_PATH` (and optionally `MODEL_VOCAB_PATH`, `INFERENCE_THREADS`) as for the service.
//!
//! Usage: mdd-freedecode --in clips.jsonl --out rows.jsonl [--shard k/m]

use std::io::Write;

use anyhow::{Context, Result, bail};
use clearspeak_domain::{PhoneToken, Phoneme};
use clearspeak_inference::{AcousticModel, ModelConfig};
use clearspeak_mdd::{ForcedSpan, FreeSpan, WordFree, free_features};
use clearspeak_speech::align::Emission;
use clearspeak_speech::audio::decode_wav;
use clearspeak_speech::gop::align_utterance;
use clearspeak_speech::lexicon::parse_phones;
use clearspeak_speech::recognise::{forced_vs_free, recognise};
use clearspeak_speech::tokens::PhoneVocab;
use clearspeak_speech::variants::segment_features;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Clip {
    id: String,
    wav: String,
    words: Vec<Word>,
}

#[derive(Deserialize)]
struct Word {
    phones: Vec<String>,
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn ph(p: Option<Phoneme>) -> serde_json::Value {
    p.map_or(serde_json::Value::Null, |p| json!(p.as_str()))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let input = arg(&args, "--in").context("--in")?;
    let output = arg(&args, "--out").context("--out")?;
    let (k, m) = match arg(&args, "--shard") {
        Some(s) => {
            let (a, b) = s.split_once('/').context("--shard k/m")?;
            (a.parse::<usize>()?, b.parse::<usize>()?)
        }
        None => (0, 1),
    };
    let mut cfg = ModelConfig::new(std::env::var("MODEL_PATH").context("MODEL_PATH")?);
    if let Ok(v) = std::env::var("MODEL_VOCAB_PATH")
        && !v.trim().is_empty()
    {
        cfg.vocab_path = Some(v.into());
    }
    if let Ok(t) = std::env::var("INFERENCE_THREADS")
        && !t.trim().is_empty()
    {
        cfg.intra_threads = t.parse()?;
    }
    let model = AcousticModel::load(&cfg)?;
    let v = model.vocab();
    let vocab = PhoneVocab::new(v.blank_id, &v.labels)?;
    let text = std::fs::read_to_string(&input)?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(&output)?);
    let (mut done, mut skipped) = (0usize, 0usize);
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        if i % m != k {
            continue;
        }
        let clip: Clip = serde_json::from_str(line)?;
        let samples = decode_wav(&std::fs::read(&clip.wav).with_context(|| clip.wav.clone())?)?;
        let words: Vec<Vec<PhoneToken>> = clip
            .words
            .iter()
            .map(|w| parse_phones(&w.phones.join(" ")).map_err(anyhow::Error::msg))
            .collect::<Result<_>>()?;
        let lp = match model.log_posteriors(&samples) {
            Ok(lp) => lp,
            Err(e) => {
                eprintln!("{}: {e}", clip.id);
                skipped += 1;
                continue;
            }
        };
        let em = Emission::new(&lp.data, lp.frames, lp.vocab);
        let variants: Vec<Vec<Vec<PhoneToken>>> = words.iter().map(|w| vec![w.clone()]).collect();
        let aligned = match align_utterance(&em, &vocab, &variants) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{}: {e}", clip.id);
                skipped += 1;
                continue;
            }
        };
        let tokens: Vec<PhoneToken> = aligned.phones.iter().map(|p| p.token).collect();
        let spans: Vec<(usize, usize)> = aligned
            .phones
            .iter()
            .map(|p| (p.start_frame, p.end_frame))
            .collect();
        let seg = segment_features(&em, &vocab, &tokens, &spans);
        let free = recognise(&em, &vocab);
        let evidence = forced_vs_free(&aligned, &free, &em, &vocab);
        let forced: Vec<ForcedSpan> = aligned
            .phones
            .iter()
            .map(|p| ForcedSpan {
                expected: p.token.phoneme,
                word: p.word,
                index_in_word: usize::from(p.features.index_in_word),
                start_frame: p.start_frame,
                end_frame: p.end_frame,
            })
            .collect();
        let fspans: Vec<FreeSpan> = free
            .phones
            .iter()
            .map(|f| FreeSpan {
                phone: f.token.phoneme,
                start_frame: f.start_frame,
                end_frame: f.end_frame,
                posterior: f.posterior,
            })
            .collect();
        let wf: Vec<WordFree> = evidence
            .iter()
            .map(|w| WordFree {
                lr_per_frame: w.lr_per_frame,
                insertions_after: w.insertions.iter().map(|i| i.after_phone_index).collect(),
            })
            .collect();
        let ff = free_features(&forced, &fspans, &wf);
        if seg.len() != aligned.phones.len() {
            bail!("{}: segment features missing", clip.id);
        }
        for (pos, ((p, s), f)) in aligned.phones.iter().zip(&seg).zip(&ff).enumerate() {
            let x = &p.features;
            let row = json!({
                "utt": clip.id, "pos": pos, "expected": x.expected.as_str(),
                "prev": ph(x.prev), "next": ph(x.next), "gop": x.gop,
                "mlp": x.mean_log_posteriors.to_vec(), "duration_ms": x.duration_ms,
                "frames": x.frames, "start_frame": p.start_frame,
                "index_in_word": x.index_in_word, "word_len": x.word_len, "stress": x.stress,
                "seg": {"deletion_delta": s.deletion_delta, "sub_delta": s.sub_delta,
                        "sub_best": ph(s.sub_best), "blank_mean": s.blank_mean,
                        "window_expected_peak": s.window_expected_peak},
                "free": {"word_lr": f.word_lr_per_frame, "match": f.free_match,
                         "post": f.free_posterior, "ins_adj": f.insertion_adjacent},
            });
            writeln!(out, "{row}")?;
        }
        done += 1;
    }
    out.flush()?;
    eprintln!("done: {done} clips, {skipped} skipped -> {output}");
    Ok(())
}
