//! Accent-ladder scorecard (Phase 5A, PA-EVAL-1; plan `docs/phase5a-accuracy-plan.md` section 2).
//!
//! `scoring accuracy-eval --set <manifest|dir|a,b> --out scorecard.json` scores every clip of
//! the frozen manifests in `qa/accuracy/manifests/` through the real [`Scorer`] and writes
//! every gate metric of section 2, per half (`dev`, `test`, `all`), per source, per L1 and as a
//! confusion table. Manifests are built by `ml/accuracy/build_manifests.py` (see
//! `qa/accuracy/README.md`); audio stays out of git.
//!
//! How a phone prediction is read:
//!
//! * **raw**: what the scorer returned. A 5A scorer sets `level`; a pre-5A scorer is mapped
//!   `error = None` to native, `distortion` to accented ("close"), any other error to wrong.
//! * **shown**: what the learner sees. Pre-5A results follow `web/app/src/results/verdict.ts`
//!   `phoneVerdict`: below the UI confidence threshold (0.5) the phone is "unsure" (never a
//!   flag). Results with `level` set use that level directly (`Unjudged` is unsure), because the
//!   5A scorer recomputes confidence into `Unjudged`.
//!
//! Scoring goes through `expected` phones (no lexicon), as `mdd_eval` does, so the labels in
//! the manifest line up one to one with the scorer's phones.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clearspeak_domain::{PhoneError, PhoneLevel, UtteranceStatus};
use clearspeak_speech::audio;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::scorer::{ExpectedPhones, ScoreInput, Scorer};

/// The web app shows a verdict only at or above this confidence (`web/app/src/config.ts`).
pub const UI_CONFIDENCE_THRESHOLD: f32 = 0.5;

/// Phone level in a label or a prediction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lvl {
    /// Native-like.
    Native,
    /// The right phoneme, audibly accented.
    Accented,
    /// Not the intended phoneme.
    Wrong,
}

/// Ground truth for one target phone.
#[derive(Debug, Clone, Deserialize)]
pub struct Label {
    /// Level.
    pub level: Lvl,
    /// `native`, `so762`, `sub:X`, `del`, `ins_after:X`, `ins_before:X`.
    pub kind: String,
}

/// One word of the target text with its phones.
#[derive(Debug, Clone, Deserialize)]
pub struct WordRow {
    /// Word.
    pub text: String,
    /// ARPAbet phones.
    pub phones: Vec<String>,
}

/// One manifest line.
#[derive(Debug, Clone, Deserialize)]
pub struct ClipRow {
    /// Unique id.
    pub id: String,
    /// `so762`, `libri`, `synth` or `neg`.
    pub source: String,
    /// `dev` or `test` (frozen split by speaker or voice).
    pub half: String,
    /// Speaker (or voice) the split is by.
    pub speaker: String,
    /// L1 of the speaker or of the injected errors.
    #[serde(default)]
    pub l1: Option<String>,
    /// `native`, `mild`, `moderate`, `strong` or `negative`.
    pub rung: String,
    /// Share of eligible phones substituted (synthetic only).
    #[serde(default)]
    pub rate: Option<f64>,
    /// Clip kind (`read`, `native_tts`, `l1_substitution`, `wrong_sentence`, ...).
    pub kind: String,
    /// `matched`, `partial`, `off_target` or `no_speech`.
    pub expect: String,
    /// Target text.
    #[serde(default)]
    pub text: String,
    /// Target words and phones.
    pub words: Vec<WordRow>,
    /// Per target phone, in order; `None` for negatives.
    #[serde(default)]
    pub labels: Option<Vec<Label>>,
    /// `so762:<path>` or `data:<path>`.
    pub wav: String,
    /// sha256 of the wav.
    pub sha256: String,
}

impl ClipRow {
    fn n_phones(&self) -> usize {
        self.words.iter().map(|w| w.phones.len()).sum()
    }
}

/// Prediction for one phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pred {
    /// What the scorer returned.
    pub raw: Lvl,
    /// What the learner sees; `None` = unsure, no verdict.
    pub shown: Option<Lvl>,
}

/// Map a scored phone to [`Pred`].
pub fn predict(p: &clearspeak_domain::PhoneScore, threshold: f32) -> Pred {
    if let Some(level) = p.level {
        let l = match level {
            PhoneLevel::Native | PhoneLevel::Unjudged => Lvl::Native,
            PhoneLevel::Accented => Lvl::Accented,
            PhoneLevel::Wrong => Lvl::Wrong,
        };
        return Pred {
            raw: l,
            shown: (level != PhoneLevel::Unjudged).then_some(l),
        };
    }
    let raw = match p.error {
        None => Lvl::Native,
        Some(PhoneError::Distortion) => Lvl::Accented,
        Some(_) => Lvl::Wrong,
    };
    Pred {
        raw,
        shown: (p.confidence >= threshold).then_some(raw),
    }
}

/// Result of scoring one clip.
#[derive(Debug, Clone)]
pub struct ClipOut {
    /// One per scorer phone.
    pub preds: Vec<Pred>,
    /// Overall score.
    pub overall: u8,
    /// `utterance_check.status` if the scorer sets it.
    pub status: Option<UtteranceStatus>,
    /// Wall-clock scoring time.
    pub ms: f64,
}

/// A manifest line and what the scorer did with it.
pub type Scored = (ClipRow, std::result::Result<ClipOut, String>);

// ----------------------------------------------------------------- manifests

/// Directory holding the frozen manifests (`qa/accuracy/manifests`).
pub fn default_manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../qa/accuracy/manifests")
}

