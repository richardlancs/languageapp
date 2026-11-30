//! Evaluation of the utterance verifier on local data (see README.md).
//!
//! Stage 1, `build`: decode every clip with the served acoustic model, force-align
//! each target text, run a greedy CTC free decode (blank plus the 41 phone
//! tokens), and write one record per (audio, target text) case to a JSON cache.
//! This is the slow stage (model inference).
//!
//! Stage 2, `report`: read the cache, tune the thresholds on the dev half
//! (speakers with an even rank) and report catch and false-rejection rates on
//! the test half (odd rank).
//!
//! ```text
//! cargo run --release -p clearspeak-verify --example verify_eval -- build \
//!     --cache /tmp/verify_cache.json [--limit 2500] [--threads 6]
//! cargo run --release -p clearspeak-verify --example verify_eval -- report \
//!     --cache /tmp/verify_cache.json
//! ```
//!
//! Needs `MODEL_PATH` and `LEXICON_PATH` (see `.env`) and the data paths below.
//! Other sets (the frozen PA-EVAL-1 benchmark) enter as cache records: write the
//! same `Case` JSON from them and `report` runs unchanged.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clearspeak_domain::{PhoneToken, Phoneme};
use clearspeak_inference::{AcousticModel, LogPosteriors, ModelConfig};
use clearspeak_speech::align::Emission;
use clearspeak_speech::audio::decode_wav;
use clearspeak_speech::gop::align_utterance;
use clearspeak_speech::lexicon::{Lexicon, parse_phones};
use clearspeak_speech::text::{pronounce, tokenize};
use clearspeak_speech::tokens::PhoneVocab;
use clearspeak_verify::vad::{self, Speech};
use clearspeak_verify::{FreeEvidence, FreePhone, TargetWord, Verifier, VerifyConfig};
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde::{Deserialize, Serialize};

const SO762: &str = "/Users/richardlan/languageapp-phase0-speech-ai/ml/data/speechocean762";
const LIBRI: &str = "/Users/richardlan/languageapp-phase0-speech-ai/ml/data/LibriSpeech/test-clean";
const LIBRI_JSONL: &str =
    "/Users/richardlan/languageapp-phase0-speech-ai/ml/data/libri_test_clean.jsonl";

/// One (audio, target) pair with everything the verifier reads.
#[derive(Serialize, Deserialize, Clone)]
struct Case {
    /// `pos`, `neg_other_random`, ...
    kind: String,
    /// `dev` or `test`.
    split: String,
    /// `so762`, `libri` or `synth`.
    source: String,
    /// so762 speaker in the bottom accuracy quartile.
    strong: bool,
    /// so762 utterance completeness 10 (all words read).
    complete: bool,
    id: String,
    words: Vec<TargetWord>,
    ev: FreeEvidence,
    speech: Speech,
    /// The forced alignment failed (audio too short for the text).
    unalignable: bool,
}

struct Utt {
    id: String,
    speaker: String,
    wav: PathBuf,
    text: String,
    words: Vec<(String, Vec<String>)>,
    accuracy: f32,
    completeness: f32,
}

fn load_so762(limit: usize) -> Result<Vec<Utt>> {
    let root = Path::new(SO762);
    let scp = std::fs::read_to_string(root.join("test/wav.scp"))?;
    let scores: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("resource/scores.json"))?)?;
    let mut out = Vec::new();
    for line in scp.lines() {
        let (id, rel) = line.split_once(char::is_whitespace).context("scp")?;
        let u = &scores[id];
        let words = u["words"]
            .as_array()
            .context("words")?
            .iter()
            .map(|w| {
                (
                    w["text"].as_str().unwrap_or("").to_owned(),
                    w["phones"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|p| p.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default(),
                )
            })
            .collect();
        let wav = root.join(rel.trim());
        let speaker = wav
            .parent()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.push(Utt {
            id: id.to_owned(),
            speaker,
            wav,
            text: u["text"].as_str().unwrap_or("").to_owned(),
            words,
            accuracy: u["accuracy"].as_f64().unwrap_or(0.0) as f32,
            completeness: u["completeness"].as_f64().unwrap_or(0.0) as f32,
        });
    }
    // Stratified subsample when limited: every k-th clip keeps all speakers.
    if limit < out.len() {
        let step = out.len() as f32 / limit as f32;
        out = (0..limit)
            .map(|i| (i as f32 * step) as usize)
            .map(|i| std::mem::replace(&mut out[i], placeholder()))
            .collect();
    }
    Ok(out)
}

