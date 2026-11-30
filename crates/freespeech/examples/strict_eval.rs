//! Strict free speech evaluation (PA-ML-6). Two modes.
//!
//! ```text
//! cargo run --release -p clearspeak-freespeech --features metal --example strict_eval -- \
//!     gate  --manifest synth.jsonl --half dev --max 300 --thresholds 0.15,0.2,0.3 --out gate.json
//! cargo run --release -p clearspeak-freespeech --features metal --example strict_eval -- \
//!     order --so762 so762.jsonl --neg negatives.jsonl --synth synth.jsonl --half all --out order.json
//! ```
//!
//! Manifests are the frozen PA-EVAL-1 ones (`git show origin/phase5a/eval:qa/accuracy/manifests/...`);
//! audio is read from `CLEARSPEAK_ACCURACY_DIR` (default `~/clearspeak-data/accuracy`) and
//! `SO762_DIR` (default `~/languageapp-phase0-speech-ai/ml/data/speechocean762`).
//! Needs `MODEL_PATH`, `LEXICON_PATH` and Whisper (`WHISPER_MODEL_PATH`).
//! Whisper transcripts are cached in `--cache <file>` so sweeps do not re-run it.
//!
//! * `gate`: free-speech reads of the synthetic accent set. For every clip the
//!   pipeline runs once without the strict check (the baseline, what main does
//!   today) and once per threshold with it. A word is mispronounced when the
//!   manifest labels one of its phones `sub` or `del`. Reported: how many of
//!   those words are marked good (no verdict worse than native / no wrong
//!   verdict), how many native words are falsely flagged, and the precision of
//!   the phones set to wrong.
//! * `order`: the word-order second opinion. so762 clips scored against their
//!   own text and against a seeded word shuffle of it, by speaker rung; the
//!   synthetic shuffled-word reads of the negative set and the native TTS reads
//!   as controls.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use clearspeak_asr::{
    Asr, AsrDetailed, AsrError, AsrRequest, asr_word_order_check_with, normalise_word,
};
use clearspeak_domain::{
    Accent, AsrTranscript, AudioQuality, FreeSpeechResult, FreeSpeechTask, PhoneError, PhoneLevel,
    PhoneToken,
};
use clearspeak_freespeech::strict::{ProbeInsertion, WordProbe};
use clearspeak_freespeech::{FreePhoneSource, FreeSpan, Meta, Pipeline, StrictConfig};
use clearspeak_inference::AcousticModel;
use clearspeak_scoring::ReadSpeech;
use clearspeak_scoring::config::Config;
use clearspeak_speech::align::Emission;
use clearspeak_speech::audio;
use clearspeak_speech::gop::align_utterance;
use clearspeak_speech::lexicon::Lexicon;
use clearspeak_speech::recognise::{forced_vs_free, recognise};
use clearspeak_speech::tokens::PhoneVocab;
use serde::Deserialize;

// ---------------------------------------------------------------- phone source

/// The model's own free phone decode and the lexicon, for the strict check.
struct ModelPhones {
    model: AcousticModel,
    vocab: PhoneVocab,
    lexicon: Lexicon,
}

impl ModelPhones {
    fn load(cfg: &Config) -> Result<Self> {
        let model = AcousticModel::load(&cfg.model)?;
        let v = model.vocab();
        let vocab = PhoneVocab::new(v.blank_id, &v.labels)?;
        Ok(Self {
            model,
            vocab,
            lexicon: Lexicon::load_cmudict(&cfg.lexicon)?,
        })
    }
}

