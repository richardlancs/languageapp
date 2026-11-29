# Free phone recognition and insertion detection (PA-ML-3)

Module: `crates/speech/src/recognise.rs`. Evaluation: `crates/speech/tests/recognise_eval.rs`
(ignored test, see "Reproducing"). Model A int8 (`A.int8.onnx`, the served model), Apple M5 Max, release build.

## What it does

- `greedy(&Emission, &PhoneVocab) -> FreeDecode`: per-frame argmax over blank and the 41 phone tokens
  (the 39 phones in the `tokens.rs` mapping; AH and ER keep both of their tokens).
- `recognise(&Emission, &PhoneVocab) -> FreeDecode` (= `recognise_with(.., &RecogniseConfig::default())`):
  exact Viterbi over a CTC phone loop (83 states) with a phone bigram prior from CMUdict. The loop is small enough
  that the full search is cheaper than a beam, so nothing is pruned. The prior is embedded in the source
  (`PhoneBigram::cmudict()`); the evaluation checks that it still matches `PhoneBigram::from_cmudict_text(cmudict.dict)`.
- `forced_vs_free(&AlignedUtterance, &FreeDecode, &Emission, &PhoneVocab) -> Vec<WordEvidence>`, one entry per word:
  - `lr_per_frame`: forced path log-likelihood minus free path log-likelihood over the word's region, divided by the
    region's speech frames (frames where either path is in a phone). The region runs from the middle of the gap before
    the word to the middle of the gap after it, so an added vowel after the last consonant is counted.
  - `free_phones`: free phones whose midpoint is in the region.
  - `insertions`: free phones left over by a Levenshtein alignment of the free phones to the word's expected phones,
    kept when the mean posterior is at least 0.5 and the free path beats the forced path by at least 3 nats on the
    phone's frames. An R next to an ER (or an ER next to an R) is never an insertion: the espeak targets spell
    "entering" as ɛ n t ɚ ɹ ɪ ŋ, and before this rule these made 66 of the 83 false insertions on LibriSpeech.
  - The thresholds are in `EvidenceConfig` (`forced_vs_free_with`).

Path scores are acoustic only. The prior steers the free decode, but `FreeDecode::path_logprob` and the LR leave it out,
so forced and free scores can be compared.

## Prior weight (chosen on so762 train, 400 clips)

PER against canonical phones, a grid over prior weight 0 to 1.2 and phone bonus -1 to +1. The best is
**weight 0.2, bonus 0** (31.72%). With no prior the best is 32.05% (bonus -0.5). A weight of 0.8 or
more hurts quickly (35% to 47%). These are the defaults (`DEFAULT_PRIOR_WEIGHT`, `DEFAULT_PHONE_BONUS`).

## Free-decode PER

Reference: canonical phones from CMUdict (LibriSpeech, the `libri_test_clean.jsonl` list) and so762 canonical phones.
Stress is ignored (39 phones).

| Set | Clips | Phones | Greedy | Loop, no prior | Default (prior 0.2) |
|---|---|---|---|---|---|
| LibriSpeech test-clean | 300 | 19,044 | 12.02% | 12.02% | 12.21% |
| so762 test | 2,500 | 47,369 | 34.27% | 34.27% | 34.00% |

- On native speech the prior does not help (+0.2 points). On non-native speech it helps a little (-0.3 points). The so762
  number is against the canonical phones, not what was said, so it measures the learners' errors as well as ours.
- Most native errors are deletions (the hypothesis is 702 phones shorter than the reference). The model gives some
  frames to espeak tokens outside the 41 (flap ɾ, ɐ, ᵻ, unstressed i, ʔ), and blank wins those frames. Folding those
  allophones into their phones would need the model's labels, which `PhoneVocab` does not keep. That is a possible
  follow-up in `tokens.rs`.

## Insertions

Native speech (LibriSpeech, 300 clips, 5,327 words). Every insertion here is a false one.

| min posterior | min gain (nats) | False insertions | Per 50 words |
|---|---|---|---|
| 0.5 | 1 | 28 | 0.26 |
| 0.5 | 2 | 22 | 0.21 |
| **0.5** | **3 (default)** | **17** | **0.16** |
| 0.5 | 5 | 9 | 0.08 |
| 0.5 | 8 | 3 | 0.03 |

The target is at most 1 per 50 words, and the default gives 0.16. Most of the false insertions left come from a lexicon
variant (the UK non-rhotic form chosen while the speaker said the R, as in "Marie") or from a phone of the next word.

speechocean762 test against the expert annotations (`[X]` marks in `scores-detail.json`, 5 annotators; 15,967 words).
A word counts as recalled if any insertion is reported in it. Precision allows a position error of one phone. "False on
unannotated" counts insertions in words that no annotator marked.