fn placeholder() -> Utt {
    Utt {
        id: String::new(),
        speaker: String::new(),
        wav: PathBuf::new(),
        text: String::new(),
        words: Vec::new(),
        accuracy: 0.0,
        completeness: 0.0,
    }
}

type Variants = Vec<Vec<Vec<PhoneToken>>>;

/// A target text: words with their pronunciation variants.
#[derive(Clone)]
struct Text {
    words: Vec<String>,
    variants: Variants,
}

fn text_of(u: &Utt) -> Result<Text> {
    let mut words = Vec::new();
    let mut variants = Vec::new();
    for (t, p) in &u.words {
        words.push(t.to_lowercase());
        variants.push(vec![
            parse_phones(&p.join(" ")).map_err(anyhow::Error::msg)?,
        ]);
    }
    Ok(Text { words, variants })
}

struct Engine {
    model: AcousticModel,
    vocab: PhoneVocab,
    /// Vocabulary ids of blank plus the phone tokens, and the phone each stands for.
    units: Vec<(usize, Option<Phoneme>)>,
}

impl Engine {
    fn new(path: &Path, threads: usize) -> Result<Self> {
        let mut cfg = ModelConfig::new(path);
        cfg.intra_threads = threads;
        let model = AcousticModel::load(&cfg)?;
        let v = model.vocab();
        let vocab = PhoneVocab::new(v.blank_id, &v.labels)?;
        let mut units = vec![(v.blank_id, None)];
        for (i, p) in Phoneme::ALL.iter().enumerate() {
            for &id in vocab.posterior_ids(i) {
                units.push((id, Some(*p)));
            }
        }
        Ok(Self {
            model,
            vocab,
            units,
        })
    }

    /// Greedy free decode: per-frame argmax over the units, runs collapsed.
    fn free(&self, lp: &LogPosteriors) -> (Vec<FreePhone>, f32, Vec<f32>) {
        let mut phones: Vec<FreePhone> = Vec::new();
        let mut total = 0f32;
        let mut best_per_frame = Vec::with_capacity(lp.frames);
        let mut cur: Option<(usize, usize, usize, f32)> = None; // id, start, n, sum post
        let mut prev_id = usize::MAX;
        let blank = self.vocab.blank;
        let flush = |cur: &mut Option<(usize, usize, usize, f32)>,
                     end: usize,
                     out: &mut Vec<FreePhone>,
                     units: &[(usize, Option<Phoneme>)]| {
            if let Some((id, start, n, sum)) = cur.take()
                && let Some(ph) = units.iter().find(|u| u.0 == id).and_then(|u| u.1)
            {
                out.push(FreePhone {
                    phone: ph,
                    start_frame: start,
                    end_frame: end,
                    posterior: sum / n as f32,
                });
            }
        };
        for t in 0..lp.frames {
            let row = &lp.data[t * lp.vocab..(t + 1) * lp.vocab];
            let (mut id, mut best) = (blank, f32::NEG_INFINITY);
            for &(u, _) in &self.units {
                if row[u] > best {
                    best = row[u];
                    id = u;
                }
            }
            total += best;
            best_per_frame.push(best);
            if id != prev_id {
                flush(&mut cur, t, &mut phones, &self.units);
                if id != blank {
                    cur = Some((id, t, 0, 0.0));
                }
            }
            if let Some(c) = cur.as_mut() {
                c.2 += 1;
                c.3 += row[id].exp();
            }
            prev_id = id;
        }
        flush(&mut cur, lp.frames, &mut phones, &self.units);
        (phones, total, best_per_frame)
    }