impl FreePhoneSource for ModelPhones {
    fn probe(&self, samples: &[f32], words: &[String]) -> Option<Vec<WordProbe>> {
        let variants: Vec<Vec<Vec<PhoneToken>>> = words
            .iter()
            .map(|w| {
                self.lexicon
                    .variants(w)
                    .into_iter()
                    .map(|p| p.phones)
                    .collect::<Vec<_>>()
            })
            .collect();
        if variants.iter().any(Vec::is_empty) {
            return None;
        }
        let lp = self.model.log_posteriors(samples).ok()?;
        let em = Emission::new(&lp.data, lp.frames, lp.vocab);
        let aligned = align_utterance(&em, &self.vocab, &variants).ok()?;
        let free = recognise(&em, &self.vocab);
        let evidence = forced_vs_free(&aligned, &free, &em, &self.vocab);
        let ms = clearspeak_speech::FRAME_MS;
        Some(
            evidence
                .iter()
                .enumerate()
                .map(|(w, ev)| WordProbe {
                    expected: variants[w][aligned.chosen[w]]
                        .iter()
                        .map(|t| t.phoneme)
                        .collect(),
                    free: free
                        .phones
                        .iter()
                        .filter(|p| {
                            let mid = (p.start_frame + p.end_frame) / 2;
                            mid >= ev.start_frame && mid < ev.end_frame
                        })
                        .map(|p| FreeSpan {
                            phoneme: p.token.phoneme,
                            start_ms: p.start_frame as u32 * ms,
                            end_ms: p.end_frame as u32 * ms,
                            posterior: p.posterior,
                        })
                        .collect(),
                    lr_per_frame: ev.lr_per_frame,
                    insertions: ev
                        .insertions
                        .iter()
                        .map(|i| ProbeInsertion {
                            after_phone_index: i.after_phone_index,
                            phoneme: i.token.phoneme,
                            posterior: i.posterior,
                        })
                        .collect(),
                })
                .collect(),
        )
    }
}

// ------------------------------------------------------------------- ASR cache

fn fnv(samples: &[f32], hint: &str, offset: u32) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for s in samples {
        for b in s.to_le_bytes() {
            eat(b);
        }
    }
    for b in hint.bytes().chain(offset.to_le_bytes()) {
        eat(b);
    }
    h
}

type Entry = (AsrTranscript, Vec<Vec<f32>>);

/// Whisper behind a memo (and an optional JSONL file), so a sweep over
/// thresholds transcribes each clip once.
struct CachedAsr {
    inner: Arc<dyn Asr>,
    memo: Mutex<HashMap<u64, Entry>>,
    file: Option<PathBuf>,
}

impl CachedAsr {
    fn new(inner: Arc<dyn Asr>, file: Option<PathBuf>) -> Result<Self> {
        let mut memo = HashMap::new();
        if let Some(f) = file.as_ref().filter(|f| f.is_file()) {
            for line in std::fs::read_to_string(f)?.lines() {
                let (k, v) = line.split_once('\t').context("bad cache line")?;
                memo.insert(u64::from_str_radix(k, 16)?, serde_json::from_str(v)?);
            }
            eprintln!("asr cache: {} entries from {}", memo.len(), f.display());
        }
        Ok(Self {
            inner,
            memo: Mutex::new(memo),
            file,
        })
    }
}

#[async_trait::async_trait]
impl Asr for CachedAsr {
    fn name(&self) -> &'static str {
        "cached"
    }
    fn model_version(&self) -> &str {
        self.inner.model_version()
    }
    async fn transcribe(&self, request: &AsrRequest) -> Result<AsrTranscript, AsrError> {
        self.transcribe_detailed_at(request, 0)
            .await
            .map(|d| d.transcript)
    }
    async fn transcribe_at(
        &self,
        request: &AsrRequest,
        offset_ms: u32,
    ) -> Result<AsrTranscript, AsrError> {
        self.transcribe_detailed_at(request, offset_ms)
            .await
            .map(|d| d.transcript)
    }
    async fn transcribe_detailed_at(
        &self,
        request: &AsrRequest,
        offset_ms: u32,
    ) -> Result<AsrDetailed, AsrError> {
        let key = fnv(
            &request.samples_16k,
            request.hint.as_deref().unwrap_or(""),
            offset_ms,
        );
        if let Some((t, p)) = self.memo.lock().unwrap().get(&key).cloned() {
            return Ok(AsrDetailed {
                transcript: t,
                token_probs: p,
            });
        }
        let d = self
            .inner
            .transcribe_detailed_at(request, offset_ms)
            .await?;
        let entry: Entry = (d.transcript.clone(), d.token_probs.clone());
        if let Some(f) = &self.file {
            use std::io::Write;
            if let Ok(mut fh) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(f)
            {
                let _ = writeln!(fh, "{key:x}\t{}", serde_json::to_string(&entry).unwrap());
            }
        }
        self.memo.lock().unwrap().insert(key, entry);
        Ok(d)
    }
}

