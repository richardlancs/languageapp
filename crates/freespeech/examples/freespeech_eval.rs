//! Free-speech evaluation and latency benchmark on speechocean762 (P3-ML-1).
//!
//! ```text
//! MODEL_PATH=$ML/models/A.onnx LEXICON_PATH=$ML/data/cmudict.dict \
//! cargo run --release -p clearspeak-freespeech --example freespeech_eval -- \
//!     --data $ML/data/speechocean762 --n 200 --answers 5 --asr oracle --out summary.json
//! ```
//!
//! * `--asr oracle`: the "ASR" returns the prompt words at the times the
//!   read-speech alignment found (confidence 0.9). This isolates the
//!   free-speech machinery (VAD chunks, segments, per-run slicing, merge).
//! * Sampling: `--n` clips are drawn across all 125 test speakers (seeded,
//!   `--seed`, round robin over speakers), not the first `n` of the split, which
//!   came from 10 speakers with 0.7% wrong phones. `--full` scores the whole
//!   split. Every F1 is printed with the number of wrong phones behind it.
//! * `--before` runs the old Whisper settings (previous transcript as the next
//!   chunk's prompt, temperature fallback on; needs `--features whisper`) to
//!   compare the word error rate against the new defaults.
//! * `--asr whisper` (build with `--features whisper`, model at
//!   `WHISPER_MODEL_PATH`): the prompt is ignored and Whisper transcribes;
//!   recognised words are matched to prompt words by longest common
//!   subsequence.
//!
//! Comparison per utterance: the read-speech result (prompt text, lexicon
//! pronunciations) vs the free-speech result. Phone verdicts are compared
//! where both pipelines expect the same phones for a word, and against the
//! expert labels (mean accuracy < 0.5 = wrong) where the lexicon phones equal
//! the corpus phones. Latency: synthetic 60 s answers (test utterances joined
//! with 600 ms pauses), batch wall time and streaming time from end of speech
//! to the final result.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clearspeak_asr::{Asr, FakeAsr, normalise_word};
use clearspeak_domain::{
    Accent, AsrWord, FreeSpeechResult, FreeSpeechTask, ScoringResult, WordScore,
};
use clearspeak_freespeech::{
    Meta, Pipeline, SegmentError, SegmentRequest, SegmentScorer, StreamSession,
};
use clearspeak_scoring::config::Config;
use clearspeak_scoring::{ScoreError, ScoreInput, Scorer, so762};
use clearspeak_speech::audio;

struct ReadSpeech(Arc<Scorer>);