    /// Case evidence for `text` against the decoded `lp`.
    fn case(&self, lp: &LogPosteriors, text: &Text) -> (Vec<TargetWord>, FreeEvidence, bool) {
        let (phones, free_lp, best) = self.free(lp);
        let mut ev = FreeEvidence {
            frame_ms: 20,
            frames: lp.frames,
            phones,
            free_logprob: free_lp,
            forced_logprob: None,
            word_lr_per_frame: Vec::new(),
        };
        let em = Emission::new(&lp.data, lp.frames, lp.vocab);
        let aligned = match align_utterance(&em, &self.vocab, &text.variants) {
            Ok(a) => a,
            Err(_) => {
                let words = text
                    .words
                    .iter()
                    .zip(&text.variants)
                    .map(|(t, v)| TargetWord {
                        text: t.clone(),
                        phones: v[0].iter().map(|p| p.phoneme).collect(),
                        start_ms: 0,
                        end_ms: 0,
                    })
                    .collect();
                return (words, ev, true);
            }
        };
        ev.forced_logprob = Some(aligned.score);
        let mut label = vec![self.vocab.blank; lp.frames];
        for p in &aligned.phones {
            for l in &mut label[p.start_frame..p.end_frame.min(lp.frames)] {
                *l = self.vocab.target_id(p.token);
            }
        }
        let mut words: Vec<TargetWord> = text
            .words
            .iter()
            .map(|t| TargetWord {
                text: t.clone(),
                phones: Vec::new(),
                start_ms: u32::MAX,
                end_ms: 0,
            })
            .collect();
        let mut spans = vec![(usize::MAX, 0usize); words.len()];
        for p in &aligned.phones {
            let w = &mut words[p.word];
            w.phones.push(p.token.phoneme);
            w.start_ms = w.start_ms.min(p.start_ms());
            w.end_ms = w.end_ms.max(p.end_ms());
            spans[p.word].0 = spans[p.word].0.min(p.start_frame);
            spans[p.word].1 = spans[p.word].1.max(p.end_frame);
        }
        for (w, &(a, b)) in words.iter().zip(&spans) {
            if w.phones.is_empty() || a >= b {
                ev.word_lr_per_frame.push(None);
                continue;
            }
            let b = b.min(lp.frames);
            let s: f32 = (a..b)
                .map(|t| lp.data[t * lp.vocab + label[t]] - best[t])
                .sum();
            ev.word_lr_per_frame.push(Some(s / (b - a) as f32));
        }
        (words, ev, false)
    }

    fn lp(&self, samples: &[f32]) -> Result<LogPosteriors> {
        Ok(self.model.log_posteriors(samples)?)
    }
}

fn mk_case(
    eng: &Engine,
    lp: &LogPosteriors,
    text: &Text,
    meta: (&str, &str, &str, bool, bool, &str),
    speech: Speech,
) -> Case {
    let (kind, split, source, strong, complete, id) = meta;
    let (words, ev, unalignable) = eng.case(lp, text);
    Case {
        kind: kind.to_owned(),
        split: split.to_owned(),
        source: source.to_owned(),
        strong,
        complete,
        id: id.to_owned(),
        words,
        ev,
        speech,
        unalignable,
    }
}

/// Midpoint of the speech (first to last frame above the VAD threshold), in samples.
fn speech_midpoint(x: &[f32]) -> usize {
    const F: usize = 320;
    let db: Vec<f32> = x
        .as_chunks::<F>()
        .0
        .iter()
        .map(|f| {
            let e = f.iter().map(|v| v * v).sum::<f32>() / F as f32;
            10.0 * e.max(1e-10).log10()
        })
        .collect();
    if db.is_empty() {
        return x.len() / 2;
    }
    let mut s = db.clone();
    s.sort_by(f32::total_cmp);
    let at = |p: f32| s[((s.len() - 1) as f32 * p).round() as usize];
    let t = (at(0.02) + 12.0).min(at(0.95) - 6.0).max(-55.0);
    let first = db.iter().position(|d| *d > t);
    let last = db.iter().rposition(|d| *d > t);
    match (first, last) {
        (Some(a), Some(b)) => (a + b).div_ceil(2) * F,
        _ => x.len() / 2,
    }
}

fn gauss(rng: &mut StdRng) -> f32 {
    (0..12).map(|_| rng.random::<f32>()).sum::<f32>() - 6.0
}

fn noise(kind: &str, secs: f32, dbfs: f32, rng: &mut StdRng) -> Vec<f32> {
    let n = (secs * 16_000.0) as usize;
    let amp = 10f32.powf(dbfs / 20.0);
    let mut b = [0f32; 6];
    (0..n)
        .map(|i| {
            let w = gauss(rng);
            let base = match kind {
                "silence_digital" => 0.0,
                "noise_pink" | "noise_babble" => {
                    b[0] = 0.99886 * b[0] + w * 0.0555179;
                    b[1] = 0.99332 * b[1] + w * 0.0750759;
                    b[2] = 0.969 * b[2] + w * 0.153852;
                    b[3] = 0.8665 * b[3] + w * 0.3104856;
                    b[4] = 0.55 * b[4] + w * 0.5329522;
                    b[5] = -0.7616 * b[5] - w * 0.016898;
                    (b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + w * 0.5362) * 0.2
                }
                _ => w * 0.5,
            };
            let env = if kind == "noise_babble" {
                // 4 Hz syllable-like bursts with 30+ dB depth: passes an energy VAD.
                let ph = (i as f32 / 16_000.0 * 4.0).fract();
                (0.5 - 0.5 * (ph * std::f32::consts::TAU).cos())
                    .powi(3)
                    .max(0.003)
            } else {
                1.0
            };
            base * amp * env
        })
        .collect()
}

