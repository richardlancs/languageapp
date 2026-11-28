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
}

#[derive(Deserialize)]
struct Utt {
    text: String,
    words: Vec<Word>,
}

#[derive(Deserialize)]
struct Word {
    text: String,
    phones: Vec<String>,
}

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
        });
    }
    Ok(out)
}