// ------------------------------------------------------------------- utilities

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, (self.next() % (i as u64 + 1)) as usize);
        }
    }
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// Word edit alignment: for each of `a`, the index of the word of `b` it is
/// equal to or was substituted by (`None` when it was dropped).
fn align_words(a: &[String], b: &[String]) -> Vec<Option<usize>> {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, v) in d[0].iter_mut().enumerate() {
        *v = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            d[i][j] = (d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]))
                .min(d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1);
        }
    }
    let (mut i, mut j) = (n, m);
    let mut out = vec![None; n];
    while i > 0 && j > 0 {
        if d[i][j] == d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]) {
            out[i - 1] = Some(j - 1);
            i -= 1;
            j -= 1;
        } else if d[i][j] == d[i - 1][j] + 1 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    out
}

#[derive(Debug, Clone, Deserialize)]
struct Label {
    kind: String,
    #[serde(default)]
    level: String,
}

#[derive(Debug, Clone, Deserialize)]
struct MWord {
    text: String,
    phones: Vec<String>,
}

fn null_as_empty<'de, D, T>(d: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Deserialize)]
struct Row {
    kind: String,
    half: String,
    wav: String,
    text: String,
    #[serde(default)]
    rung: String,
    #[serde(default)]
    l1: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    labels: Vec<Label>,
    #[serde(default, deserialize_with = "null_as_empty")]
    words: Vec<MWord>,
}

fn read_rows(path: &str, half: &str) -> Result<Vec<Row>> {
    let mut out = Vec::new();
    for line in std::fs::read_to_string(path)
        .with_context(|| format!("read {path}"))?
        .lines()
        .filter(|l| !l.trim().is_empty())
    {
        let r: Row = serde_json::from_str(line)?;
        if half == "all" || r.half == half {
            out.push(r);
        }
    }
    Ok(out)
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

fn wav_path(r: &Row) -> PathBuf {
    if let Some(rel) = r.wav.strip_prefix("data:") {
        let root = std::env::var("CLEARSPEAK_ACCURACY_DIR")
            .map_or_else(|_| home().join("clearspeak-data/accuracy"), PathBuf::from);
        root.join(rel)
    } else {
        let rel = r.wav.strip_prefix("so762:").unwrap_or(&r.wav);
        let root = std::env::var("SO762_DIR").map_or_else(
            |_| home().join("languageapp-phase0-speech-ai/ml/data/speechocean762"),
            PathBuf::from,
        );
        root.join(rel)
    }
}

fn load_samples(r: &Row) -> Result<Vec<f32>> {
    let p = wav_path(r);
    Ok(audio::decode_wav(
        &std::fs::read(&p).with_context(|| p.display().to_string())?,
    )?)
}

fn meta(id: u128) -> Meta {
    Meta {
        attempt_id: uuid::Uuid::from_u128(id),
        task: FreeSpeechTask::OpenQuestion,
        l1: None,
        target_accent: Accent::Us,
        hint: None,
        audio_quality: AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
    }
}

fn pct(n: usize, d: usize) -> f64 {
    if d == 0 {
        0.0
    } else {
        100.0 * n as f64 / d as f64
    }
}

async fn open_asr(args: &[String]) -> Result<Arc<CachedAsr>> {
    let asr = clearspeak_asr::from_env().context("whisper ASR")?;
    let asr = asr.context("ASR_PROVIDER=off")?;
    Ok(Arc::new(CachedAsr::new(
        asr,
        arg(args, "--cache").map(PathBuf::from),
    )?))
}

// ------------------------------------------------------------------------ gate

#[derive(Default, Clone)]
struct Acc {
    mis: usize,
    mis_unrecognised: usize,
    mis_unscored: usize,
    mis_scored: usize,
    /// Of the scored ones, Whisper wrote a different word than the target.
    mis_rewritten: usize,
    /// Scored and Whisper wrote the intended word (the case the strict check is for).
    mis_exact: usize,
    mis_exact_good: usize,
    mis_exact_nowrong: usize,
    /// No phone worse than native (level Native or no flag) with confidence >= 0.5.
    mis_good_strict: usize,
    /// No wrong phone.
    mis_good_lenient: usize,
    ins_hosts: usize,
    ins_scored: usize,
    ins_good_strict: usize,
    native_words: usize,
    native_scored: usize,
    native_wrong: usize,
    native_any: usize,
    phones_set_wrong: usize,
    phones_set_wrong_true: usize,
    /// "set kind -> truth kind" phone counts.
    kinds: std::collections::BTreeMap<String, usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Good,
    Accented,
    Wrong,
}

fn shown(p: &clearspeak_domain::PhoneScore) -> Shown {
    if p.confidence < 0.5 {
        return Shown::Good;
    }
    match p.level {
        Some(PhoneLevel::Wrong) => Shown::Wrong,
        Some(PhoneLevel::Accented) => Shown::Accented,
        Some(_) => Shown::Good,
        None if p.error.is_some() => Shown::Wrong,
        None => Shown::Good,
    }
}

/// `wrong`, `ins`, `accented` or `native`, from a manifest label (synthetic
/// labels carry `kind`, so762 labels carry `level`).
fn tier(l: &Label) -> &'static str {
    if l.kind.starts_with("sub") || l.kind == "del" || l.level == "wrong" {
        "wrong"
    } else if l.kind.starts_with("ins") {
        "ins"
    } else if l.level == "accented" {
        "accented"
    } else {
        "native"
    }
}