fn split_of(rank: usize) -> &'static str {
    if rank.is_multiple_of(2) {
        "dev"
    } else {
        "test"
    }
}

fn build(
    cache: &Path,
    limit: usize,
    threads: usize,
    model_path: &Path,
    lex: &Lexicon,
) -> Result<()> {
    let utts = load_so762(limit)?;
    println!("so762 test clips: {}", utts.len());
    // Speaker rank (dev/test) and strong accent (bottom quartile of mean utterance accuracy).
    let mut by_spk: HashMap<&str, Vec<f32>> = HashMap::new();
    for u in &utts {
        by_spk.entry(&u.speaker).or_default().push(u.accuracy);
    }
    let mut spk: Vec<(&str, f32)> = by_spk
        .iter()
        .map(|(k, v)| (*k, v.iter().sum::<f32>() / v.len() as f32))
        .collect();
    spk.sort_by(|a, b| a.0.cmp(b.0));
    let rank: HashMap<&str, usize> = spk.iter().enumerate().map(|(i, s)| (s.0, i)).collect();
    let mut by_acc = spk.clone();
    by_acc.sort_by(|a, b| a.1.total_cmp(&b.1));
    let strong: std::collections::HashSet<&str> = by_acc
        .iter()
        .take(by_acc.len().div_ceil(4))
        .map(|s| s.0)
        .collect();
    println!(
        "speakers {} (strong accent {}, mean accuracy {:.2} vs {:.2})",
        spk.len(),
        strong.len(),
        by_acc.iter().take(strong.len()).map(|s| s.1).sum::<f32>() / strong.len() as f32,
        by_acc.iter().skip(strong.len()).map(|s| s.1).sum::<f32>()
            / (by_acc.len() - strong.len()) as f32
    );
    let texts: Vec<Text> = utts.iter().map(text_of).collect::<Result<_>>()?;
    let nphones: Vec<usize> = texts
        .iter()
        .map(|t| t.variants.iter().map(|v| v[0].len()).sum())
        .collect();

    let per = utts.len().div_ceil(threads);
    let mut all: Vec<Case> = Vec::new();
    std::thread::scope(|sc| -> Result<()> {
        let mut hs = Vec::new();
        for c in 0..threads {
            let (utts, texts, nphones, rank, strong) = (&utts, &texts, &nphones, &rank, &strong);
            hs.push(sc.spawn(move || -> Result<Vec<Case>> {
                let eng = Engine::new(model_path, (16 / threads).max(1))?;
                let mut out = Vec::new();
                let lo = c * per;
                let hi = ((c + 1) * per).min(utts.len());
                for i in lo..hi {
                    let u = &utts[i];
                    let mut rng = StdRng::seed_from_u64(1000 + i as u64);
                    let samples = decode_wav(&std::fs::read(&u.wav)?)?;
                    let split = split_of(rank[u.speaker.as_str()]);
                    let st = strong.contains(u.speaker.as_str());
                    let complete = u.completeness >= 9.99;
                    let m =
                        |kind: &'static str| (kind, split, "so762", st, complete, u.id.as_str());
                    let sp = vad::measure(&samples);
                    let lp = eng.lp(&samples)?;
                    out.push(mk_case(&eng, &lp, &texts[i], m("pos"), sp));
                    // Other clip's text: random, and length-matched (same phone count +-).
                    let others: Vec<usize> = (0..utts.len())
                        .filter(|&j| utts[j].speaker != u.speaker && utts[j].text != u.text)
                        .collect();
                    let j = others[rng.random_range(0..others.len())];
                    out.push(mk_case(&eng, &lp, &texts[j], m("neg_other_random"), sp));
                    let mut near = others.clone();
                    near.sort_by_key(|&j| (nphones[j] as i32 - nphones[i] as i32).abs());
                    let j = near[rng.random_range(0..near.len().min(5))];
                    out.push(mk_case(
                        &eng,
                        &lp,
                        &texts[j],
                        m("neg_other_length_matched"),
                        sp,
                    ));
                    // Shuffled words (3 or more words, order must change).
                    if texts[i].words.len() >= 3 {
                        let mut idx: Vec<usize> = (0..texts[i].words.len()).collect();
                        for _ in 0..20 {
                            idx.shuffle(&mut rng);
                            let t: Vec<&String> = idx.iter().map(|&k| &texts[i].words[k]).collect();
                            if t.iter().zip(&texts[i].words).any(|(a, b)| *a != b) {
                                break;
                            }
                        }
                        let t = Text {
                            words: idx.iter().map(|&k| texts[i].words[k].clone()).collect(),
                            variants: idx.iter().map(|&k| texts[i].variants[k].clone()).collect(),
                        };
                        if t.words != texts[i].words {
                            out.push(mk_case(&eng, &lp, &t, m("neg_shuffled_words"), sp));
                        }
                    }
                    // Second half of the audio cut, and second half of the speech cut.
                    for (kind, cut) in [
                        ("neg_cut_half_audio", samples.len() / 2),
                        ("neg_cut_half_speech", speech_midpoint(&samples)),
                    ] {
                        let part = &samples[..cut.min(samples.len())];
                        if part.len() < clearspeak_inference::MIN_SAMPLES {
                            continue;
                        }
                        let lp = eng.lp(part)?;
                        out.push(mk_case(&eng, &lp, &texts[i], m(kind), vad::measure(part)));
                    }
                    // Synthetic silence and noise, one of each kind per 8 clips.
                    if i % 8 == 0 {
                        let kinds = [
                            ("silence_digital", -120.0),
                            ("silence_hiss", -62.0),
                            ("noise_white", -35.0),
                            ("noise_white", -18.0),
                            ("noise_pink", -28.0),
                            ("noise_babble", -25.0),
                        ];
                        for (k, (name, db)) in kinds.iter().enumerate() {
                            let secs = 2.0 + 4.0 * rng.random::<f32>();
                            let x = if *name == "silence_hiss" {
                                noise("noise_white", secs, *db, &mut rng)
                            } else {
                                noise(name, secs, *db, &mut rng)
                            };
                            let lp = eng.lp(&x)?;
                            let j = rng.random_range(0..utts.len());
                            let kind: &'static str = match (*name, k) {
                                ("silence_digital", _) => "neg_silence",
                                ("silence_hiss", _) => "neg_silence",
                                ("noise_babble", _) => "neg_noise_babble",
                                _ => "neg_noise_steady",
                            };
                            out.push(mk_case(
                                &eng,
                                &lp,
                                &texts[j],
                                (kind, split, "synth", false, false, &format!("{i}-{k}")),
                                vad::measure(&x),
                            ));
                        }
                    }
                    if i % 100 == 0 {
                        println!("  worker {c}: clip {i}");
                    }
                }
                Ok(out)
            }));
        }
        for h in hs {
            all.extend(h.join().expect("worker panicked")?);
        }
        Ok(())
    })?;

    // LibriSpeech test-clean (native), the clips listed in libri_test_clean.jsonl.
    let eng = Engine::new(model_path, 8)?;
    let mut n_libri = 0;
    for (k, line) in std::fs::read_to_string(LIBRI_JSONL)?.lines().enumerate() {
        let v: serde_json::Value = serde_json::from_str(line)?;
        let id = v["id"].as_str().context("id")?;
        let parts: Vec<&str> = id.split('-').collect();
        let dir = Path::new(LIBRI).join(parts[0]).join(parts[1]);
        let trans =
            std::fs::read_to_string(dir.join(format!("{}-{}.trans.txt", parts[0], parts[1])))?;
        let Some(text) = trans
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{id} ")))
        else {
            continue;
        };
        let wav = Path::new(&std::env::var("LIBRI_WAV_DIR").unwrap_or_default())
            .join(format!("{id}.wav"));
        let Ok(bytes) = std::fs::read(&wav) else {
            continue;
        };
        let samples = decode_wav(&bytes)?;
        let mut words = Vec::new();
        let mut variants = Vec::new();
        let mut ok = true;
        for w in tokenize(&text.to_lowercase()) {
            match pronounce(lex, &w) {
                Ok(v) => {
                    words.push(w.text.clone());
                    variants.push(v);
                }
                Err(_) => ok = false,
            }
        }
        if !ok || words.is_empty() {
            continue;
        }
        let lp = eng.lp(&samples)?;
        let t = Text { words, variants };
        all.push(mk_case(
            &eng,
            &lp,
            &t,
            ("pos", split_of(k), "libri", false, true, id),
            vad::measure(&samples),
        ));
        n_libri += 1;
    }
    println!("libri clips used: {n_libri}");
    std::fs::write(cache, serde_json::to_vec(&all)?)?;
    println!("wrote {} cases to {}", all.len(), cache.display());
    Ok(())
}