/// Read manifests from `spec`: a `.jsonl` file, a directory (every `*.jsonl`), or a comma list.
pub fn load_manifests(spec: &str) -> Result<Vec<ClipRow>> {
    let mut files = Vec::new();
    for part in spec.split(',').filter(|s| !s.is_empty()) {
        let p = Path::new(part);
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(p)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
                .collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(p.to_path_buf());
        }
    }
    let mut rows = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).with_context(|| format!("read {}", f.display()))?;
        for (i, line) in text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
        {
            rows.push(
                serde_json::from_str::<ClipRow>(line)
                    .with_context(|| format!("{}:{}", f.display(), i + 1))?,
            );
        }
    }
    Ok(rows)
}

/// Where `so762:` and `data:` wav paths resolve.
#[derive(Debug, Clone)]
pub struct AudioRoots {
    /// speechocean762 directory.
    pub so762: PathBuf,
    /// Generated audio (`~/clearspeak-data/accuracy`).
    pub data: PathBuf,
}

impl AudioRoots {
    /// From the environment: `SO762_DIR` or `$CLEARSPEAK_ML_DIR/data/speechocean762`;
    /// `CLEARSPEAK_ACCURACY_DIR` or `~/clearspeak-data/accuracy`.
    pub fn from_env() -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        let so762 = std::env::var("SO762_DIR")
            .map(PathBuf::from)
            .or_else(|_| {
                std::env::var("CLEARSPEAK_ML_DIR")
                    .map(|d| PathBuf::from(d).join("data/speechocean762"))
            })
            .unwrap_or_else(|_| {
                PathBuf::from(&home).join("languageapp-phase0-speech-ai/ml/data/speechocean762")
            });
        let data = std::env::var("CLEARSPEAK_ACCURACY_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(home).join("clearspeak-data/accuracy"));
        Self { so762, data }
    }

    /// Resolve a manifest `wav` field.
    pub fn resolve(&self, wav: &str) -> Result<PathBuf> {
        if let Some(r) = wav.strip_prefix("so762:") {
            Ok(self.so762.join(r))
        } else if let Some(r) = wav.strip_prefix("data:") {
            Ok(self.data.join(r))
        } else {
            bail!("unknown wav prefix in {wav:?}")
        }
    }
}

// -------------------------------------------------------------------- sha256

/// SHA-256 of `data`, lower-case hex (no crate: the workspace dependencies are frozen).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, b) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*b);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h;
        for i in 0..64 {
            let s1 = a[4].rotate_right(6) ^ a[4].rotate_right(11) ^ a[4].rotate_right(25);
            let ch = (a[4] & a[5]) ^ (!a[4] & a[6]);
            let t1 = a[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a[0].rotate_right(2) ^ a[0].rotate_right(13) ^ a[0].rotate_right(22);
            let maj = (a[0] & a[1]) ^ (a[0] & a[2]) ^ (a[1] & a[2]);
            let t2 = s0.wrapping_add(maj);
            a = [
                t1.wrapping_add(t2),
                a[0],
                a[1],
                a[2],
                a[3].wrapping_add(t1),
                a[4],
                a[5],
                a[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(a[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

// ------------------------------------------------------------------- running

/// Options of [`run`].
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// Audio roots.
    pub roots: AudioRoots,
    /// Check each wav against its manifest sha256 first.
    pub verify_audio: bool,
    /// UI confidence threshold for pre-5A results.
    pub confidence_threshold: f32,
    /// Keep only these halves (`dev`, `test`); empty = both.
    pub halves: Vec<String>,
    /// Score at most this many clips per `(source, kind)`, evenly spread (smoke runs).
    pub limit_per_kind: Option<usize>,
    /// Phase 5A strictness passed to the scorer (`None` = its default).
    pub strictness: Option<clearspeak_domain::Strictness>,
}

/// Score every clip. Clips that fail to decode or score are kept with their error.
pub fn run(scorer: &Scorer, rows: Vec<ClipRow>, opts: &RunOptions) -> Result<Vec<Scored>> {
    let mut rows: Vec<ClipRow> = rows
        .into_iter()
        .filter(|r| opts.halves.is_empty() || opts.halves.contains(&r.half))
        .collect();
    if let Some(n) = opts.limit_per_kind {
        let mut groups: BTreeMap<(String, String), Vec<ClipRow>> = BTreeMap::new();
        for r in rows {
            groups
                .entry((r.source.clone(), r.kind.clone()))
                .or_default()
                .push(r);
        }
        rows = groups
            .into_values()
            .flat_map(|g| {
                let step = (g.len() / n.max(1)).max(1);
                g.into_iter().step_by(step).take(n).collect::<Vec<_>>()
            })
            .collect();
    }
    let mut out = Vec::with_capacity(rows.len());
    let total = rows.len();
    for (i, row) in rows.into_iter().enumerate() {
        if i % 200 == 0 {
            tracing::info!("accuracy-eval {i}/{total}");
        }
        let res = score_clip(scorer, &row, opts).map_err(|e| format!("{e:#}"));
        out.push((row, res));
    }
    Ok(out)
}

fn score_clip(scorer: &Scorer, row: &ClipRow, opts: &RunOptions) -> Result<ClipOut> {
    let path = opts.roots.resolve(&row.wav)?;
    let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    if opts.verify_audio {
        let got = sha256_hex(&bytes);
        anyhow::ensure!(
            got == row.sha256,
            "{}: audio sha256 changed ({got} != {})",
            row.id,
            row.sha256
        );
    }
    let samples =
        audio::decode_wav(&bytes).with_context(|| format!("decode {}", path.display()))?;
    let input = ScoreInput {
        attempt_id: Default::default(),
        samples,
        text: String::new(),
        expected: row
            .words
            .iter()
            .map(|w| ExpectedPhones {
                text: w.text.clone(),
                phones: w.phones.clone(),
            })
            .collect(),
        l1: row.l1.clone().filter(|l| l != "en"),
        strictness: opts.strictness,
        ..Default::default()
    };
    let t = Instant::now();
    let (result, _) = scorer
        .score_timed(&input)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    // `ACCURACY_DUMP=<file.jsonl>`: one line per clip (manifest row + full
    // result), for fitting the score mapping offline.
    if let Ok(dump) = std::env::var("ACCURACY_DUMP") {
        use std::io::Write as _;
        let line = json!({
            "id": row.id, "source": row.source, "half": row.half, "rung": row.rung,
            "kind": row.kind, "rate": row.rate, "speaker": row.speaker, "l1": row.l1,
            "expect": row.expect, "result": result,
        });
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&dump)
            .with_context(|| format!("open {dump}"))?;
        writeln!(f, "{line}")?;
    }
    Ok(ClipOut {
        preds: result
            .words
            .iter()
            .flat_map(|w| &w.phones)
            // Inserted phones (PA-SCORE-1) have no label; they are not target phones.
            .filter(|p| p.error != Some(clearspeak_domain::PhoneError::Insertion))
            .map(|p| predict(p, opts.confidence_threshold))
            .collect(),
        overall: result.overall_0_100,
        status: result.utterance_check.as_ref().map(|u| u.status),
        ms,
    })
}

// ------------------------------------------------------------------- metrics

fn out_of(s: &Scored) -> Option<&ClipOut> {
    s.1.as_ref().ok()
}

fn ratio(num: usize, den: usize) -> Option<f64> {
    (den > 0).then(|| num as f64 / den as f64)
}

fn r3(x: Option<f64>) -> Value {
    x.map_or(Value::Null, |v| json!((v * 1000.0).round() / 1000.0))
}

/// Median (linear-free: lower middle for even counts averaged).
pub fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

/// Nearest-rank percentile of an unsorted slice.
pub fn percentile(v: &mut [f64], p: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[((p / 100.0) * (v.len() - 1) as f64).round() as usize])
}

/// One labelled phone with its prediction.
struct PhoneObs<'a> {
    row: &'a ClipRow,
    label: &'a Label,
    pred: Pred,
}

fn observations<'a>(scored: &[&'a Scored]) -> (Vec<PhoneObs<'a>>, usize) {
    let (mut obs, mut mismatch) = (Vec::new(), 0);
    for (row, res) in scored.iter().copied() {
        let (Some(labels), Ok(out)) = (&row.labels, res) else {
            continue;
        };
        if labels.len() != out.preds.len() || labels.len() != row.n_phones() {
            mismatch += 1;
            continue;
        }
        for (label, pred) in labels.iter().zip(&out.preds) {
            obs.push(PhoneObs {
                row,
                label,
                pred: *pred,
            });
        }
    }
    (obs, mismatch)
}