fn account(acc: &mut Acc, row: &Row, res: &FreeSpeechResult) {
    let mkeys: Vec<String> = row.words.iter().map(|w| normalise_word(&w.text)).collect();
    let fkeys: Vec<String> = res.words.iter().map(|w| normalise_word(&w.text)).collect();
    let pairs = align_words(&mkeys, &fkeys);
    let mut offset = 0;
    for (wi, w) in row.words.iter().enumerate() {
        let labels = &row.labels[offset..offset + w.phones.len()];
        offset += w.phones.len();
        let has_wrong = labels.iter().any(|l| tier(l) == "wrong");
        let has_ins = labels.iter().any(|l| tier(l) == "ins");
        let paired = pairs[wi];
        let exact = paired.is_some_and(|fi| fkeys[fi] == mkeys[wi]);
        let scored = paired.and_then(|fi| res.words[fi].score.as_ref());
        if let (Some(s), true) = (scored, exact && !w.phones.is_empty())
            && s.phones.len() == w.phones.len()
        {
            {
                for (p, l) in s.phones.iter().zip(labels) {
                    let set = match (p.level, p.error) {
                        (Some(PhoneLevel::Wrong), Some(PhoneError::Deletion)) => "wrong-del",
                        (Some(PhoneLevel::Wrong), _) => "wrong-sub",
                        (Some(PhoneLevel::Accented), _) => "accented",
                        (None, Some(_)) if p.confidence >= 0.5 => "main-flag",
                        _ => "ok",
                    };
                    let truth = match (l.kind.split(':').next().unwrap_or(""), tier(l)) {
                        ("sub", _) => "sub",
                        ("del", _) => "del",
                        (_, "ins") => "ins-host",
                        (_, "wrong") => "sub",
                        (_, "accented") => "accented",
                        _ => "native",
                    };
                    *acc.kinds.entry(format!("{set} -> {truth}")).or_default() += 1;
                    if p.level == Some(PhoneLevel::Wrong) {
                        acc.phones_set_wrong += 1;
                        acc.phones_set_wrong_true += usize::from(truth == "sub" || truth == "del");
                    }
                }
            }
        }
        if has_wrong {
            acc.mis += 1;
            match (paired, scored) {
                (None, _) => acc.mis_unrecognised += 1,
                (Some(_), None) => acc.mis_unscored += 1,
                (Some(_), Some(s)) => {
                    if !exact {
                        acc.mis_rewritten += 1;
                    }
                    acc.mis_scored += 1;
                    let v: Vec<Shown> = s.phones.iter().map(shown).collect();
                    if exact {
                        acc.mis_exact += 1;
                        acc.mis_exact_good += usize::from(v.iter().all(|&x| x == Shown::Good));
                        acc.mis_exact_nowrong += usize::from(v.iter().all(|&x| x != Shown::Wrong));
                    }
                    acc.mis_good_strict += usize::from(v.iter().all(|&x| x == Shown::Good));
                    acc.mis_good_lenient += usize::from(v.iter().all(|&x| x != Shown::Wrong));
                }
            }
        } else if has_ins {
            acc.ins_hosts += 1;
            if let Some(s) = scored {
                acc.ins_scored += 1;
                acc.ins_good_strict +=
                    usize::from(s.phones.iter().all(|p| shown(p) == Shown::Good));
            }
        } else if labels.iter().all(|l| tier(l) == "native") {
            acc.native_words += 1;
            if let (Some(s), true) = (scored, exact) {
                acc.native_scored += 1;
                let v: Vec<Shown> = s.phones.iter().map(shown).collect();
                acc.native_wrong += usize::from(v.contains(&Shown::Wrong));
                acc.native_any += usize::from(v.iter().any(|&x| x != Shown::Good));
            }
        }
    }
}

