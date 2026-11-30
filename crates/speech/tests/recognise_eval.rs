//! Evaluation of `recognise.rs` on real model-A emissions (numbers in
//! `crates/speech/RECOGNISE.md`). Ignored: it needs emissions dumped from the
//! acoustic model, which this crate cannot run (no `clearspeak-inference`
//! dependency). Run with
//!
//! ```text
//! CLEARSPEAK_ML_DIR=... CLEARSPEAK_EMISSION_DIR=... \
//!   cargo test --release -p clearspeak-speech --test recognise_eval -- --ignored --nocapture
//! ```
//!
//! `CLEARSPEAK_EMISSION_DIR` holds `labels.txt` (blank plus the 41 phone
//! tokens, one per line), `manifest.tsv` (`set, id, file, text, so762 word
//! ref-phones joined by '|' or '-', so762 insertion votes
//! 'word:after:PHONE:votes' joined by ';' or '-', canonical phones`) and the
//! `file`s: `u32 frames, u32 vocab`, then `frames * vocab` little-endian `f32`
//! log-posteriors (model A's `log_softmax`, columns restricted to `labels.txt`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use clearspeak_domain::{PhoneToken, Phoneme};
use clearspeak_speech::align::Emission;
use clearspeak_speech::gop::{AlignedUtterance, align_utterance};
use clearspeak_speech::lexicon::{Lexicon, parse_phones};
use clearspeak_speech::recognise::{
    EvidenceConfig, FreeDecode, PhoneBigram, RecogniseConfig, WordEvidence, edit_distance,
    forced_vs_free_with, greedy, recognise, recognise_with,
};
use clearspeak_speech::text::{pronounce, tokenize};
use clearspeak_speech::tokens::PhoneVocab;

struct Clip {
    set: String,
    data: Vec<f32>,
    frames: usize,
    vocab: usize,
    text: String,
    ref_words: Option<Vec<Vec<PhoneToken>>>,
    /// (word, after index or -1, phone, votes)
    insertions: Vec<(usize, i64, Phoneme, u32)>,
    canonical: Vec<Phoneme>,
}

impl Clip {
    fn em(&self) -> Emission<'_> {
        Emission::new(&self.data, self.frames, self.vocab)
    }
}

fn phonemes(s: &str) -> Vec<Phoneme> {
    s.split_whitespace()
        .map(|p| parse_phones(p).expect("phone")[0].phoneme)
        .collect()
}

