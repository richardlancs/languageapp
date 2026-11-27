//! P0-ML-2 spike: load a CTC phoneme model exported by ml/export/export_onnx.py,
//! print per-frame phone posteriors for a 16 kHz mono WAV, then CTC-Viterbi force-align
//! a given phone sequence and print boundaries and timings.
//!
//! Usage: ort-spike <model.onnx> <audio.wav> "<label> <label> ..." [--top 3]
//! Labels must be the model's own vocabulary labels (see <model>.vocab.json).
//! NOTE: written against ort 2.0.0-rc.13 docs but not yet compiled (no Rust toolchain on the dev Mac).
#![forbid(unsafe_code)]

use std::{collections::HashMap, time::Instant};

use anyhow::{Context, Result, bail};
use ort::{session::Session, value::Tensor};
use serde::Deserialize;

const FRAME_MS: f32 = 20.0;

#[derive(Deserialize)]
struct Vocab {
    blank_id: usize,
    labels: HashMap<String, String>,
}

fn read_wav(path: &str) -> Result<Vec<f32>> {
    let mut r = hound::WavReader::open(path).with_context(|| format!("open {path}"))?;
    let spec = r.spec();
    if spec.sample_rate != 16_000 || spec.channels != 1 {
        bail!("need 16 kHz mono, got {} Hz x {} ch", spec.sample_rate, spec.channels);
    }
    let mut x: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => r.samples::<i16>().map(|s| s.map(|v| v as f32 / 32768.0)).collect::<Result<_, _>>()?,
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
    };
    // wav2vec2 processors apply zero-mean unit-variance normalisation.
    let n = x.len() as f32;
    let mean = x.iter().sum::<f32>() / n;
    let var = x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n;
    let sd = (var + 1e-7).sqrt();
    x.iter_mut().for_each(|v| *v = (*v - mean) / sd);
    Ok(x)
}

fn log_softmax_rows(logits: &[f32], frames: usize, vocab: usize) -> Vec<Vec<f32>> {
    (0..frames)
        .map(|t| {
            let row = &logits[t * vocab..(t + 1) * vocab];
            let m = row.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            let lse = m + row.iter().map(|v| (v - m).exp()).sum::<f32>().ln();
            row.iter().map(|v| v - lse).collect()
        })
        .collect()
}