fn acc_json(a: &Acc) -> serde_json::Value {
    serde_json::json!({
        "mispronounced_words": a.mis,
        "dropped_by_asr": a.mis_unrecognised,
        "recognised_but_unscored": a.mis_unscored,
        "scored": a.mis_scored,
        "of_which_whisper_wrote_another_word": a.mis_rewritten,
        "intended_word_scored": a.mis_exact,
        "intended_word_marked_good_pct": pct(a.mis_exact_good, a.mis_exact),
        "intended_word_no_wrong_pct": pct(a.mis_exact_nowrong, a.mis_exact),
        "marked_good_strict_of_scored_pct": pct(a.mis_good_strict, a.mis_scored),
        "marked_good_strict_of_all_pct": pct(a.mis_good_strict, a.mis),
        "marked_good_no_wrong_of_scored_pct": pct(a.mis_good_lenient, a.mis_scored),
        "marked_good_no_wrong_of_all_pct": pct(a.mis_good_lenient, a.mis),
        "insertion_host_words": a.ins_hosts,
        "insertion_host_marked_good_pct": pct(a.ins_good_strict, a.ins_scored),
        "native_words_scored": a.native_scored,
        "native_words_flagged_wrong_pct": pct(a.native_wrong, a.native_scored),
        "native_words_flagged_any_pct": pct(a.native_any, a.native_scored),
        "phone_kinds": a.kinds,
        "phones_set_wrong": a.phones_set_wrong,
        "phones_set_wrong_precision_pct": pct(a.phones_set_wrong_true, a.phones_set_wrong),
    })
}