// ---------------------------------------------------------------- report

#[derive(Default, Clone, Copy)]
struct Rate {
    n: usize,
    hit: usize,
}
impl Rate {
    fn add(&mut self, hit: bool) {
        self.n += 1;
        self.hit += usize::from(hit);
    }
    fn pct(&self) -> f32 {
        if self.n == 0 {
            f32::NAN
        } else {
            100.0 * self.hit as f32 / self.n as f32
        }
    }
}

/// Whether the case is "not matched" under `v` (caught if it is a negative).
fn rejected(v: &Verifier, c: &Case) -> bool {
    if c.unalignable {
        return true;
    }
    let (chk, _) = v.check_with_speech(&c.words, &c.ev, c.speech, None);
    chk.status != clearspeak_domain::UtteranceStatus::Matched
}

struct Scores {
    /// catch rate per negative kind
    catch: Vec<(String, Rate)>,
    /// false rejection per positive group
    fr: Vec<(String, Rate)>,
}

fn pos_groups(c: &Case) -> Vec<&'static str> {
    let mut g = Vec::new();
    match c.source.as_str() {
        "libri" => g.push("libri (native)"),
        _ if !c.complete => g.push("so762 incomplete reads (info only)"),
        _ => {
            g.push("so762 complete reads");
            if c.strong {
                g.push("so762 strong accent, complete reads");
            }
        }
    }
    g
}