fn load(dir: &Path) -> (Vec<String>, Vec<Clip>) {
    let labels: Vec<String> = std::fs::read_to_string(dir.join("labels.txt"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let mut clips = Vec::new();
    for line in std::fs::read_to_string(dir.join("manifest.tsv"))
        .unwrap()
        .lines()
    {
        let f: Vec<&str> = line.split('\t').collect();
        let bytes = std::fs::read(dir.join(f[2])).unwrap();
        let frames = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        let vocab = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let data: Vec<f32> = bytes[8..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        assert_eq!(data.len(), frames * vocab);
        let ref_words = (f[4] != "-").then(|| {
            f[4].split('|')
                .map(|w| parse_phones(w).expect("so762 phones"))
                .collect()
        });
        let insertions = if f[5] == "-" {
            Vec::new()
        } else {
            f[5].split(';')
                .map(|x| {
                    let p: Vec<&str> = x.split(':').collect();
                    (
                        p[0].parse().unwrap(),
                        p[1].parse().unwrap(),
                        phonemes(p[2])[0],
                        p[3].parse().unwrap(),
                    )
                })
                .collect()
        };
        clips.push(Clip {
            set: f[0].to_owned(),
            data,
            frames,
            vocab,
            text: f[3].to_owned(),
            ref_words,
            insertions,
            canonical: phonemes(f[6]),
        });
    }
    (labels, clips)
}

/// Expected words with their variants: so762 clips use the corpus's own
/// reference phones (the insertion annotations are positioned on them),
/// LibriSpeech the CMUdict variants as the scorer does.
fn words(lex: &Lexicon, c: &Clip) -> Option<Vec<Vec<Vec<PhoneToken>>>> {
    if let Some(r) = &c.ref_words {
        return Some(r.iter().map(|w| vec![w.clone()]).collect());
    }
    tokenize(&c.text)
        .iter()
        .map(|w| pronounce(lex, w).ok())
        .collect()
}

fn per(decodes: &[(Vec<Phoneme>, FreeDecode)]) -> f64 {
    let (mut e, mut n) = (0usize, 0usize);
    for (r, d) in decodes {
        let h: Vec<Phoneme> = d.phones.iter().map(|p| p.token.phoneme).collect();
        e += edit_distance(r, &h);
        n += r.len();
    }
    e as f64 / n.max(1) as f64
}

/// Mann-Whitney AUC: probability that a positive scores above a negative.
fn auc(pos: &[f32], neg: &[f32]) -> f64 {
    let mut wins = 0f64;
    for &p in pos {
        for &n in neg {
            wins += if p > n {
                1.0
            } else if p == n {
                0.5
            } else {
                0.0
            };
        }
    }
    wins / (pos.len() * neg.len()).max(1) as f64
}

fn utterance_lr(ev: &[WordEvidence]) -> f32 {
    let s: f32 = ev
        .iter()
        .map(|e| e.lr_per_frame * e.speech_frames as f32)
        .sum();
    let n: usize = ev.iter().map(|e| e.speech_frames).sum();
    s / n.max(1) as f32
}

fn align(c: &Clip, voc: &PhoneVocab, w: &[Vec<Vec<PhoneToken>>]) -> Option<AlignedUtterance> {
    align_utterance(&c.em(), voc, w).ok()
}

#[test]
#[ignore = "needs CLEARSPEAK_ML_DIR and CLEARSPEAK_EMISSION_DIR"]
fn recognise_eval() {
    let (Ok(ml), Ok(dir)) = (
        std::env::var("CLEARSPEAK_ML_DIR"),
        std::env::var("CLEARSPEAK_EMISSION_DIR"),
    ) else {
        eprintln!("skipped: CLEARSPEAK_ML_DIR or CLEARSPEAK_EMISSION_DIR unset");
        return;
    };
    let cmudict = PathBuf::from(&ml).join("data/cmudict.dict");
    let text = std::fs::read_to_string(&cmudict).unwrap();
    assert_eq!(
        PhoneBigram::from_cmudict_text(&text).to_centi_nats(),
        PhoneBigram::cmudict().to_centi_nats(),
        "embedded bigram is stale"
    );
    let lex = Lexicon::parse_cmudict(&text).unwrap();
    let (labels, clips) = load(Path::new(&dir));
    let voc = PhoneVocab::new(0, &labels).unwrap();
    let by_set = |s: &str| clips.iter().filter(|c| c.set == s).collect::<Vec<_>>();
    let (libri, test, train) = (by_set("libri"), by_set("so762test"), by_set("so762train"));
    println!(
        "clips: libri {}, so762 test {}, so762 train {}",
        libri.len(),
        test.len(),
        train.len()
    );

    // 1. Prior weight and phone bonus, chosen on so762 train (PER vs canonical).
    println!("\n## tuning on so762 train (PER vs canonical)");
    let mut best = (f64::MAX, 0.0f32, 0.0f32);
    for &w in &[0.0f32, 0.1, 0.2, 0.3, 0.5, 0.8, 1.2] {
        for &b in &[-1.0f32, -0.5, 0.0, 0.5, 1.0] {
            let cfg = RecogniseConfig {
                prior_weight: w,
                phone_bonus: b,
                bigram: PhoneBigram::cmudict(),
            };
            let d: Vec<_> = train
                .iter()
                .map(|c| (c.canonical.clone(), recognise_with(&c.em(), &voc, &cfg)))
                .collect();
            let p = per(&d);
            println!("weight {w:.1} bonus {b:+.1}: PER {:.2}%", p * 100.0);
            if p < best.0 {
                best = (p, w, b);
            }
        }
    }
    println!(
        "best: weight {} bonus {} (PER {:.2}%)",
        best.1,
        best.2,
        best.0 * 100.0
    );

    // 2. PER on the test sets: greedy, prior off, default.
    println!("\n## free-decode PER vs canonical phones");
    let off = RecogniseConfig {
        prior_weight: 0.0,
        phone_bonus: 0.0,
        bigram: PhoneBigram::uniform(),
    };
    for (name, set) in [("LibriSpeech test-clean", &libri), ("so762 test", &test)] {
        let g: Vec<_> = set
            .iter()
            .map(|c| (c.canonical.clone(), greedy(&c.em(), &voc)))
            .collect();
        let o: Vec<_> = set
            .iter()
            .map(|c| (c.canonical.clone(), recognise_with(&c.em(), &voc, &off)))
            .collect();
        let r: Vec<_> = set
            .iter()
            .map(|c| (c.canonical.clone(), recognise(&c.em(), &voc)))
            .collect();
        let (mut e, mut n) = ([0usize; 3], 0usize);
        for (r, d) in &r {
            let h: Vec<Phoneme> = d.phones.iter().map(|p| p.token.phoneme).collect();
            // Error breakdown: substitutions+deletions+insertions approximated by length.
            n += r.len();
            e[0] += edit_distance(r, &h);
            e[1] += r.len().saturating_sub(h.len());
            e[2] += h.len().saturating_sub(r.len());
        }
        println!(
            "{name} ({} clips, {n} phones): greedy {:.2}%, loop no prior {:.2}%, default {:.2}% (net short {}, net long {})",
            set.len(),
            per(&g) * 100.0,
            per(&o) * 100.0,
            per(&r) * 100.0,
            e[1],
            e[2]
        );
    }

    // 3. False insertions on native speech, threshold sweep.
    println!("\n## insertions on LibriSpeech (all native: every insertion is false)");
    let mut native: Vec<(AlignedUtterance, FreeDecode, &Clip)> = Vec::new();
    let mut skipped = 0;
    for c in &libri {
        match words(&lex, c).and_then(|w| align(c, &voc, &w)) {
            Some(a) => native.push((a, recognise(&c.em(), &voc), c)),
            None => skipped += 1,
        }
    }
    let native_words: usize = native.iter().map(|(a, ..)| a.chosen.len()).sum();
    println!(
        "aligned {} clips, {native_words} words ({skipped} skipped: word not in CMUdict)",
        native.len()
    );
    for &mp in &[0.3f32, 0.5, 0.7] {
        for &g in &[1.0f32, 2.0, 3.0, 5.0, 8.0] {
            let cfg = EvidenceConfig {
                min_posterior: mp,
                min_gain: g,
            };
            let ins: usize = native
                .iter()
                .map(|(a, f, c)| {
                    forced_vs_free_with(a, f, &c.em(), &voc, &cfg)
                        .iter()
                        .map(|e| e.insertions.len())
                        .sum::<usize>()
                })
                .sum();
            println!(
                "min_posterior {mp:.1} min_gain {g:.0}: {ins} insertions, {:.2} per 50 words",
                ins as f64 * 50.0 / native_words as f64
            );
        }
    }
    let dflt = EvidenceConfig::default();
    let native_lr: Vec<f32> = native
        .iter()
        .map(|(a, f, c)| utterance_lr(&forced_vs_free_with(a, f, &c.em(), &voc, &dflt)))
        .collect();
    println!(
        "native utterance LR per speech frame: mean {:.3}, min {:.3}",
        native_lr.iter().sum::<f32>() / native_lr.len() as f32,
        native_lr.iter().copied().fold(f32::MAX, f32::min)
    );

    // 4. so762 insertions against the expert annotations.
    println!("\n## insertions on so762 test vs annotations ([X] in scores-detail.json)");
    let mut so: Vec<(AlignedUtterance, FreeDecode, &Clip)> = Vec::new();
    for c in &test {
        if let Some(a) = words(&lex, c).and_then(|w| align(c, &voc, &w)) {
            so.push((a, recognise(&c.em(), &voc), c));
        }
    }
    let so_words: usize = so.iter().map(|(a, ..)| a.chosen.len()).sum();
    for &min_votes in &[2u32, 3] {
        for &(mp, g) in &[
            (0.3f32, 1.0f32),
            (0.3, 2.0),
            (0.5, 2.0),
            (0.5, 3.0),
            (0.5, 5.0),
            (0.7, 5.0),
        ] {
            let cfg = EvidenceConfig {
                min_posterior: mp,
                min_gain: g,
            };
            let (mut tp_word, mut gt_word, mut det, mut det_hit, mut fp_clean, mut clean) =
                (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
            for (a, f, c) in &so {
                let ev = forced_vs_free_with(a, f, &c.em(), &voc, &cfg);
                for (wi, e) in ev.iter().enumerate() {
                    let gt: Vec<_> = c
                        .insertions
                        .iter()
                        .filter(|x| x.0 == wi && x.3 >= min_votes)
                        .collect();
                    let any_vote = c.insertions.iter().any(|x| x.0 == wi);
                    if !gt.is_empty() {
                        gt_word += 1;
                        tp_word += usize::from(!e.insertions.is_empty());
                    }
                    if !any_vote {
                        clean += 1;
                        fp_clean += e.insertions.len();
                    }
                    for i in &e.insertions {
                        det += 1;
                        let after = i.after_phone_index.map_or(-1, |x| x as i64);
                        det_hit += usize::from(gt.iter().any(|x| (x.1 - after).abs() <= 1));
                    }
                }
            }
            println!(
                "votes>={min_votes} min_posterior {mp:.1} min_gain {g:.0}: word recall {tp_word}/{gt_word} = {:.2}, precision {det_hit}/{det} = {:.2}, false on unannotated words {:.2} per 50",
                tp_word as f64 / gt_word.max(1) as f64,
                det_hit as f64 / det.max(1) as f64,
                fp_clean as f64 * 50.0 / clean.max(1) as f64
            );
        }
    }
    println!("so762 test words aligned: {so_words}");

    // 5. Matched vs mismatched text.
    println!("\n## forced-vs-free LR: own text vs another utterance's text (so762 test)");
    let mut matched = Vec::new();
    let mut mismatched = Vec::new();
    let mut too_short = 0;
    let texts: Vec<_> = test.iter().map(|c| words(&lex, c)).collect();
    for (i, c) in test.iter().enumerate() {
        let Some(own) = &texts[i] else { continue };
        let f = recognise(&c.em(), &voc);
        if let Some(a) = align(c, &voc, own) {
            matched.push(utterance_lr(&forced_vs_free_with(
                &a,
                &f,
                &c.em(),
                &voc,
                &dflt,
            )));
        }
        // The next clip with a different text.
        let other = (1..test.len())
            .map(|k| (i + k) % test.len())
            .find(|&j| test[j].text != c.text)
            .unwrap();
        let Some(ot) = &texts[other] else { continue };
        match align(c, &voc, ot) {
            Some(a) => mismatched.push(utterance_lr(&forced_vs_free_with(
                &a,
                &f,
                &c.em(),
                &voc,
                &dflt,
            ))),
            None => too_short += 1,
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    println!(
        "matched {} (mean {:.3}), mismatched {} (mean {:.3}; {too_short} more did not fit the audio and count as caught): AUC {:.4}",
        matched.len(),
        mean(&matched),
        mismatched.len(),
        mean(&mismatched),
        auc(&matched, &mismatched)
    );
    // One word swapped: the swapped word's LR vs the other words.
    let mut swapped_w = Vec::new();
    let mut kept_w = Vec::new();
    for (i, c) in test.iter().enumerate() {
        let Some(own) = &texts[i] else { continue };
        if own.len() < 2 {
            continue;
        }
        let j = (i + 7) % test.len();
        let Some(ot) = &texts[j] else { continue };
        let k = i % own.len();
        let replacement = ot[i % ot.len()].clone();
        if replacement == own[k] {
            continue;
        }
        let mut w = own.clone();
        w[k] = replacement;
        let f = recognise(&c.em(), &voc);
        if let Some(a) = align(c, &voc, &w) {
            let ev = forced_vs_free_with(&a, &f, &c.em(), &voc, &dflt);
            for (wi, e) in ev.iter().enumerate() {
                if wi == k {
                    swapped_w.push(e.lr_per_frame);
                } else {
                    kept_w.push(e.lr_per_frame);
                }
            }
        }
    }
    println!(
        "one word swapped: {} swapped words (mean {:.3}) vs {} kept words (mean {:.3}): word AUC {:.4}",
        swapped_w.len(),
        mean(&swapped_w),
        kept_w.len(),
        mean(&kept_w),
        auc(&kept_w, &swapped_w)
    );

    // 6. Latency of recognise + forced_vs_free, release build expected.
    println!("\n## latency");
    let mut per_clip = Vec::new();
    let mut frames = 0usize;
    let t0 = Instant::now();
    for (a, _, c) in &so {
        let t = Instant::now();
        let f = recognise(&c.em(), &voc);
        let ev = forced_vs_free_with(a, &f, &c.em(), &voc, &dflt);
        std::hint::black_box(ev);
        per_clip.push(t.elapsed().as_secs_f64() * 1e3);
        frames += c.frames;
    }
    let total = t0.elapsed().as_secs_f64() * 1e3;
    per_clip.sort_by(f64::total_cmp);
    println!(
        "so762 test: {} clips, mean {:.2} ms per clip, p95 {:.2} ms, {:.2} ms per 4 s (200 frames)",
        per_clip.len(),
        total / per_clip.len() as f64,
        per_clip[per_clip.len() * 95 / 100],
        total / frames as f64 * 200.0
    );
    // Full model width (392 tokens), 200 frames, to rule out a narrow-emission artefact.
    let mut wide_labels: Vec<String> = (0..392).map(|i| format!("x{i}")).collect();
    for (k, l) in labels.iter().enumerate() {
        wide_labels[k * 9] = l.clone();
    }
    let wide_voc = PhoneVocab::new(0, &wide_labels).unwrap();
    let c = so
        .iter()
        .find(|(_, _, c)| c.frames >= 200)
        .map(|x| x.2)
        .unwrap();
    let mut wide = vec![-30f32; 200 * 392];
    for t in 0..200 {
        for k in 0..labels.len() {
            wide[t * 392 + k * 9] = c.data[t * c.vocab + k];
        }
    }
    let em = Emission::new(&wide, 200, 392);
    let runs = 200;
    let t = Instant::now();
    for _ in 0..runs {
        std::hint::black_box(recognise(&em, &wide_voc));
    }
    println!(
        "recognise on a 200 x 392 emission: {:.2} ms",
        t.elapsed().as_secs_f64() * 1e3 / runs as f64
    );
}