async fn gate(args: &[String]) -> Result<()> {
    let manifest = arg(args, "--manifest").context("--manifest synth.jsonl")?;
    let half = arg(args, "--half").unwrap_or_else(|| "dev".into());
    let max: usize = arg(args, "--max").map_or(Ok(300), |v| v.parse())?;
    let seed: u64 = arg(args, "--seed").map_or(Ok(1), |v| v.parse())?;
    // "wrong_lr/accent_lr" pairs, e.g. "-1.5/-0.3,-1.0/-0.3".
    let configs: Vec<(f32, f32)> = arg(args, "--configs")
        .unwrap_or_else(|| "-1.5/-0.3".into())
        .split(',')
        .map(|c| {
            let (a, b) = c.split_once('/').context("--configs wrong/accent")?;
            Ok((a.parse()?, b.parse()?))
        })
        .collect::<Result<_>>()?;
    let unsure: f32 = arg(args, "--unsure-factor").map_or(Ok(1.0), |v| v.parse())?;
    let cfg = Config::from_env()?;
    let scorer = Arc::new(cfg.build_scorer()?);
    let backend = Arc::new(ReadSpeech(scorer));
    let phones: Arc<dyn FreePhoneSource> = Arc::new(ModelPhones::load(&cfg)?);
    let asr = open_asr(args).await?;

    let mut rows = read_rows(&manifest, &half)?;
    rows.retain(|r| r.kind == "l1_substitution" || r.kind == "native_tts" || r.kind == "read");
    let mut rng = Rng(seed);
    rng.shuffle(&mut rows);
    // Keep a quarter native.
    let (mut sub, mut nat): (Vec<Row>, Vec<Row>) = rows
        .into_iter()
        .partition(|r| r.kind == "l1_substitution" || r.kind == "read");
    sub.truncate(max * 3 / 4);
    nat.truncate(max / 4);
    sub.extend(nat);
    eprintln!("{} clips ({half})", sub.len());

    let mk = |t: Option<(f32, f32)>| {
        let p = Pipeline::new(asr.clone(), backend.clone());
        match t {
            None => p,
            Some((w, a)) => p.with_phone_source(
                Some(phones.clone()),
                StrictConfig {
                    wrong_lr: w,
                    accent_lr: a,
                    unsure_factor: unsure,
                    ..Default::default()
                },
            ),
        }
    };
    let mut cfgs: Vec<(String, Arc<Pipeline>)> =
        vec![("baseline (no strict check)".into(), Arc::new(mk(None)))];
    for &(w, a) in &configs {
        cfgs.push((
            format!("strict wrong_lr {w} accent_lr {a} unsure {unsure}"),
            Arc::new(mk(Some((w, a)))),
        ));
    }
    // accumulators: config x group ("all", "mild", "strong", "native")
    let mut accs: Vec<HashMap<String, Acc>> = vec![HashMap::new(); cfgs.len()];
    let started = std::time::Instant::now();
    for (n, row) in sub.iter().enumerate() {
        let samples = load_samples(row)?;
        for (c, (_, p)) in cfgs.iter().enumerate() {
            let res = p.score_answer(meta(n as u128), samples.clone()).await?;
            for g in [
                "all",
                row.rung.as_str(),
                row.l1.as_deref().unwrap_or("native"),
            ] {
                account(accs[c].entry(g.to_string()).or_default(), row, &res);
            }
        }
        if n % 25 == 0 {
            eprintln!(
                "[{}/{}] {:.0}s",
                n + 1,
                sub.len(),
                started.elapsed().as_secs_f64()
            );
        }
    }
    let mut out = serde_json::Map::new();
    for ((name, _), a) in cfgs.iter().zip(&accs) {
        let groups: serde_json::Map<String, serde_json::Value> =
            a.iter().map(|(k, v)| (k.clone(), acc_json(v))).collect();
        out.insert(name.clone(), groups.into());
    }
    let text = serde_json::to_string_pretty(&serde_json::json!({
        "half": half, "clips": sub.len(), "seed": seed, "results": out,
    }))?;
    if let Some(o) = arg(args, "--out") {
        std::fs::write(o, &text)?;
    }
    println!("{text}");
    Ok(())
}

// ----------------------------------------------------------------------- order

fn shuffled_text(text: &str, rng: &mut Rng) -> Option<String> {
    let words: Vec<String> = text.split_whitespace().map(normalise_word).collect();
    if words.len() < 3 {
        return None;
    }
    for _ in 0..30 {
        let mut s = words.clone();
        rng.shuffle(&mut s);
        if s != words {
            return Some(s.join(" "));
        }
    }
    None
}

#[derive(Default, Clone)]
struct OrderAcc {
    real_n: usize,
    real_rejected: usize,
    shuf_n: usize,
    shuf_caught: usize,
}