/// Recall and precision of "predicted as `flag`" against "labelled as `pos`".
fn detect(obs: &[&PhoneObs], pos: fn(Lvl) -> bool, flag: fn(Lvl) -> bool, shown: bool) -> Value {
    let (mut tp, mut fp, mut fn_) = (0, 0, 0);
    for o in obs {
        let p = if shown {
            o.pred.shown
        } else {
            Some(o.pred.raw)
        };
        let flagged = p.is_some_and(flag);
        match (flagged, pos(o.label.level)) {
            (true, true) => tp += 1,
            (true, false) => fp += 1,
            (false, true) => fn_ += 1,
            _ => {}
        }
    }
    json!({
        "labelled_positive": tp + fn_, "flagged": tp + fp, "tp": tp, "fp": fp, "fn": fn_,
        "recall": r3(ratio(tp, tp + fn_)), "precision": r3(ratio(tp, tp + fp)),
    })
}

fn non_native(l: Lvl) -> bool {
    l != Lvl::Native
}
fn is_wrong(l: Lvl) -> bool {
    l == Lvl::Wrong
}

fn shown_rate(obs: &[&PhoneObs], flag: fn(Lvl) -> bool, shown: bool) -> Value {
    let n = obs.len();
    let k = obs
        .iter()
        .filter(|o| {
            (if shown {
                o.pred.shown
            } else {
                Some(o.pred.raw)
            })
            .is_some_and(flag)
        })
        .count();
    json!({"phones": n, "flagged": k, "rate": r3(ratio(k, n))})
}

fn detection_block(obs: &[&PhoneObs]) -> Value {
    json!({
        "non_native": {"shown": detect(obs, non_native, non_native, true), "raw": detect(obs, non_native, non_native, false)},
        "wrong": {"shown": detect(obs, is_wrong, is_wrong, true), "raw": detect(obs, is_wrong, is_wrong, false)},
    })
}

fn confusion(obs: &[&PhoneObs]) -> Value {
    let names = ["native", "accented", "wrong"];
    let mut m = BTreeMap::new();
    for o in obs {
        let l = names[o.label.level as usize];
        let s = o.pred.shown.map_or("unsure", |s| names[s as usize]);
        *m.entry((l, s)).or_insert(0usize) += 1;
    }
    let mut out = serde_json::Map::new();
    for l in names {
        let mut row = serde_json::Map::new();
        for s in ["native", "accented", "wrong", "unsure"] {
            row.insert(s.into(), json!(m.get(&(l, s)).copied().unwrap_or(0)));
        }
        out.insert(l.into(), Value::Object(row));
    }
    Value::Object(out)
}

fn is_native_source(r: &ClipRow) -> bool {
    r.source == "libri" || r.kind == "native_tts"
}

fn in_pool(r: &ClipRow) -> bool {
    r.source == "so762" || r.kind == "l1_substitution"
}

fn gate(id: &str, what: &str, value: Value, rule: &str, pass: Option<bool>, note: &str) -> Value {
    json!({"id": id, "metric": what, "value": value, "gate": rule,
           "status": if pass.is_some() { "measured" } else { "todo" },
           "pass": pass, "note": note})
}