| min posterior / gain | Recall, >= 2 votes (166 words) | Recall, >= 3 votes (58 words) | Precision (>= 2 votes) | False per 50 unannotated words |
|---|---|---|---|---|
| 0.3 / 1 | 0.53 | 0.67 | 0.07 | 3.23 |
| 0.5 / 2 | 0.42 | 0.53 | 0.09 | 2.09 |
| **0.5 / 3 (default)** | **0.36** | **0.45** | **0.10** | **1.55** |
| 0.5 / 5 | 0.25 | 0.34 | 0.14 | 0.71 |

so762 marks very few insertions (166 words with 2 or more votes, out of 16k), and annotators often disagree. Many
"false" detections on non-native speech may be real added sounds that were not annotated. Precision is therefore a
lower bound. Recall against the plan's target (>= 0.7 on the PA-EVAL-1 synthetic set) has not been measured yet,
because that set does not exist yet. On so762 the default reaches 0.45 on clear cases (3 or more votes), and 0.67 is
possible at 0.3 / 1 if a higher false rate is acceptable. PA-SCORE-1 and PA-ML-2 should pick the operating point.
Using the LR and posterior as classifier features may work better than a fixed threshold.

## Forced-vs-free LR: matched vs mismatched text (so762 test)

Utterance score: `lr_per_frame` averaged over words, weighted by speech frames.

| Comparison | Positives | Negatives | AUC |
|---|---|---|---|
| Own text (mean -1.19) vs another utterance's text (mean -5.60) | 2,500 | 2,500 | **0.996** |
| One word swapped for a word from another utterance: kept words (mean -1.19) vs the swapped word (mean -6.24), per word | 13,287 | 2,464 | **0.972** |

Every mismatched text fitted the audio, so no case was caught just because alignment failed. Native LibriSpeech
utterances score -0.17 on average (the lowest is -0.91), so a threshold near -3 separates native speech, accented speech
of the right text, and the wrong text.

## Latency

`recognise` + `forced_vs_free` per clip, release build, single thread:

- so762 test, 2,500 clips: mean **0.27 ms per clip**, p95 0.46 ms, **0.28 ms per 4 s** (200 frames).
- `recognise` alone on a full-width 200 x 392 emission: 0.28 ms.

The budget is 15 ms per 4 s clip.

## Reproducing

`crates/speech` cannot run the acoustic model, because it has no `clearspeak-inference` dependency and this stream
does not own `Cargo.toml`. The emissions were dumped by a small out-of-tree program (appendix). It depends on
`clearspeak-inference` and `clearspeak-speech` by path, decodes audio with `ffmpeg`, and keeps only the blank and
41 phone-token columns of model A's `log_softmax`. It covers 300 LibriSpeech, 2,500 so762 test and the first 400 so762
train clips (3,200 files, about 45 minutes). Then:

```text
CLEARSPEAK_ML_DIR=... CLEARSPEAK_EMISSION_DIR=<dump dir> \
  cargo test --release -p clearspeak-speech --test recognise_eval -- --ignored --nocapture
```

If `clearspeak-inference` becomes a dev-dependency of `clearspeak-speech`, the dump can move into the test.

<details><summary>Appendix: emission dumper (src/main.rs)</summary>