async fn order(args: &[String]) -> Result<()> {
    let half = arg(args, "--half").unwrap_or_else(|| "all".into());
    let seed: u64 = arg(args, "--seed").map_or(Ok(7), |v| v.parse())?;
    let thresholds: Vec<f32> = arg(args, "--thresholds")
        .unwrap_or_else(|| "0.5,0.6,0.7,0.75,0.8,0.9,0.99".into())
        .split(',')
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()?;
    let asr = open_asr(args).await?;
    let transcribe = |samples: Vec<f32>| {
        let asr = asr.clone();
        async move {
            asr.transcribe(&AsrRequest {
                samples_16k: samples,
                language: Some("en".into()),
                hint: None,
                timeout_ms: 30_000,
            })
            .await
            .map(|t| t.text)
        }
    };
    let mut rng = Rng(seed);
    let mut out = serde_json::Map::new();
    // (group, target, whisper text, is_real_target)
    let mut samples: Vec<(String, String, String, bool)> = Vec::new();

    if let Some(path) = arg(args, "--so762") {
        let rows = read_rows(&path, &half)?;
        eprintln!("so762: {} clips", rows.len());
        for (i, r) in rows.iter().enumerate() {
            let heard = transcribe(load_samples(r)?).await?;
            let g = format!("so762/{}/{}", r.half, r.rung);
            samples.push((g.clone(), r.text.clone(), heard.clone(), true));
            if let Some(s) = shuffled_text(&r.text, &mut rng) {
                samples.push((g, s, heard, false));
            }
            if i % 100 == 0 {
                eprintln!("so762 [{i}/{}]", rows.len());
            }
        }
    }
    if let Some(path) = arg(args, "--neg") {
        // Audio is the shuffled words (`said`); the target is the real text.
        let mut rows = read_rows(&path, &half)?;
        rows.retain(|r| r.kind == "shuffled_words");
        eprintln!("neg shuffled: {} clips", rows.len());
        for r in &rows {
            let heard = transcribe(load_samples(r)?).await?;
            samples.push((
                format!("tts-shuffled/{}", r.half),
                r.text.clone(),
                heard,
                false,
            ));
        }
    }
    if let Some(path) = arg(args, "--synth") {
        let mut rows = read_rows(&path, &half)?;
        rows.retain(|r| r.kind == "native_tts");
        eprintln!("native tts: {} clips", rows.len());
        for r in &rows {
            let heard = transcribe(load_samples(r)?).await?;
            samples.push((
                format!("tts-native/{}", r.half),
                r.text.clone(),
                heard,
                true,
            ));
        }
    }

    if let Some(o) = arg(args, "--samples") {
        let lines: Vec<String> = samples
            .iter()
            .map(|(g, target, heard, real)| {
                let v = clearspeak_asr::asr_word_order_check(target, heard);
                serde_json::json!({"group": g, "target": target, "heard": heard, "right_text": real, "coverage": v.map(|v| v.coverage), "in_order": v.map(|v| v.matched_in_order)})
                    .to_string()
            })
            .collect();
        std::fs::write(o, lines.join("\n"))?;
    }
    for &t in &thresholds {
        let mut groups: HashMap<String, OrderAcc> = HashMap::new();
        for (g, target, heard, real) in &samples {
            let Some(v) = asr_word_order_check_with(target, heard, t) else {
                continue;
            };
            for key in [
                g.clone(),
                g.rsplit_once('/').map_or(g.clone(), |x| x.0.to_string()),
            ] {
                let a = groups.entry(key).or_default();
                if *real {
                    a.real_n += 1;
                    a.real_rejected += usize::from(!v.matched_in_order);
                } else {
                    a.shuf_n += 1;
                    a.shuf_caught += usize::from(!v.matched_in_order);
                }
            }
        }
        let mut keys: Vec<_> = groups.keys().cloned().collect();
        keys.sort();
        let m: serde_json::Map<String, serde_json::Value> = keys
            .into_iter()
            .map(|k| {
                let a = &groups[&k];
                (
                    k,
                    serde_json::json!({
                        "right_text_reads": a.real_n,
                        "right_text_wrongly_rejected_pct": pct(a.real_rejected, a.real_n),
                        "shuffled_reads": a.shuf_n,
                        "shuffled_caught_pct": pct(a.shuf_caught, a.shuf_n),
                    }),
                )
            })
            .collect();
        out.insert(format!("min_ordered_share {t}"), m.into());
    }
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(out))?;
    if let Some(o) = arg(args, "--out") {
        std::fs::write(o, &text)?;
    }
    println!("{text}");
    Ok(())
}

