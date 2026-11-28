//! Offline: per-skill population priors for Mandarin (zh) learners from the
//! speechocean762 **train** split only (the test split stays held out for the
//! AUC evaluation in `tests/auc_speechocean.rs`).
//!
//! For every `phone:<P>` skill: `prior = (correct + 1) / (n + 2)` over all
//! train phone tokens of `P`, a token counting as correct when its human phone
//! accuracy (0 to 2) is at least 1.5.
//!
//! ```text
//! cargo run -p clearspeak-engine --example engine_priors -- \
//!     <speechocean762 dir> content/priors/zh.json [YYYY-MM-DD]
//! ```
//!
//! The output is deterministic apart from the `generated` date (pass it as the
//! third argument to reproduce a committed file byte for byte).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use clearspeak_domain::{PhoneToken, Phoneme};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Word {
    phones: Vec<String>,
    #[serde(rename = "phones-accuracy")]
    accuracy: Vec<f32>,
}

#[derive(Deserialize)]
struct Utt {
    words: Vec<Word>,
}

#[derive(Serialize)]
struct Entry {
    prior: f32,
    n: u32,
    correct: u32,
}

#[derive(Serialize)]
struct PriorsFile {
    l1: &'static str,
    source: &'static str,
    split: &'static str,
    speakers: usize,
    utterances: usize,
    label: &'static str,
    smoothing: &'static str,
    generated: String,
    generator: &'static str,
    skills: BTreeMap<String, Entry>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(
        args.next()
            .ok_or("usage: <speechocean762 dir> <out.json> [date]")?,
    );
    let out = PathBuf::from(args.next().ok_or("missing output path")?);
    let date = args.next().unwrap_or_else(|| {
        let d = time::OffsetDateTime::now_utc().date();
        format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
    });

    let scores: HashMap<String, Utt> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("resource/scores.json"))?)?;
    let utt2spk = std::fs::read_to_string(dir.join("train/utt2spk"))?;
    let mut speakers = BTreeSet::new();
    let mut utts = BTreeSet::new();
    for line in utt2spk.lines() {
        let mut it = line.split_whitespace();
        if let (Some(u), Some(s)) = (it.next(), it.next()) {
            utts.insert(u.to_owned());
            speakers.insert(s.to_owned());
        }
    }

    let mut counts: BTreeMap<Phoneme, (u32, u32)> = BTreeMap::new();
    for u in &utts {
        let Some(utt) = scores.get(u) else { continue };
        for w in &utt.words {
            for (p, a) in w.phones.iter().zip(&w.accuracy) {
                if let Ok(t) = p.parse::<PhoneToken>() {
                    let e = counts.entry(t.phoneme).or_default();
                    e.0 += u32::from(*a >= 1.5);
                    e.1 += 1;
                }
            }
        }
    }
    let skills = counts
        .into_iter()
        .map(|(p, (c, n))| {
            let prior = ((c as f32 + 1.0) / (n as f32 + 2.0) * 10_000.0).round() / 10_000.0;
            (
                format!("phone:{p}"),
                Entry {
                    prior,
                    n,
                    correct: c,
                },
            )
        })
        .collect();
    let file = PriorsFile {
        l1: "zh",
        source: "speechocean762 (resource/scores.json; Mandarin L1 adult and child speakers)",
        split: "train (train/utt2spk); test split held out",
        speakers: speakers.len(),
        utterances: utts.len(),
        label: "phone token correct when human phone accuracy >= 1.5 (scale 0-2)",
        smoothing: "(correct + 1) / (n + 2)",
        generated: date,
        generator: "cargo run -p clearspeak-engine --example engine_priors -- <speechocean762 dir> content/priors/zh.json <date>",
        skills,
    };
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&out, serde_json::to_string_pretty(&file)? + "\n")?;
    eprintln!(
        "wrote {} ({} skills, {} speakers, {} utterances)",
        out.display(),
        file.skills.len(),
        file.speakers,
        file.utterances
    );
    Ok(())
}