/// Groups that count against the false-rejection guard.
fn guarded(group: &str) -> bool {
    !group.contains("info only")
}

fn score(v: &Verifier, cases: &[&Case]) -> Scores {
    let mut catch: Vec<(String, Rate)> = Vec::new();
    let mut fr: Vec<(String, Rate)> = Vec::new();
    let slot = |m: &mut Vec<(String, Rate)>, k: &str| -> usize {
        m.iter().position(|(n, _)| n == k).unwrap_or_else(|| {
            m.push((k.to_owned(), Rate::default()));
            m.len() - 1
        })
    };
    for c in cases {
        let rej = rejected(v, c);
        if c.kind == "pos" {
            for g in pos_groups(c) {
                let i = slot(&mut fr, g);
                fr[i].1.add(rej);
            }
        } else {
            let i = slot(&mut catch, &c.kind);
            catch[i].1.add(rej);
        }
    }
    catch.sort_by(|a, b| a.0.cmp(&b.0));
    fr.sort_by(|a, b| a.0.cmp(&b.0));
    Scores { catch, fr }
}

fn fr_of(s: &Scores, g: &str) -> f32 {
    s.fr.iter()
        .find(|(n, _)| n == g)
        .map_or(0.0, |(_, r)| r.pct())
}

fn macro_catch(s: &Scores) -> f32 {
    s.catch.iter().map(|(_, r)| r.pct()).sum::<f32>() / s.catch.len().max(1) as f32
}