fn le(v: Option<f64>, t: f64) -> Option<bool> {
    v.map(|v| v <= t)
}
fn ge(v: Option<f64>, t: f64) -> Option<bool> {
    v.map(|v| v >= t)
}
fn both(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a && b),
        _ => None,
    }
}
/// Recall and precision gate; a precision that is undefined (nothing flagged) fails.
fn pr_gate(recall: Option<f64>, precision: Option<f64>, rt: f64, pt: f64) -> Option<bool> {
    recall.map(|r| r >= rt && precision.is_some_and(|p| p >= pt))
}
fn f(v: &Value, path: &[&str]) -> Option<f64> {
    let mut v = v;
    for p in path {
        v = v.get(*p)?;
    }
    v.as_f64()
}

/// Every section-2 metric over `scored` (one half, or all).
pub fn compute(scored: &[&Scored]) -> Value {
    let (obs, label_mismatch) = observations(scored);
    let ok: Vec<&&Scored> = scored.iter().filter(|s| s.1.is_ok()).collect();
    let errors: Vec<&&Scored> = scored.iter().filter(|s| s.1.is_err()).collect();

    // --- detection on the labelled pool (so762 + synthetic L1 substitutions)
    let pool: Vec<&PhoneObs> = obs.iter().filter(|o| in_pool(o.row)).collect();
    let mut by_source = serde_json::Map::new();
    for src in ["so762", "synth"] {
        let v: Vec<&PhoneObs> = pool
            .iter()
            .copied()
            .filter(|o| o.row.source == src)
            .collect();
        by_source.insert(src.into(), detection_block(&v));
    }
    let detection = detection_block(&pool);

    // --- native false flags
    let native: Vec<&PhoneObs> = obs.iter().filter(|o| is_native_source(o.row)).collect();
    let mut native_by = serde_json::Map::new();
    for (name, pred) in [
        (
            "libri",
            (|r: &ClipRow| r.source == "libri") as fn(&ClipRow) -> bool,
        ),
        ("native_tts", |r: &ClipRow| r.kind == "native_tts"),
    ] {
        let v: Vec<&PhoneObs> = native.iter().copied().filter(|o| pred(o.row)).collect();
        native_by.insert(
            name.into(),
            json!({"wrong_shown": shown_rate(&v, is_wrong, true), "accented_shown": shown_rate(&v, |l| l == Lvl::Accented, true)}),
        );
    }
    let native_false = json!({
        "wrong_shown": shown_rate(&native, is_wrong, true),
        "accented_shown": shown_rate(&native, |l| l == Lvl::Accented, true),
        "wrong_raw": shown_rate(&native, is_wrong, false),
        "accented_raw": shown_rate(&native, |l| l == Lvl::Accented, false),
        "unsure_share": {"phones": native.len(), "unsure": native.iter().filter(|o| o.pred.shown.is_none()).count()},
        "by_source": native_by,
    });

    // --- insertion host phones (inserted vowel next to a correct phone)
    let ins: Vec<&PhoneObs> = obs
        .iter()
        .filter(|o| o.label.kind.starts_with("ins_"))
        .collect();
    let insertion = json!({
        "host_phones": ins.len(),
        "flagged_shown": shown_rate(&ins, non_native, true),
        "flagged_raw": shown_rate(&ins, non_native, false),
        "note": "host phone = the phone next to the inserted vowel; today's scorer cannot report insertions, so this counts any flag on the host",
    });

    // --- off-target
    let neg: Vec<&&Scored> = scored.iter().filter(|s| s.0.expect != "matched").collect();
    let caught = |s: &Scored| {
        out_of(s).is_some_and(|o| o.status.is_some_and(|st| st != UtteranceStatus::Matched))
    };
    let mut neg_kinds: BTreeMap<String, Vec<&Scored>> = BTreeMap::new();
    for s in &neg {
        neg_kinds.entry(s.0.kind.clone()).or_default().push(s);
    }
    let mut neg_by = serde_json::Map::new();
    for (k, v) in &neg_kinds {
        let mut overall: Vec<f64> = v
            .iter()
            .filter_map(|s| out_of(s))
            .map(|o| f64::from(o.overall))
            .collect();
        let n_ok = overall.len();
        let hi50 = overall.iter().filter(|x| **x >= 50.0).count();
        let hi70 = overall.iter().filter(|x| **x >= 70.0).count();
        neg_by.insert(
            k.clone(),
            json!({
                "clips": v.len(), "scored": n_ok, "scorer_errors": v.len() - n_ok,
                "caught": v.iter().filter(|s| caught(s)).count(),
                "overall_median": r3(median(&mut overall)),
                "share_overall_ge_50": r3(ratio(hi50, n_ok)), "share_overall_ge_70": r3(ratio(hi70, n_ok)),
            }),
        );
    }
    let n_caught = neg.iter().filter(|s| caught(s)).count();
    let n_err = neg.iter().filter(|s| s.1.is_err()).count();
    let off_target = json!({
        "clips": neg.len(), "caught": n_caught, "catch_rate": r3(ratio(n_caught, neg.len())),
        "scorer_errors": n_err,
        "catch_rate_if_scorer_error_counts_as_caught": r3(ratio(n_caught + n_err, neg.len())),
        "definition": "caught = utterance_check is set and not matched (scorer errors are not counted as caught)",
        "by_kind": neg_by,
    });

    // --- overall-score separation by rung
    let read: Vec<&&Scored> = ok
        .iter()
        .copied()
        .filter(|s| s.0.rung != "negative")
        .collect();
    let mut rungs = serde_json::Map::new();
    let mut strong_max = None::<f64>;
    let mut strong_gt70 = 0usize;
    let mut strong_n = 0usize;
    let mut medians: BTreeMap<String, Option<f64>> = BTreeMap::new();
    for rung in ["native", "mild", "moderate", "strong"] {
        let in_rung: Vec<&&&Scored> = read.iter().filter(|s| s.0.rung == rung).collect();
        let mut all: Vec<f64> = in_rung
            .iter()
            .filter_map(|s| out_of(s))
            .map(|o| f64::from(o.overall))
            .collect();
        let mut per_src = serde_json::Map::new();
        for src in ["so762", "libri", "synth"] {
            let mut v: Vec<f64> = in_rung
                .iter()
                .filter(|s| s.0.source == src)
                .filter_map(|s| out_of(s))
                .map(|o| f64::from(o.overall))
                .collect();
            if !v.is_empty() {
                per_src.insert(
                    src.into(),
                    json!({"clips": v.len(), "median": r3(median(&mut v))}),
                );
            }
        }
        if rung == "strong" {
            strong_n = all.len();
            strong_max = all
                .iter()
                .copied()
                .fold(None, |a, x| Some(a.map_or(x, |a: f64| a.max(x))));
            strong_gt70 = all.iter().filter(|x| **x > 70.0).count();
        }
        let med = median(&mut all);
        medians.insert(rung.into(), med);
        rungs.insert(
            rung.into(),
            json!({"clips": all.len(), "median": r3(med), "by_source": per_src}),
        );
    }
    let separation = json!({
        "by_rung": rungs, "strong_max": r3(strong_max),
        "strong_above_70": {"clips": strong_gt70, "of": strong_n},
        "rung_definition": "native = LibriSpeech + native TTS; mild = so762 top-quartile speakers + synthetic 10%; moderate = so762 middle quartiles; strong = so762 bottom-quartile speakers + synthetic 30% and 60%",
    });

    // --- not too strict
    let native_clips: Vec<&&&Scored> = read.iter().filter(|s| is_native_source(&s.0)).collect();
    let native_lt80 = native_clips
        .iter()
        .filter(|s| out_of(s).is_some_and(|o| o.overall < 80))
        .count();
    let mild_obs: Vec<&PhoneObs> = obs
        .iter()
        .filter(|o| o.row.rung == "mild" && o.label.level != Lvl::Wrong)
        .collect();
    let mild_wrong = shown_rate(&mild_obs, is_wrong, true);
    let strong_matched: Vec<&&&Scored> = read
        .iter()
        .filter(|s| s.0.rung == "strong" && s.0.expect == "matched")
        .collect();
    let strong_rej = strong_matched.iter().filter(|s| caught(s)).count();
    let native_rej = native_clips.iter().filter(|s| caught(s)).count();
    let guards = json!({
        "native_clips_below_80": {"clips": native_clips.len(), "below": native_lt80, "rate": r3(ratio(native_lt80, native_clips.len()))},
        "mild_phones_wrong_on_native_or_accented": mild_wrong,
        "strong_right_sentence_rejected": {"clips": strong_matched.len(), "rejected": strong_rej, "rate": r3(ratio(strong_rej, strong_matched.len()))},
        "native_right_sentence_rejected": {"clips": native_clips.len(), "rejected": native_rej, "rate": r3(ratio(native_rej, native_clips.len()))},
    });

    // --- per L1 (non-native recall, shown)
    let pooled_recall = f(&detection, &["non_native", "shown", "recall"]);
    let mut l1s: BTreeMap<String, Vec<&PhoneObs>> = BTreeMap::new();
    for o in &pool {
        if let Some(l) = &o.row.l1 {
            l1s.entry(l.clone()).or_default().push(o);
        }
    }
    let mut per_l1 = serde_json::Map::new();
    let mut worst_gap = None::<f64>;
    for (l, v) in &l1s {
        let d = detection_block(v);
        let rec = f(&d, &["non_native", "shown", "recall"]);
        let gap = pooled_recall.zip(rec).map(|(p, r)| p - r);
        worst_gap = match (worst_gap, gap) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let mut obj = d.as_object().cloned().unwrap_or_default();
        obj.insert("recall_gap_below_pooled".into(), r3(gap));
        per_l1.insert(l.clone(), Value::Object(obj));
    }

    // --- latency
    let mut ms: Vec<f64> = ok.iter().filter_map(|s| out_of(s)).map(|o| o.ms).collect();
    let latency = json!({"clips": ms.len(), "p50_ms": r3(percentile(&mut ms, 50.0)), "p95_ms": r3(percentile(&mut ms, 95.0)),
                         "note": "wall clock of score_timed on this machine, 4 ONNX threads, one clip at a time"});

    // --- gates (section 2)
    let nn_r = f(&detection, &["non_native", "shown", "recall"]);
    let nn_p = f(&detection, &["non_native", "shown", "precision"]);
    let w_r = f(&detection, &["wrong", "shown", "recall"]);
    let w_p = f(&detection, &["wrong", "shown", "precision"]);
    let nf_w = f(&native_false, &["wrong_shown", "rate"]);
    let nf_a = f(&native_false, &["accented_shown", "rate"]);
    let sep_pass = {
        let n = medians.get("native").copied().flatten().map(|m| m >= 85.0);
        let m = medians
            .get("mild")
            .copied()
            .flatten()
            .map(|m| (60.0..=80.0).contains(&m));
        let s = medians.get("strong").copied().flatten().map(|m| m <= 50.0);
        let mx = strong_max.map(|m| m <= 70.0);
        [n, m, s, mx]
            .into_iter()
            .try_fold(true, |a, b| b.map(|b| a && b))
    };
    let gates = vec![
        gate(
            "live_stack_parity",
            "startup self-test passes",
            Value::Null,
            "service refuses to start on mismatch",
            None,
            "TODO: PA-ML-1 (phase5a/parity) adds the self-test; not present on main",
        ),
        gate(
            "non_native",
            "recall / precision of non-native phones (shown)",
            json!({"recall": r3(nn_r), "precision": r3(nn_p)}),
            "recall >= 0.75 and precision >= 0.70",
            pr_gate(nn_r, nn_p, 0.75, 0.70),
            "pool = so762 + synthetic L1 substitutions; L2-ARCTIC labels are TODO (download not approved)",
        ),
        gate(
            "wrong",
            "recall / precision of wrong phones, after the UI filter",
            json!({"recall": r3(w_r), "precision": r3(w_p)}),
            "recall >= 0.80 and precision >= 0.65",
            pr_gate(w_r, w_p, 0.80, 0.65),
            "shown = confidence >= 0.5 on pre-5A results",
        ),
        gate(
            "native_false_flags",
            "native phones flagged wrong / accented (shown)",
            json!({"wrong": r3(nf_w), "accented": r3(nf_a)}),
            "wrong <= 0.03 and accented <= 0.08",
            both(le(nf_w, 0.03), le(nf_a, 0.08)),
            "LibriSpeech test-clean + native TTS voices",
        ),
        gate(
            "off_target_catch",
            "negatives caught as off_target / partial / no_speech",
            json!(f(&off_target, &["catch_rate"])),
            ">= 0.97",
            ge(f(&off_target, &["catch_rate"]), 0.97),
            "main has no utterance_check, so nothing counts as caught; see scores in by_kind",
        ),
        gate(
            "score_separation",
            "median overall per rung; strong max",
            json!({"native": r3(medians["native"]), "mild": r3(medians["mild"]), "strong": r3(medians["strong"]), "strong_max": r3(strong_max)}),
            "native >= 85, mild 60-80, strong <= 50, no strong clip above 70",
            sep_pass,
            "",
        ),
        gate(
            "free_speech",
            "deliberately mispronounced words the scorer marks good",
            Value::Null,
            "<= 0.15",
            None,
            "TODO: needs free-speech reads of the synthetic set and the free-speech pipeline (PA-ML-6); Whisper is not in the default build",
        ),
        gate(
            "guard_native_below_80",
            "native clips scored below 80",
            json!(f(&guards, &["native_clips_below_80", "rate"])),
            "<= 0.02",
            le(f(&guards, &["native_clips_below_80", "rate"]), 0.02),
            "",
        ),
        gate(
            "guard_mild_wrong",
            "mild-accent phones labelled native/accented called wrong",
            json!(f(&mild_wrong, &["rate"])),
            "<= 0.05",
            le(f(&mild_wrong, &["rate"]), 0.05),
            "mild = so762 top-quartile speakers + synthetic 10%",
        ),
        gate(
            "guard_strong_rejected",
            "strong-accent reads of the right sentence rejected as off-target",
            json!(f(&guards, &["strong_right_sentence_rejected", "rate"])),
            "<= 0.02",
            le(
                f(&guards, &["strong_right_sentence_rejected", "rate"]),
                0.02,
            ),
            "0 on main only because main never rejects",
        ),
        gate(
            "per_l1",
            "largest non-native recall gap of any L1 below the pooled recall",
            json!(r3(worst_gap)),
            "<= 0.10",
            le(worst_gap, 0.10),
            "L1s with data: zh (so762 + synthetic), hi, ja, ko, vi, yue (synthetic only); L2-ARCTIC (hi, ko, vi, zh, ar) is TODO",
        ),
        gate(
            "latency",
            "p95 score time per clip",
            json!(f(&latency, &["p95_ms"])),
            "<= 600 ms",
            le(f(&latency, &["p95_ms"]), 600.0),
            "clips are longer than a typical drill item (LibriSpeech up to 10 s)",
        ),
    ];

    json!({
        "clips": scored.len(), "scored": ok.len(), "scorer_errors": errors.len(), "label_length_mismatch": label_mismatch,
        "phones_labelled": obs.len(),
        "detection": detection, "detection_by_source": Value::Object(by_source),
        "native_false_flags": native_false, "insertion": insertion,
        "off_target": off_target, "separation": separation, "guards": guards,
        "per_l1": Value::Object(per_l1), "latency": latency,
        "confusion_shown": {"all": confusion(&obs.iter().collect::<Vec<_>>()), "pool": confusion(&pool)},
        "gates": gates,
    })
}