/// CTC Viterbi forced alignment. Returns (token index in `targets`, start_frame, end_frame_exclusive).
fn ctc_align(lp: &[Vec<f32>], targets: &[usize], blank: usize) -> Result<Vec<(usize, usize, usize)>> {
    let t_len = lp.len();
    let s_len = 2 * targets.len() + 1;
    let lab = |s: usize| if s % 2 == 0 { blank } else { targets[s / 2] };
    let neg = f32::NEG_INFINITY;
    let mut dp = vec![vec![neg; s_len]; t_len];
    let mut bp = vec![vec![0usize; s_len]; t_len];
    dp[0][0] = lp[0][blank];
    if s_len > 1 {
        dp[0][1] = lp[0][lab(1)];
    }
    for t in 1..t_len {
        for s in 0..s_len {
            let mut best = (dp[t - 1][s], s);
            if s >= 1 && dp[t - 1][s - 1] > best.0 {
                best = (dp[t - 1][s - 1], s - 1);
            }
            if s >= 2 && lab(s) != blank && lab(s) != lab(s - 2) && dp[t - 1][s - 2] > best.0 {
                best = (dp[t - 1][s - 2], s - 2);
            }
            if best.0 > neg {
                dp[t][s] = best.0 + lp[t][lab(s)];
                bp[t][s] = best.1;
            }
        }
    }
    let last = t_len - 1;
    let mut s = if s_len > 1 && dp[last][s_len - 2] > dp[last][s_len - 1] { s_len - 2 } else { s_len - 1 };
    if dp[last][s] == neg {
        bail!("audio too short for {} target phones", targets.len());
    }
    let mut path = vec![0usize; t_len];
    for t in (0..t_len).rev() {
        path[t] = s;
        s = bp[t][s];
    }
    let mut segs: Vec<(usize, usize, usize)> = Vec::new();
    for (t, &st) in path.iter().enumerate() {
        if st % 2 == 1 {
            let k = st / 2;
            match segs.last_mut() {
                Some(seg) if seg.0 == k => seg.2 = t + 1,
                _ => segs.push((k, t, t + 1)),
            }
        }
    }
    Ok(segs)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        bail!("usage: ort-spike <model.onnx> <audio.wav> \"<labels>\" [--top N]");
    }
    let top: usize = args.iter().position(|a| a == "--top").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(3);
    let vocab: Vocab = serde_json::from_str(&std::fs::read_to_string(format!("{}.vocab.json", args[1]))?)?;
    let id_of: HashMap<&str, usize> = vocab.labels.iter().map(|(i, l)| (l.as_str(), i.parse().unwrap())).collect();
    let targets: Vec<usize> = args[3]
        .split_whitespace()
        .map(|l| id_of.get(l).copied().with_context(|| format!("label {l} not in vocab")))
        .collect::<Result<_>>()?;

    let t_load = Instant::now();
    let mut session = Session::builder()?.commit_from_file(&args[1])?;
    let load_ms = t_load.elapsed().as_secs_f32() * 1000.0;

    let audio = read_wav(&args[2])?;
    let secs = audio.len() as f32 / 16_000.0;
    let input = Tensor::from_array(([1usize, audio.len()], audio))?;

    let t_inf = Instant::now();
    let outputs = session.run(ort::inputs!["input_values" => input])?;
    let (shape, logits) = outputs["logits"].try_extract_tensor::<f32>()?;
    let inf_ms = t_inf.elapsed().as_secs_f32() * 1000.0;
    let (frames, v) = (shape[1] as usize, shape[2] as usize);

    let lp = log_softmax_rows(logits, frames, v);
    println!("# per-frame top-{top} posteriors ({frames} frames, {FRAME_MS} ms each)");
    for (t, row) in lp.iter().enumerate() {
        let mut idx: Vec<usize> = (0..v).collect();
        idx.sort_by(|a, b| row[*b].total_cmp(&row[*a]));
        let cells: Vec<String> = idx[..top].iter().map(|&i| format!("{}:{:.2}", vocab.labels[&i.to_string()], row[i].exp())).collect();
        println!("{:>6.0}ms  {}", t as f32 * FRAME_MS, cells.join("  "));
    }

    let t_al = Instant::now();
    let segs = ctc_align(&lp, &targets, vocab.blank_id)?;
    let al_ms = t_al.elapsed().as_secs_f32() * 1000.0;
    println!("# alignment");
    for (k, s, e) in &segs {
        let mean_lp: f32 = (*s..*e).map(|t| lp[t][targets[*k]]).sum::<f32>() / (*e - *s) as f32;
        println!("{:<4} {:>6.0}-{:<6.0}ms  mean_logp={:.2}", vocab.labels[&targets[*k].to_string()], *s as f32 * FRAME_MS, *e as f32 * FRAME_MS, mean_lp);
    }
    println!("# timing: audio={secs:.2}s load={load_ms:.0}ms inference={inf_ms:.1}ms align={al_ms:.2}ms");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_two_tokens() {
        // vocab: 0 = blank, 1 = A, 2 = B; 5 frames: A A blank B B
        let p = |a: f32, b: f32, c: f32| vec![a.ln(), b.ln(), c.ln()];
        let lp = vec![p(0.1, 0.8, 0.1), p(0.1, 0.8, 0.1), p(0.8, 0.1, 0.1), p(0.1, 0.1, 0.8), p(0.1, 0.1, 0.8)];
        let segs = ctc_align(&lp, &[1, 2], 0).unwrap();
        assert_eq!(segs, vec![(0, 0, 2), (1, 3, 5)]);
    }
}