fn report(cache: &Path) -> Result<()> {
    let all: Vec<Case> = serde_json::from_slice(&std::fs::read(cache)?)?;
    let dev: Vec<&Case> = all.iter().filter(|c| c.split == "dev").collect();
    let test: Vec<&Case> = all.iter().filter(|c| c.split == "test").collect();
    println!(
        "cases: {} (dev {}, test {})",
        all.len(),
        dev.len(),
        test.len()
    );

    // Distribution of the main signals, for the README.
    let base = Verifier::new();
    let q = |mut v: Vec<f32>, p: f32| {
        v.sort_by(f32::total_cmp);
        if v.is_empty() {
            f32::NAN
        } else {
            v[((v.len() - 1) as f32 * p) as usize]
        }
    };
    println!("\nSignal quantiles on dev (default word_ok), per group: p10 / p50 / p90");
    let mut groups: Vec<(String, Vec<[f32; 5]>)> = Vec::new();
    for c in &dev {
        if c.unalignable || c.speech.speech_ms == 0 {
            continue;
        }
        let s = base.signals_with_speech(&c.words, &c.ev, c.speech, None);
        let g = if c.kind == "pos" {
            if c.source == "libri" {
                "pos libri".to_owned()
            } else if !c.complete {
                "pos so762 incomplete".to_owned()
            } else if c.strong {
                "pos so762 strong".to_owned()
            } else {
                "pos so762 other".to_owned()
            }
        } else {
            c.kind.clone()
        };
        let row = [
            s.per,
            s.coverage,
            s.lr_per_phone.unwrap_or(f32::NAN),
            s.longest_gap,
            s.lr_coverage.unwrap_or(f32::NAN),
        ];
        match groups.iter_mut().find(|(n, _)| *n == g) {
            Some((_, v)) => v.push(row),
            None => groups.push((g, vec![row])),
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    if std::env::var("TAILS").is_ok() {
        // Worst 6% of the strong-accent positives on each signal (high PER, low coverage, low LR).
        for (g, v) in &groups {
            if g.starts_with("pos") {
                let col = |k: usize| {
                    let x: Vec<f32> = v.iter().map(|r| r[k]).filter(|x| x.is_finite()).collect();
                    format!(
                        "p94 {:.2} p98 {:.2} p99 {:.2} max {:.2}",
                        q(x.clone(), 0.94),
                        q(x.clone(), 0.98),
                        q(x.clone(), 0.99),
                        q(x.clone(), 1.0)
                    )
                };
                let lo = |k: usize| {
                    let x: Vec<f32> = v.iter().map(|r| r[k]).filter(|x| x.is_finite()).collect();
                    format!(
                        "p06 {:.2} p02 {:.2} p01 {:.2} min {:.2}",
                        q(x.clone(), 0.06),
                        q(x.clone(), 0.02),
                        q(x.clone(), 0.01),
                        q(x.clone(), 0.0)
                    )
                };
                println!(
                    "{g}: PER {} | cov {} | LR {} | gap {}",
                    col(0),
                    lo(1),
                    lo(2),
                    col(3)
                );
            }
        }
    }
    println!(
        "| group | n | PER | coverage | LR/phone | longest gap | LR coverage |\n|---|---|---|---|---|---|---|"
    );
    for (g, v) in &groups {
        let col = |k: usize| {
            let x: Vec<f32> = v.iter().map(|r| r[k]).filter(|x| x.is_finite()).collect();
            format!(
                "{:.2} / {:.2} / {:.2}",
                q(x.clone(), 0.1),
                q(x.clone(), 0.5),
                q(x, 0.9)
            )
        };
        println!(
            "| {g} | {} | {} | {} | {} | {} | {} |",
            v.len(),
            col(0),
            col(1),
            col(2),
            col(3),
            col(4)
        );
    }

    // Tuning on dev: the alignment costs come from a small outer grid; the decision
    // thresholds are found by coordinate ascent. Objective: macro catch rate, minus a
    // heavy penalty for every percent of false rejection above the dev guard.
    let max_fr: f32 = std::env::var("MAX_FR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.25); // dev guard, percent: much tighter than the 2% gate, because speaker-level variance makes test worse than dev
    let objective = |v: &Verifier, sigs: &[(&Case, Option<clearspeak_verify::Signals>)]| -> f32 {
        let mut catch: HashMap<&str, Rate> = HashMap::new();
        let mut fr: HashMap<&'static str, Rate> = HashMap::new();
        for (c, s) in sigs {
            let rej = match s {
                None => true,
                Some(s) => v.decide(s) != clearspeak_domain::UtteranceStatus::Matched,
            };
            if c.kind == "pos" {
                for g in pos_groups(c) {
                    fr.entry(g).or_default().add(rej);
                }
            } else {
                catch.entry(c.kind.as_str()).or_default().add(rej);
            }
        }
        let worst_fr = fr
            .iter()
            .filter(|(g, _)| guarded(g))
            .map(|(_, r)| r.pct())
            .fold(0.0, f32::max);
        let m = catch.values().map(Rate::pct).sum::<f32>() / catch.len().max(1) as f32;
        m - 25.0 * (worst_fr - max_fr).max(0.0)
    };
    let mut best: Option<(f32, VerifyConfig)> = None;
    let mut tried = 0;
    for &word_ok in &[0.45f32, 0.55] {
        for &disc in &[0.0f32, 0.4] {
            for &ins in &[0.6f32, 0.8] {
                for &del in &[0.7f32, 0.9] {
                    for &present in &[-1.5f32, -2.5, -3.5] {
                        let mut cfg = VerifyConfig {
                            word_ok,
                            low_posterior_discount: disc,
                            ins_cost: ins,
                            del_cost: del,
                            word_lr_present: present,
                            ..VerifyConfig::default()
                        };
                        let sv = Verifier::with_config(cfg.clone());
                        let sigs: Vec<_> = dev
                            .iter()
                            .map(|c| {
                                (
                                    *c,
                                    (!c.unalignable).then(|| {
                                        sv.signals_with_speech(&c.words, &c.ev, c.speech, None)
                                    }),
                                )
                            })
                            .collect();
                        // Start strict: reject anything not clearly matched, then loosen where it helps.
                        cfg.per_matched = 0.4;
                        cfg.coverage_matched = 0.7;
                        let axes: [(&str, &[f32]); 5] = [
                            (
                                "per",
                                &[0.2, 0.25, 0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6, 0.7],
                            ),
                            (
                                "cov",
                                &[0.3, 0.4, 0.5, 0.6, 0.7, 0.75, 0.8, 0.85, 0.9, 0.95],
                            ),
                            (
                                "gap",
                                &[0.1, 0.15, 0.2, 0.25, 0.3, 0.35, 0.4, 0.5, 0.7, 1.0],
                            ),
                            ("lrcov", &[0.0, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9]),
                            (
                                "lr",
                                &[f32::NEG_INFINITY, -1.5, -2.0, -2.5, -3.0, -3.5, -4.0, -5.0],
                            ),
                        ];
                        let mut cur = objective(&Verifier::with_config(cfg.clone()), &sigs);
                        for _round in 0..3 {
                            for (name, vals) in &axes {
                                for &x in *vals {
                                    let mut t = cfg.clone();
                                    match *name {
                                        "per" => t.per_matched = x,
                                        "cov" => t.coverage_matched = x,
                                        "gap" => t.gap_max = x,
                                        "lrcov" => t.lr_coverage_min = x,
                                        _ => t.lr_min = x,
                                    }
                                    tried += 1;
                                    let o = objective(&Verifier::with_config(t.clone()), &sigs);
                                    if o > cur + 1e-4 {
                                        cur = o;
                                        cfg = t;
                                    }
                                }
                            }
                        }
                        if best.as_ref().is_none_or(|b| cur > b.0) {
                            best = Some((cur, cfg));
                        }
                    }
                }
            }
        }
    }
    println!("\nconfigs evaluated: {tried}");
    let Some((_, cfg)) = best else {
        bail!("no config meets the dev false-rejection guard of {max_fr}%")
    };
    println!("chosen config: {}", serde_json::to_string(&cfg)?);
    let v = Verifier::with_config(cfg);
    for (name, set) in [("DEV", &dev), ("TEST", &test)] {
        let s = score(&v, set);
        println!("\n### {name}\n| negative type | n | caught % |\n|---|---|---|");
        for (k, r) in &s.catch {
            println!("| {k} | {} | {:.1} |", r.n, r.pct());
        }
        let tot: Rate = s.catch.iter().fold(Rate::default(), |a, (_, r)| Rate {
            n: a.n + r.n,
            hit: a.hit + r.hit,
        });
        println!("| all negatives (pooled) | {} | {:.1} |", tot.n, tot.pct());
        println!("| macro average over types | | {:.1} |", macro_catch(&s));
        println!("\n| positives | n | wrongly rejected % |\n|---|---|---|");
        for (k, r) in &s.fr {
            println!("| {k} | {} | {:.2} |", r.n, r.pct());
        }
        println!(
            "strong-accent complete reads false rejection: {:.2}%",
            fr_of(&s, "so762 strong accent, complete reads")
        );
    }
    // Status breakdown on test negatives and latency.
    let t0 = std::time::Instant::now();
    let mut count = 0;
    let mut stat: HashMap<(String, String), usize> = HashMap::new();
    for c in &test {
        if c.unalignable {
            continue;
        }
        let (chk, _) = v.check_with_speech(&c.words, &c.ev, c.speech, None);
        *stat
            .entry((c.kind.clone(), format!("{:?}", chk.status)))
            .or_default() += 1;
        count += 1;
    }
    println!(
        "\ncheck time (excl. VAD): {:.3} ms per case over {count} cases",
        t0.elapsed().as_secs_f64() * 1000.0 / count as f64
    );
    let mut st: Vec<_> = stat.into_iter().collect();
    st.sort();
    println!("\nverdict counts on test:");
    for ((k, s), n) in st {
        println!("  {k:28} {s:10} {n}");
    }
    Ok(())
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cache = PathBuf::from(arg(&args, "--cache").context("--cache <file>")?);
    match args.first().map(String::as_str) {
        Some("build") => {
            let model = PathBuf::from(std::env::var("MODEL_PATH").context("MODEL_PATH")?);
            let lex = Lexicon::load_cmudict(Path::new(
                &std::env::var("LEXICON_PATH").context("LEXICON_PATH")?,
            ))?;
            let limit = arg(&args, "--limit")
                .and_then(|s| s.parse().ok())
                .unwrap_or(2500);
            let threads = arg(&args, "--threads")
                .and_then(|s| s.parse().ok())
                .unwrap_or(4);
            build(&cache, limit, threads, &model, &lex)
        }
        Some("report") => report(&cache),
        _ => bail!("usage: verify_eval build|report --cache <file> [--limit N] [--threads T]"),
    }
}