// -------------------------------------------------------------------- features

/// Per word of each clip: the manifest truth and every feature the strict check
/// could use, one JSON line each. Whisper is replaced by the manifest text (the
/// case the check is for: Whisper wrote the word the speaker meant).
async fn features(args: &[String]) -> Result<()> {
    let cfg = Config::from_env()?;
    let src = ModelPhones::load(&cfg)?;
    let max: usize = arg(args, "--max").map_or(Ok(usize::MAX), |v| v.parse())?;
    let half = arg(args, "--half").unwrap_or_else(|| "all".into());
    let out = arg(args, "--out").context("--out features.jsonl")?;
    let mut rows = Vec::new();
    for key in ["--synth", "--so762"] {
        if let Some(path) = arg(args, key) {
            let mut r = read_rows(&path, &half)?;
            r.retain(|r| r.kind != "first_half");
            let mut rng = Rng(3);
            rng.shuffle(&mut r);
            r.truncate(max);
            rows.extend(r);
        }
    }
    let strict0 = StrictConfig::default();
    let mut lines = Vec::new();
    for (n, r) in rows.iter().enumerate() {
        let samples = load_samples(r)?;
        let keys: Vec<String> = r.words.iter().map(|w| normalise_word(&w.text)).collect();
        let Some(probes) = src.probe(&samples, &keys) else {
            continue;
        };
        let mut off = 0;
        for (wi, (w, p)) in r.words.iter().zip(&probes).enumerate() {
            let labels = &r.labels[off..off + w.phones.len()];
            off += w.phones.len();
            let truth = if labels
                .iter()
                .any(|l| l.kind.starts_with("sub") || l.kind == "del" || l.level == "wrong")
            {
                "wrong"
            } else if labels.iter().any(|l| l.kind.starts_with("ins")) {
                "ins"
            } else if labels.iter().any(|l| l.level == "accented") {
                "accented"
            } else {
                "native"
            };
            let c = clearspeak_freespeech::strict::check_probe(p, 1.0, &strict0);
            let (mut sub_full, mut sub_near, mut del, mut sub_post) = (0, 0, 0, 0.0f32);
            let mut subs_cost = 0.0f32;
            if let Some(c) = &c {
                for (_, ev) in &c.evidence {
                    match ev {
                        clearspeak_freespeech::strict::Evidence::Substituted {
                            cost,
                            posterior,
                            ..
                        } => {
                            if *cost >= 0.8 {
                                sub_full += 1;
                            } else {
                                sub_near += 1;
                            }
                            subs_cost += cost;
                            sub_post = sub_post.max(*posterior);
                        }
                        clearspeak_freespeech::strict::Evidence::Deleted => del += 1,
                        clearspeak_freespeech::strict::Evidence::InsertedAfter { .. } => {}
                    }
                }
            }
            lines.push(serde_json::json!({
                "clip": n, "word": wi, "source": if r.wav.starts_with("so762:") { "so762" } else { "synth" },
                "half": r.half, "rung": r.rung, "l1": r.l1, "truth": truth, "text": w.text,
                "n_phones": p.expected.len(), "n_free": p.free.len(),
                "lr": p.lr_per_frame, "distance": c.as_ref().map(|c| c.distance),
                "normalised": c.as_ref().map(|c| c.normalised),
                "sub_full": sub_full, "sub_near": sub_near, "deleted": del, "sub_cost": subs_cost,
                "sub_max_posterior": sub_post,
                "insertions": p.insertions.len(),
                "ins_max_posterior": p.insertions.iter().map(|i| i.posterior).fold(0.0f32, f32::max),
            }));
        }
        if n % 100 == 0 {
            eprintln!("features [{n}/{}]", rows.len());
        }
    }
    std::fs::write(
        out,
        lines
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("gate") => gate(&args).await,
        Some("order") => order(&args).await,
        Some("features") => features(&args).await,
        _ => bail!("usage: strict_eval gate|order ... (see the file header)"),
    }
}