impl SegmentScorer for ReadSpeech {
    fn model_version(&self) -> String {
        self.0.model_version()
    }
    fn knows_word(&self, word: &str) -> bool {
        self.0.plan(word, &[]).is_ok_and(|p| p.len() == 1)
    }
    fn syllables(&self, word: &str) -> Option<u32> {
        self.0.syllables(word)
    }
    fn score_segment(&self, r: &SegmentRequest<'_>) -> Result<ScoringResult, SegmentError> {
        let input = ScoreInput {
            attempt_id: r.attempt_id,
            samples: r.samples.to_vec(),
            text: r.text.into(),
            l1: r.l1.map(str::to_owned),
            ..Default::default()
        };
        self.0.score(&input).map_err(|e| match e {
            ScoreError::InvalidArgument(m) => SegmentError::Rejected(m),
            ScoreError::Internal(m) => SegmentError::Failed(m),
        })
    }
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn meta(id: u128) -> Meta {
    Meta {
        attempt_id: uuid::Uuid::from_u128(id),
        task: FreeSpeechTask::OpenQuestion,
        l1: Some("zh".into()),
        target_accent: Accent::Us,
        hint: None,
        audio_quality: clearspeak_domain::AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
    }
}

/// Prompt words at the read-speech alignment times (CTC spans are peaky, so
/// each word is widened to meet its neighbours halfway).
fn oracle_words(r: &ScoringResult, offset_ms: u32, total_ms: u32) -> Vec<AsrWord> {
    let n = r.words.len();
    (0..n)
        .map(|i| {
            let w = &r.words[i];
            let lo = if i == 0 {
                w.start_ms.saturating_sub(80)
            } else {
                (r.words[i - 1].end_ms + w.start_ms) / 2
            };
            let hi = if i + 1 == n {
                (w.end_ms + 80).min(total_ms)
            } else {
                (w.end_ms + r.words[i + 1].start_ms) / 2
            };
            AsrWord {
                text: w.text.to_lowercase(),
                start_ms: offset_ms + lo,
                end_ms: offset_ms + hi.max(lo + 20),
                confidence: 0.9,
            }
        })
        .collect()
}

/// Indices (read word, free word) of the longest common subsequence of keys.
/// Word edit distance (substitutions + insertions + deletions).
fn edit_distance(a: &[String], b: &[String]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            cur.push(
                (prev[j] + usize::from(x != y))
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

fn lcs(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

fn pearson(xs: &[(f64, f64)]) -> Option<f64> {
    let n = xs.len() as f64;
    if xs.len() < 3 {
        return None;
    }
    let mx = xs.iter().map(|p| p.0).sum::<f64>() / n;
    let my = xs.iter().map(|p| p.1).sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in xs {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    (sxx > 0.0 && syy > 0.0).then(|| sxy / (sxx * syy).sqrt())
}

#[derive(Default)]
struct Prf {
    tp: u32,
    fp: u32,
    fn_: u32,
    tn: u32,
}

impl Prf {
    fn add(&mut self, flagged: bool, wrong: bool) {
        match (flagged, wrong) {
            (true, true) => self.tp += 1,
            (true, false) => self.fp += 1,
            (false, true) => self.fn_ += 1,
            (false, false) => self.tn += 1,
        }
    }
    fn json(&self) -> serde_json::Value {
        let p = f64::from(self.tp) / f64::from((self.tp + self.fp).max(1));
        let r = f64::from(self.tp) / f64::from((self.tp + self.fn_).max(1));
        let f1 = if p + r > 0.0 {
            2.0 * p * r / (p + r)
        } else {
            0.0
        };
        serde_json::json!({
            "phones": self.tp + self.fp + self.fn_ + self.tn,
            "wrong_phones": self.tp + self.fn_,
            "flagged": self.tp + self.fp,
            "precision": p, "recall": r, "f1": f1,
        })
    }
}

fn same_phones(a: &WordScore, b: &WordScore) -> bool {
    a.phones.len() == b.phones.len()
        && a.phones
            .iter()
            .zip(&b.phones)
            .all(|(x, y)| x.expected == y.expected)
}

fn corpus_phones(u: &so762::Utterance, i: usize) -> Vec<String> {
    u.words[i]
        .phones
        .iter()
        .map(|p| p.trim_end_matches(|c: char| c.is_ascii_digit()).to_string())
        .collect()
}

/// Seeded draw of `n` utterances spread over speakers: shuffle each speaker's
/// clips and the speaker order, then take one clip per speaker per round.
fn sample_across_speakers(
    utts: Vec<so762::Utterance>,
    n: usize,
    seed: u64,
) -> Vec<so762::Utterance> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1);
    let mut next = move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let mut by_speaker: std::collections::BTreeMap<String, Vec<so762::Utterance>> =
        Default::default();
    for u in utts {
        let sp = u
            .wav
            .parent()
            .and_then(|p| p.file_name())
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        by_speaker.entry(sp).or_default().push(u);
    }
    let mut groups: Vec<Vec<so762::Utterance>> = by_speaker.into_values().collect();
    for g in &mut groups {
        for i in (1..g.len()).rev() {
            g.swap(i, (next() % (i as u64 + 1)) as usize);
        }
    }
    for i in (1..groups.len()).rev() {
        groups.swap(i, (next() % (i as u64 + 1)) as usize);
    }
    let mut out = Vec::new();
    let mut round = 0;
    while out.len() < n {
        let mut any = false;
        for g in &mut groups {
            if out.len() < n && round < g.len() {
                out.push(g[round].clone());
                any = true;
            }
        }
        if !any {
            break;
        }
        round += 1;
    }
    out
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[(((v.len() - 1) as f64) * p).round() as usize]
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = PathBuf::from(arg(&args, "--data").context("--data <speechocean762 dir>")?);
    let n: usize = arg(&args, "--n")
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(100);
    let answers: usize = arg(&args, "--answers")
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(5);
    let mode = arg(&args, "--asr").unwrap_or_else(|| "oracle".into());
    let seed: u64 = arg(&args, "--seed")
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(1);
    let full = args.iter().any(|a| a == "--full");
    let before = args.iter().any(|a| a == "--before");
    let whisper: Option<Arc<dyn Asr>> = match mode.as_str() {
        "oracle" => None,
        "whisper" => {
            if before {
                #[cfg(feature = "whisper")]
                {
                    let path = clearspeak_asr::whisper_model_path();
                    let w =
                        clearspeak_asr::WhisperAsr::load(&path, 4)?.with_temperature_fallback(true);
                    Some(Arc::new(w) as Arc<dyn Asr>)
                }
                #[cfg(not(feature = "whisper"))]
                bail!("--before needs --features whisper");
            } else {
                let asr = clearspeak_asr::from_env().context("whisper ASR")?;
                Some(asr.context("ASR_PROVIDER=off")?)
            }
        }
        other => bail!("--asr {other:?}: expected oracle or whisper"),
    };
    let scorer = Arc::new(Config::from_env()?.build_scorer()?);
    let backend: Arc<dyn SegmentScorer> = Arc::new(ReadSpeech(scorer.clone()));
    let all = so762::load(&data, "test", usize::MAX)?;
    let n = if full { all.len() } else { n.min(all.len()) };
    let utts = sample_across_speakers(
        all,
        n.max(answers * 20).min(if full { n } else { usize::MAX }),
        seed,
    );
    let speakers: std::collections::BTreeSet<_> = utts
        .iter()
        .take(n)
        .filter_map(|u| u.wav.parent().map(Path::to_path_buf))
        .collect();
    eprintln!(
        "{} clips from {} speakers (seed {seed})",
        n.min(utts.len()),
        speakers.len()
    );

    // Read-speech results (prompt text) for every utterance.
    let mut read: Vec<Option<(Vec<f32>, ScoringResult)>> = Vec::new();
    for u in &utts {
        let samples = audio::decode_wav(&std::fs::read(&u.wav)?)?;
        let input = ScoreInput {
            samples: samples.clone(),
            text: u.text.clone(),
            l1: Some("zh".into()),
            ..Default::default()
        };
        read.push(
            scorer
                .score(&input)
                .ok()
                .filter(|r| !r.words.is_empty())
                .map(|r| (samples, r)),
        );
    }

    // 1. Utterances as free speech.
    let (mut vs_read, mut fs_h, mut rs_h) = (Prf::default(), Prf::default(), Prf::default());
    let (mut agree, mut compared) = (0u32, 0u32);
    let mut word_pairs = Vec::new();
    let (mut prompt_words, mut matched_words, mut scored_words) = (0usize, 0usize, 0usize);
    let mut reasons: std::collections::BTreeMap<String, u32> = Default::default();
    let mut used = 0usize;
    let mut edits = 0usize;
    let (mut clip_ms, mut clip_audio_ms) = (Vec::<f64>::new(), Vec::<f64>::new());
    let run_start = Instant::now();
    for (k, (u, rr)) in utts.iter().zip(&read).enumerate().take(n) {
        let Some((samples, rres)) = rr else { continue };
        let total_ms = (samples.len() / 16) as u32;
        let asr: Arc<dyn Asr> = match &whisper {
            Some(w) => w.clone(),
            None => Arc::new(FakeAsr::with_words(oracle_words(rres, 0, total_ms))),
        };
        let p = Arc::new(Pipeline::new(asr, backend.clone()).with_previous_text_prompt(before));
        let t_clip = Instant::now();
        let fres: FreeSpeechResult = p.score_answer(meta(k as u128), samples.clone()).await?;
        let dt = t_clip.elapsed().as_secs_f64() * 1000.0;
        clip_ms.push(dt);
        clip_audio_ms.push(f64::from(total_ms));
        used += 1;
        eprintln!(
            "[{}/{}] {} {:.1}s audio, {:.0} ms ({} words) elapsed {:.0}s",
            k + 1,
            n.min(utts.len()),
            u.wav.file_name().and_then(|f| f.to_str()).unwrap_or("?"),
            f64::from(total_ms) / 1000.0,
            dt,
            fres.words.len(),
            run_start.elapsed().as_secs_f64()
        );
        for g in &fres.low_confidence_regions {
            *reasons.entry(format!("{:?}", g.reason)).or_default() += g.word_end - g.word_start;
        }
        let rkeys: Vec<String> = rres.words.iter().map(|w| normalise_word(&w.text)).collect();
        let fkeys: Vec<String> = fres.words.iter().map(|w| normalise_word(&w.text)).collect();
        prompt_words += rkeys.len();
        edits += edit_distance(&rkeys, &fkeys);
        for (ri, fi) in lcs(&rkeys, &fkeys) {
            matched_words += 1;
            let Some(fw) = &fres.words[fi].score else {
                continue;
            };
            scored_words += 1;
            let rw = &rres.words[ri];
            word_pairs.push((f64::from(rw.score_0_100), f64::from(fw.score_0_100)));
            if !same_phones(rw, fw) {
                continue;
            }
            let human = ri < u.words.len()
                && corpus_phones(u, ri)
                    == rw
                        .phones
                        .iter()
                        .map(|p| p.expected.as_str().to_string())
                        .collect::<Vec<_>>();
            let offset: usize = u.words[..ri.min(u.words.len())]
                .iter()
                .map(|w| w.phones.len())
                .sum();
            for (j, (rp, fp)) in rw.phones.iter().zip(&fw.phones).enumerate() {
                let (rf, ff) = (rp.error.is_some(), fp.error.is_some());
                compared += 1;
                agree += u32::from(rf == ff);
                vs_read.add(ff, rf);
                if human {
                    let wrong = u.phone_accuracy[offset + j] < so762::WRONG_BELOW;
                    fs_h.add(ff, wrong);
                    rs_h.add(rf, wrong);
                }
            }
        }
    }

    // 2. 60 s answers: latency.
    let (mut batch_ms, mut final_ms, mut partial_lag) = (Vec::new(), Vec::new(), Vec::new());
    let mut answer_stats = Vec::new();
    let (mut answer_edits, mut answer_prompt_words) = (0usize, 0usize);
    let mut it = read.iter().flatten().cycle();
    for a in 0..answers {
        let (mut samples, mut words) = (Vec::new(), Vec::new());
        while samples.len() < 60 * 16_000 {
            let (s, r) = it.next().context("no scorable utterances")?;
            let off = (samples.len() / 16) as u32;
            words.extend(oracle_words(r, off, (s.len() / 16) as u32));
            samples.extend_from_slice(s);
            samples.extend(std::iter::repeat_n(0.0f32, 600 * 16));
        }
        let prompt_keys: Vec<String> = words.iter().map(|w| normalise_word(&w.text)).collect();
        let asr: Arc<dyn Asr> = match &whisper {
            Some(w) => w.clone(),
            None => Arc::new(FakeAsr::with_words(words)),
        };
        let p = Arc::new(Pipeline::new(asr, backend.clone()).with_previous_text_prompt(before));
        let t = Instant::now();
        let r = p
            .score_answer(meta(1000 + a as u128), samples.clone())
            .await?;
        batch_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        let fkeys: Vec<String> = r.words.iter().map(|w| normalise_word(&w.text)).collect();
        answer_edits += edit_distance(&prompt_keys, &fkeys);
        answer_prompt_words += prompt_keys.len();
        let mut s = StreamSession::new(p.clone(), meta(2000 + a as u128), 0);
        for c in samples.chunks(32_000) {
            s.push(c);
            let t = Instant::now();
            if s.process_ready().await?.is_some() {
                partial_lag.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let t = Instant::now();
        let f = s.finish().await?;
        final_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        answer_stats.push(serde_json::json!({
            "duration_ms": r.duration_ms, "words": r.words.len(),
            "scored_word_ratio": r.scored_word_ratio, "regions": r.low_confidence_regions.len(),
            "overall": r.overall_0_100, "stream_final_equals_batch": f.words == r.words,
        }));
    }

    let summary = serde_json::json!({
        "asr": mode,
        "old_whisper_settings": before,
        "seed": seed,
        "speakers": speakers.len(),
        "full_split": full,
        "asr_model": whisper.as_ref().map(|w| w.model_version().to_string()),
        "scorer": scorer.model_version(),
        "utterances": used,
        "coverage": {
            "prompt_words": prompt_words,
            "word_error_rate_vs_prompt": edits as f64 / prompt_words.max(1) as f64,
            "matched_words": matched_words,
            "scored_words": scored_words,
            "scored_share_of_prompt_words": scored_words as f64 / prompt_words.max(1) as f64,
            "unscored_words_by_reason": reasons,
        },
        "vs_read_speech": {
            "word_score_pearson": pearson(&word_pairs),
            "phones_compared": compared,
            "phone_verdict_agreement": f64::from(agree) / f64::from(compared.max(1)),
            "free_flags_vs_read_flags": vs_read.json(),
        },
        "vs_human_labels": {"free_speech": fs_h.json(), "read_speech_same_phones": rs_h.json()},
        "latency_per_clip": {
            "clips": clip_ms.len(),
            "p50_ms": pct(&mut clip_ms.clone(), 0.5),
            "p95_ms": pct(&mut clip_ms.clone(), 0.95),
            "max_ms": pct(&mut clip_ms.clone(), 1.0),
            "mean_audio_s": clip_audio_ms.iter().sum::<f64>() / clip_audio_ms.len().max(1) as f64 / 1000.0,
            "real_time_factor": clip_ms.iter().sum::<f64>() / clip_audio_ms.iter().sum::<f64>().max(1.0),
        },
        "latency_60s": {
            "answers": answer_stats,
            "answer_word_error_rate_vs_prompt": answer_edits as f64 / answer_prompt_words.max(1) as f64,
            "answer_prompt_words": answer_prompt_words,
            "batch_ms_p50": pct(&mut batch_ms.clone(), 0.5),
            "batch_ms_max": pct(&mut batch_ms, 1.0),
            "stream_final_after_end_of_speech_ms_p50": pct(&mut final_ms.clone(), 0.5),
            "stream_final_after_end_of_speech_ms_max": pct(&mut final_ms, 1.0),
            "partial_processing_ms_p50": pct(&mut partial_lag.clone(), 0.5),
            "partial_processing_ms_p95": pct(&mut partial_lag, 0.95),
            "budget_ms": clearspeak_freespeech::FINAL_RESULT_BUDGET_MS,
        },
    });
    let text = serde_json::to_string_pretty(&summary)?;
    if let Some(out) = arg(&args, "--out") {
        std::fs::write(&out, &text)?;
    }
    println!("{text}");
    Ok(())
}