```rust
//! Dumps model-A emissions (blank + the 41 phone tokens only) for the
//! recognise.rs evaluation. Usage: dumper <ml_dir> <out_dir> <model_path>
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use clearspeak_domain::Phoneme;
use clearspeak_inference::{AcousticModel, ModelConfig};
use serde_json::Value;

fn decode(path: &Path) -> Vec<f32> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "f32le", "-ac", "1", "-ar", "16000", "-"])
        .output()
        .expect("ffmpeg");
    assert!(out.status.success(), "ffmpeg failed on {}", path.display());
    out.stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

fn strip(p: &str) -> String {
    p.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned()
}

struct Clip {
    set: &'static str,
    id: String,
    wav: PathBuf,
    text: String,
    ref_words: String,
    insertions: String,
    canonical: String,
}

/// Per-word ref phones and insertion votes from scores-detail.json.
fn so762_meta(detail: &Value) -> (String, String) {
    let mut words = Vec::new();
    let mut ins = Vec::new();
    for (wi, w) in detail["words"].as_array().unwrap().iter().enumerate() {
        words.push(w["ref-phones"].as_str().unwrap().to_owned());
        let mut votes: BTreeMap<(i64, String), u32> = BTreeMap::new();
        for a in w["phones"].as_array().unwrap() {
            let mut seen = -1i64;
            for t in a.as_str().unwrap().split_whitespace() {
                if let Some(p) = t.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
                    *votes.entry((seen, strip(p))).or_default() += 1;
                } else {
                    seen += 1;
                }
            }
        }
        for ((after, p), v) in votes {
            ins.push(format!("{wi}:{after}:{p}:{v}"));
        }
    }
    (words.join("|"), if ins.is_empty() { "-".into() } else { ins.join(";") })
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let ml = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[2]);
    let model = AcousticModel::load(&ModelConfig::new(&a[3])).expect("model");
    let labels = &model.vocab().labels;
    let by: HashMap<&str, usize> = labels.iter().enumerate().map(|(i, l)| (l.as_str(), i)).collect();
    let mut keep = vec![model.vocab().blank_id];
    let mut keep_labels = vec![labels[model.vocab().blank_id].clone()];
    for p in Phoneme::ALL {
        for t in clearspeak_speech::tokens::posterior_tokens(p) {
            keep.push(by[t]);
            keep_labels.push(t.to_owned());
        }
    }
    std::fs::create_dir_all(out.join("em")).unwrap();
    std::fs::write(out.join("labels.txt"), keep_labels.join("\n")).unwrap();

    let so = ml.join("data/speechocean762");
    let detail: Value =
        serde_json::from_str(&std::fs::read_to_string(so.join("resource/scores-detail.json")).unwrap()).unwrap();
    let read_text = |p: PathBuf| -> HashMap<String, String> {
        std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .filter_map(|l| l.split_once(char::is_whitespace).map(|(a, b)| (a.to_owned(), b.trim().to_owned())))
            .collect()
    };
    let mut clips = Vec::new();
    // LibriSpeech test-clean (300).
    for l in std::fs::read_to_string(ml.join("data/libri_test_clean.jsonl")).unwrap().lines() {
        let j: Value = serde_json::from_str(l).unwrap();
        let wav = ml.join("bakeoff").join(j["wav"].as_str().unwrap());
        let id = j["id"].as_str().unwrap().to_owned();
        let parts: Vec<&str> = id.split('-').collect();
        let trans = wav.parent().unwrap().join(format!("{}-{}.trans.txt", parts[0], parts[1]));
        let text = read_text(trans)[&id].clone();
        let canonical: Vec<String> = j["canonical"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
        clips.push(Clip { set: "libri", id, wav, text, ref_words: "-".into(), insertions: "-".into(), canonical: canonical.join(" ") });
    }
    // so762 test (all 2500).
    let test_text = read_text(so.join("test/text"));
    for l in std::fs::read_to_string(ml.join("data/so762_test.jsonl")).unwrap().lines() {
        let j: Value = serde_json::from_str(l).unwrap();
        let id = j["id"].as_str().unwrap().to_owned();
        let wav = ml.join("bakeoff").join(j["wav"].as_str().unwrap());
        let (ref_words, insertions) = so762_meta(&detail[&id]);
        let canonical: Vec<String> = j["canonical"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
        clips.push(Clip { set: "so762test", text: test_text[&id].clone(), id, wav, ref_words, insertions, canonical: canonical.join(" ") });
    }
    // so762 train (first 400 ids): tuning only.
    let train_text = read_text(so.join("train/text"));
    let mut train: Vec<(String, String)> = read_text(so.join("train/wav.scp")).into_iter().collect();
    train.sort();
    for (id, rel) in train.into_iter().take(400) {
        let (ref_words, insertions) = so762_meta(&detail[&id]);
        let canonical: Vec<String> = ref_words.split(['|', ' ']).filter(|s| !s.is_empty()).map(strip).collect();
        clips.push(Clip { set: "so762train", text: train_text[&id].clone(), wav: so.join(rel), id, ref_words, insertions, canonical: canonical.join(" ") });
    }

    let mut man = std::fs::File::create(out.join("manifest.tsv")).unwrap();
    let n = clips.len();
    for (k, c) in clips.iter().enumerate() {
        let samples = decode(&c.wav);
        let lp = model.log_posteriors(&samples).expect("inference");
        let mut buf = Vec::with_capacity(8 + lp.frames * keep.len() * 4);
        buf.extend((lp.frames as u32).to_le_bytes());
        buf.extend((keep.len() as u32).to_le_bytes());
        for t in 0..lp.frames {
            let row = &lp.data[t * lp.vocab..(t + 1) * lp.vocab];
            for &i in &keep {
                buf.extend(row[i].to_le_bytes());
            }
        }
        let file = format!("em/{}_{}.em", c.set, c.id);
        std::fs::write(out.join(&file), buf).unwrap();
        writeln!(man, "{}\t{}\t{}\t{}\t{}\t{}\t{}", c.set, c.id, file, c.text, c.ref_words, c.insertions, c.canonical).unwrap();
        if k % 200 == 0 {
            eprintln!("{k}/{n}");
        }
    }
}
```

</details>