/// Full scorecard: metrics for `dev`, `test` and `all`.
pub fn scorecard(scored: &[Scored], meta: Value) -> Value {
    let all: Vec<&Scored> = scored.iter().collect();
    let half = |h: &str| -> Vec<&Scored> { scored.iter().filter(|s| s.0.half == h).collect() };
    let errors: Vec<Value> = scored
        .iter()
        .filter_map(|(r, o)| {
            o.as_ref()
                .err()
                .map(|e| json!({"id": r.id, "kind": r.kind, "error": e}))
        })
        .take(50)
        .collect();
    let mut m = meta;
    m["halves"] = json!({
        "dev": compute(&half("dev")),
        "test": compute(&half("test")),
        "all": compute(&all),
    });
    m["first_scorer_errors"] = Value::Array(errors);
    m["todo"] = json!([
        {"item": "L2-ARCTIC (hi, ko, vi, zh, ar) annotated utterances", "why": "download (about 9 GB, CC BY-NC) not approved yet (D-A.3); see qa/accuracy/manifests/l2arctic.stub.json"},
        {"item": "free-speech row", "why": "needs the free-speech pipeline and a mispronounced-word set (PA-ML-6)"},
        {"item": "per-strictness runs", "why": "main has no strictness field in ScoreInput; the flag is recorded and ignored"},
        {"item": "live stack parity", "why": "startup self-test belongs to PA-ML-1"},
    ]);
    m
}

