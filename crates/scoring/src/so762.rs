//! Minimal speechocean762 reader for `scoring bench` and the parity test.
//! Utterances come in `wav.scp` order, the same order the Python reference uses.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::scorer::ExpectedPhones;

/// One utterance.
#[derive(Debug, Clone)]
pub struct Utterance {
    /// Utterance id (`000030012`).
    pub id: String,
    /// WAV path.
    pub wav: PathBuf,
    /// Prompt text.
    pub text: String,
    /// Canonical phones per word, from `resource/scores.json`.
    pub words: Vec<ExpectedPhones>,
    /// Mean expert accuracy (0 to 2) of every phone, in utterance order.
    pub phone_accuracy: Vec<f32>,
    /// Expert word stress score per word: 10 = stress placed correctly,
    /// 5 = misplaced (monosyllables are always 10).
    pub word_stress: Vec<f32>,
    /// Expert utterance prosody score, 0 to 10.
    pub prosodic: f32,
}

#[derive(Deserialize)]
struct Utt {
    text: String,
    words: Vec<Word>,
    #[serde(default)]
    prosodic: f32,
}

#[derive(Deserialize)]
struct Word {
    text: String,
    phones: Vec<String>,
    #[serde(rename = "phones-accuracy")]
    phones_accuracy: Vec<f32>,
    #[serde(default)]
    stress: f32,
}

/// Phones with a mean expert accuracy below this are labelled wrong (the
/// Phase 0 and P1-ML-2 definition).
pub const WRONG_BELOW: f32 = 0.5;

/// Load the first `n` utterances of `split` (`train` or `test`) under `root`
/// (the `speechocean762` directory).
pub fn load(root: &Path, split: &str, n: usize) -> Result<Vec<Utterance>> {
    let scp = root.join(split).join("wav.scp");
    let scp = std::fs::read_to_string(&scp).with_context(|| format!("read {}", scp.display()))?;
    let scores = root.join("resource/scores.json");
    let scores: HashMap<String, Utt> = serde_json::from_str(
        &std::fs::read_to_string(&scores).with_context(|| format!("read {}", scores.display()))?,
    )?;
    let mut out = Vec::new();
    for line in scp.lines().take(n) {
        let (id, rel) = line
            .split_once(char::is_whitespace)
            .with_context(|| format!("bad wav.scp line {line:?}"))?;
        let u = scores
            .get(id)
            .with_context(|| format!("{id} missing from scores.json"))?;
        out.push(Utterance {
            id: id.to_owned(),
            wav: root.join(rel.trim()),
            text: u.text.clone(),
            words: u
                .words
                .iter()
                .map(|w| ExpectedPhones {
                    text: w.text.clone(),
                    phones: w.phones.clone(),
                })
                .collect(),
            phone_accuracy: u
                .words
                .iter()
                .flat_map(|w| w.phones_accuracy.iter().copied())
                .collect(),
            word_stress: u.words.iter().map(|w| w.stress).collect(),
            prosodic: u.prosodic,
        });
    }
    Ok(out)
}