// ----------------------------------------------------------------------- CLI

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// `scoring accuracy-eval --set <manifest|dir|a,b> --out scorecard.json [--half dev|test|all]
/// [--strictness intelligible|clear|near_native] [--limit-per-kind N] [--no-verify]
/// [--so762 DIR] [--audio-dir DIR] [--conf-threshold 0.5]`
pub fn cli(args: &[String]) -> Result<()> {
    use crate::config::Config;
    let set = flag(args, "--set")
        .map(str::to_owned)
        .unwrap_or_else(|| default_manifest_dir().display().to_string());
    let mut roots = AudioRoots::from_env();
    if let Some(d) = flag(args, "--so762") {
        roots.so762 = d.into();
    }
    if let Some(d) = flag(args, "--audio-dir") {
        roots.data = d.into();
    }
    let opts = RunOptions {
        roots,
        verify_audio: !args.iter().any(|a| a == "--no-verify"),
        confidence_threshold: flag(args, "--conf-threshold")
            .map(str::parse)
            .transpose()?
            .unwrap_or(UI_CONFIDENCE_THRESHOLD),
        halves: match flag(args, "--half") {
            None | Some("all") => Vec::new(),
            Some(h) => vec![h.to_owned()],
        },
        limit_per_kind: flag(args, "--limit-per-kind").map(str::parse).transpose()?,
        strictness: flag(args, "--strictness").and_then(crate::strict::parse_strictness),
    };
    let rows = load_manifests(&set)?;
    let mut manifests = Vec::new();
    for p in set.split(',') {
        let path = Path::new(p);
        let files: Vec<PathBuf> = if path.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(path)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
                .collect();
            v.sort();
            v
        } else {
            vec![path.to_path_buf()]
        };
        for f in files {
            manifests.push(json!({"file": f.file_name().map(|n| n.to_string_lossy().into_owned()), "sha256": sha256_hex(&std::fs::read(&f)?)}));
        }
    }
    let scorer = Config::from_env()?.build_scorer()?;
    let started = Instant::now();
    let scored = run(&scorer, rows, &opts)?;
    let strictness = flag(args, "--strictness");
    let meta = json!({
        "schema": "accuracy-scorecard/1",
        "model_version": scorer.model_version(),
        "classifier_version": scorer.classifier().version(),
        "manifests": manifests,
        "strictness": {"requested": strictness, "applied": opts.strictness.is_some(), "note": "applied via ScoreInput.strictness; unset = the scorer default (clear)"},
        "ui_confidence_threshold": opts.confidence_threshold,
        "limit_per_kind": opts.limit_per_kind,
        "wall_seconds": started.elapsed().as_secs(),
    });
    let card = scorecard(&scored, meta);
    let text = serde_json::to_string_pretty(&card)?;
    match flag(args, "--out") {
        Some(path) => std::fs::write(path, &text).with_context(|| format!("write {path}"))?,
        None => println!("{text}"),
    }
    for g in card["halves"]["all"]["gates"]
        .as_array()
        .into_iter()
        .flatten()
    {
        eprintln!(
            "{:<24} {:<8} {}",
            g["id"].as_str().unwrap_or(""),
            g["pass"],
            g["value"]
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let long = vec![b'a'; 1000];
        assert_eq!(
            sha256_hex(&long),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    /// The frozen manifests must not change: if you need a new set, add a new version, do not edit.
    #[test]
    fn frozen_manifests_are_unchanged() {
        let dir = default_manifest_dir();
        let frozen = std::fs::read_to_string(dir.join("FROZEN.sha256")).expect("FROZEN.sha256");
        let mut n = 0;
        for line in frozen.lines().filter(|l| !l.trim().is_empty()) {
            let (hash, name) = line.split_once("  ").expect("`<sha256>  <file>` lines");
            let got = sha256_hex(
                &std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}")),
            );
            assert_eq!(got, hash, "frozen manifest {name} changed");
            n += 1;
        }
        assert!(
            n >= 4,
            "expected so762, libri, synth and negatives to be frozen, got {n}"
        );
        // And nothing unfrozen sits beside them.
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "jsonl") {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                assert!(
                    frozen.contains(&format!("  {name}")),
                    "{name} is not in FROZEN.sha256"
                );
            }
        }
    }

    #[test]
    fn manifests_are_consistent() {
        let rows = load_manifests(default_manifest_dir().to_str().unwrap()).unwrap();
        assert!(rows.len() > 1000);
        let mut ids = std::collections::HashSet::new();
        let mut half_of: BTreeMap<(String, String), String> = BTreeMap::new();
        for r in &rows {
            assert!(ids.insert(r.id.clone()), "duplicate id {}", r.id);
            assert!(r.half == "dev" || r.half == "test", "{}", r.id);
            assert_eq!(r.sha256.len(), 64, "{}", r.id);
            if let Some(l) = &r.labels {
                assert_eq!(l.len(), r.n_phones(), "{}: labels vs phones", r.id);
            } else {
                assert_eq!(r.rung, "negative", "{}", r.id);
                assert_ne!(r.expect, "matched", "{}", r.id);
            }
            // a speaker (or voice) is never in both halves of a source
            let prev = half_of
                .entry((r.source.clone(), r.speaker.clone()))
                .or_insert_with(|| r.half.clone());
            assert_eq!(
                *prev, r.half,
                "{} {} sits in both halves",
                r.source, r.speaker
            );
        }
        for src in ["so762", "libri", "synth", "neg"] {
            for h in ["dev", "test"] {
                assert!(
                    rows.iter().any(|r| r.source == src && r.half == h),
                    "{src} has no {h} clips"
                );
            }
        }
    }

    /// The manifest labels of so762 clips agree with the reference loader (`so762::load`).
    #[test]
    fn so762_manifest_matches_loader() {
        let roots = AudioRoots::from_env();
        if !roots.so762.join("resource/scores.json").exists() {
            eprintln!("speechocean762 not present, skipping");
            return;
        }
        let rows: Vec<ClipRow> =
            load_manifests(default_manifest_dir().join("so762.jsonl").to_str().unwrap()).unwrap();
        let utts = crate::so762::load(&roots.so762, "test", usize::MAX).unwrap();
        let by_id: BTreeMap<_, _> = utts
            .iter()
            .map(|u| (format!("so762-{}", u.id), u))
            .collect();
        for r in rows.iter().take(300) {
            let u = by_id[&r.id];
            let phones: Vec<&String> = u.words.iter().flat_map(|w| &w.phones).collect();
            let mine: Vec<&String> = r.words.iter().flat_map(|w| &w.phones).collect();
            assert_eq!(phones, mine, "{}", r.id);
            for (l, a) in r.labels.as_ref().unwrap().iter().zip(&u.phone_accuracy) {
                let want = if *a >= 1.5 {
                    Lvl::Native
                } else if *a >= 0.5 {
                    Lvl::Accented
                } else {
                    Lvl::Wrong
                };
                assert_eq!(l.level, want, "{}", r.id);
            }
        }
    }

    fn clip(
        id: &str,
        source: &str,
        kind: &str,
        rung: &str,
        expect: &str,
        labels: Option<Vec<Lvl>>,
    ) -> ClipRow {
        let n = labels.as_ref().map_or(2, Vec::len);
        ClipRow {
            id: id.into(),
            source: source.into(),
            half: "dev".into(),
            speaker: "s".into(),
            l1: Some("zh".into()),
            rung: rung.into(),
            rate: None,
            kind: kind.into(),
            expect: expect.into(),
            text: String::new(),
            words: vec![WordRow {
                text: "w".into(),
                phones: vec!["K".into(); n],
            }],
            labels: labels.map(|v| {
                v.into_iter()
                    .map(|level| Label {
                        level,
                        kind: "x".into(),
                    })
                    .collect()
            }),
            wav: "data:x".into(),
            sha256: "0".repeat(64),
        }
    }

    fn out(
        preds: Vec<(Lvl, Option<Lvl>)>,
        overall: u8,
        status: Option<UtteranceStatus>,
    ) -> ClipOut {
        ClipOut {
            preds: preds
                .into_iter()
                .map(|(raw, shown)| Pred { raw, shown })
                .collect(),
            overall,
            status,
            ms: 100.0,
        }
    }

    #[test]
    fn metrics_on_hand_made_clips() {
        use Lvl::*;
        let scored: Vec<Scored> = vec![
            // so762: label [native, accented, wrong, wrong]; pred flags accented (shown) and one wrong hidden (unsure)
            (
                clip(
                    "a",
                    "so762",
                    "read",
                    "strong",
                    "matched",
                    Some(vec![Native, Accented, Wrong, Wrong]),
                ),
                Ok(out(
                    vec![
                        (Native, Some(Native)),
                        (Accented, Some(Accented)),
                        (Wrong, Some(Wrong)),
                        (Wrong, None),
                    ],
                    40,
                    None,
                )),
            ),
            // native TTS with one false accented flag
            (
                clip(
                    "b",
                    "synth",
                    "native_tts",
                    "native",
                    "matched",
                    Some(vec![Native, Native]),
                ),
                Ok(out(
                    vec![(Native, Some(Native)), (Accented, Some(Accented))],
                    90,
                    None,
                )),
            ),
            // negative caught, and one not caught
            (
                clip("c", "neg", "gibberish", "negative", "off_target", None),
                Ok(out(vec![], 0, Some(UtteranceStatus::OffTarget))),
            ),
            (
                clip("d", "neg", "gibberish", "negative", "off_target", None),
                Ok(out(vec![], 70, None)),
            ),
            (
                clip("e", "neg", "silence", "negative", "no_speech", None),
                Err("too short".into()),
            ),
        ];
        let refs: Vec<&Scored> = scored.iter().collect();
        let m = compute(&refs);
        // non-native: 3 labelled (1 accented, 2 wrong), shown flags: accented tp, wrong tp, 1 hidden -> recall 2/3, precision 1
        assert_eq!(
            f(&m, &["detection", "non_native", "shown", "recall"]),
            Some(0.667)
        );
        assert_eq!(
            f(&m, &["detection", "non_native", "raw", "recall"]),
            Some(1.0)
        );
        assert_eq!(f(&m, &["detection", "wrong", "shown", "recall"]), Some(0.5));
        assert_eq!(
            f(&m, &["native_false_flags", "accented_shown", "rate"]),
            Some(0.5)
        );
        assert_eq!(f(&m, &["off_target", "catch_rate"]), Some(0.333));
        assert_eq!(f(&m, &["off_target", "scorer_errors"]), Some(1.0));
        assert_eq!(
            f(&m, &["separation", "by_rung", "native", "median"]),
            Some(90.0)
        );
        assert_eq!(
            f(&m, &["guards", "native_clips_below_80", "rate"]),
            Some(0.0)
        );
        assert_eq!(m["gates"].as_array().unwrap().len(), 12);
    }

    #[test]
    fn predict_follows_the_ui_filter() {
        use clearspeak_domain::{PhoneScore, Phoneme};
        let mk = |error, confidence, level| PhoneScore {
            expected: Phoneme::K,
            recognized: None,
            start_ms: 0,
            end_ms: 1,
            gop: 0.0,
            score_0_100: 50,
            error,
            confidence,
            level,
            p_accented: None,
            p_wrong: None,
        };
        let p = predict(&mk(Some(PhoneError::Substitution), 0.4, None), 0.5);
        assert_eq!((p.raw, p.shown), (Lvl::Wrong, None));
        let p = predict(&mk(Some(PhoneError::Distortion), 0.9, None), 0.5);
        assert_eq!((p.raw, p.shown), (Lvl::Accented, Some(Lvl::Accented)));
        let p = predict(&mk(None, 0.9, Some(PhoneLevel::Unjudged)), 0.5);
        assert_eq!((p.raw, p.shown), (Lvl::Native, None));
        let _ = repo();
    }
}
