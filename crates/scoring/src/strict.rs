//! Phase 5A strict score mapping. The pure mapping (tables, phone levels,
//! word and overall scores, insertions, the stand-in utterance check) lives in
//! `clearspeak-strict` so `clearspeak-mobile-core` scores the same way; the
//! `clearspeak-verify` sentence check and the tuning dump stay here.

pub use clearspeak_strict::*;

use clearspeak_domain::{Phoneme, UtteranceStatus};
use clearspeak_speech::FRAME_MS;
use clearspeak_speech::recognise::{FreeDecode, WordEvidence};

/// Which sentence check runs: the forced-vs-free stand-in, the
/// `clearspeak-verify` crate, or both (matched only when both say matched).
/// `SCORING_VERIFY=standin|crate|both`, read once; default `standin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMode {
    /// [`check_utterance`] only.
    Standin,
    /// `clearspeak_verify::Verifier` only.
    Crate,
    /// Both must say matched.
    Both,
}

/// The configured [`VerifyMode`].
pub fn verify_mode() -> VerifyMode {
    static MODE: std::sync::OnceLock<VerifyMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("SCORING_VERIFY").ok().as_deref() {
        Some("crate") => VerifyMode::Crate,
        Some("both") => VerifyMode::Both,
        _ => VerifyMode::Standin,
    })
}

/// Run `clearspeak-verify` on the same evidence. `words` are the target
/// words' phones and time spans (from the forced alignment).
pub fn check_with_crate(
    words: &[(String, Vec<Phoneme>, u32, u32)],
    free: &FreeDecode,
    evidence: &[WordEvidence],
    frames: usize,
    samples: &[f32],
) -> CheckOutcome {
    use clearspeak_verify as v;
    static VERIFIER: std::sync::OnceLock<v::Verifier> = std::sync::OnceLock::new();
    let verifier = VERIFIER.get_or_init(v::Verifier::new);
    let target: Vec<v::TargetWord> = words
        .iter()
        .map(|(text, phones, start_ms, end_ms)| v::TargetWord {
            text: text.clone(),
            phones: phones.clone(),
            start_ms: *start_ms,
            end_ms: *end_ms,
        })
        .collect();
    let ev = v::FreeEvidence {
        frame_ms: FRAME_MS,
        frames,
        phones: free
            .phones
            .iter()
            .map(|p| v::FreePhone {
                phone: p.token.phoneme,
                start_frame: p.start_frame,
                end_frame: p.end_frame,
                posterior: p.posterior,
            })
            .collect(),
        free_logprob: free.path_logprob,
        forced_logprob: None,
        word_lr_per_frame: evidence
            .iter()
            .map(|e| (e.speech_frames > 0 && e.lr_per_frame.is_finite()).then_some(e.lr_per_frame))
            .collect(),
    };
    let (check, sig) = verifier.check_with_signals(&target, &ev, samples, None);
    let ok = verifier.config().word_ok;
    let covered = (0..words.len())
        .map(|i| sig.word_costs.get(i).is_some_and(|c| *c <= ok))
        .collect();
    CheckOutcome {
        check,
        covered,
        lr_per_frame: utterance_lr(evidence),
    }
}

/// Combine the stand-in and the crate under [`VerifyMode::Both`]: matched only
/// when both say matched; otherwise the crate's verdict when it is not
/// matched, else the stand-in's. Covered words are the intersection.
pub fn combine(standin: CheckOutcome, krate: CheckOutcome) -> CheckOutcome {
    let both_matched = standin.check.status == UtteranceStatus::Matched
        && krate.check.status == UtteranceStatus::Matched;
    let covered: Vec<bool> = standin
        .covered
        .iter()
        .zip(&krate.covered)
        .map(|(a, b)| *a && *b)
        .collect();
    let mut out = if both_matched || krate.check.status != UtteranceStatus::Matched {
        krate
    } else {
        standin
    };
    if !both_matched && out.covered.len() == covered.len() {
        out.covered = covered;
    }
    out
}

/// Raw evidence dump for tuning the table offline (ignored test; needs the
/// real model and the accent-ladder audio).
///
/// ```text
/// STRICT_DUMP=/path/dev.jsonl STRICT_HALF=dev \
///   cargo test --release -p clearspeak-scoring --lib strict::tune -- --ignored --nocapture
/// ```
#[cfg(test)]
mod tune {
    use std::io::Write;

    use clearspeak_speech::audio;
    use serde_json::json;

    use crate::accuracy_eval::{self, AudioRoots, Lvl};
    use crate::config::Config;
    use crate::scorer::{ExpectedPhones, ScoreInput};

    #[test]
    #[ignore]
    fn dump_evidence() {
        let Ok(out) = std::env::var("STRICT_DUMP") else {
            eprintln!("STRICT_DUMP not set; skipping");
            return;
        };
        let half = std::env::var("STRICT_HALF").unwrap_or_else(|_| "dev".into());
        let rows = accuracy_eval::load_manifests(
            &accuracy_eval::default_manifest_dir().display().to_string(),
        )
        .unwrap();
        let roots = AudioRoots::from_env();
        let scorer = Config::from_env().unwrap().build_scorer().unwrap();
        let mut f = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
        for row in rows.iter().filter(|r| half == "all" || r.half == half) {
            let path = roots.resolve(&row.wav).unwrap();
            let samples = audio::decode_wav(&std::fs::read(&path).unwrap()).unwrap();
            let input = ScoreInput {
                samples,
                expected: row
                    .words
                    .iter()
                    .map(|w| ExpectedPhones {
                        text: w.text.clone(),
                        phones: w.phones.clone(),
                    })
                    .collect(),
                l1: row.l1.clone().filter(|l| l != "en"),
                ..Default::default()
            };
            let d = scorer.score_detailed(&input).unwrap();
            let labels: Option<Vec<&str>> = row.labels.as_ref().map(|ls| {
                ls.iter()
                    .map(|l| match l.level {
                        Lvl::Native => "n",
                        Lvl::Accented => "a",
                        Lvl::Wrong => "w",
                    })
                    .collect()
            });
            let phones: Vec<_> = d
                .phones
                .iter()
                .zip(&d.verdicts)
                .map(|(p, v)| json!([p.word, v.p_error, v.error.is_some(), p.features.frames]))
                .collect();
            let words: Vec<_> = d
                .evidence
                .iter()
                .map(|e| {
                    json!([
                        e.lr_per_frame,
                        e.speech_frames,
                        e.insertions.iter().map(|i| i.posterior).collect::<Vec<_>>()
                    ])
                })
                .collect();
            let line = json!({
                "id": row.id, "source": row.source, "kind": row.kind, "rung": row.rung,
                "expect": row.expect, "half": row.half, "l1": row.l1, "labels": labels,
                "n_words": row.words.len(),
                "n_target": row.words.iter().map(|w| w.phones.len()).sum::<usize>(),
                "free_n": d.free.as_ref().map(|f| f.phones.len()),
                "too_short": d.result.audio_quality.too_short,
                "phones": phones, "words": words,
                "ms": (d.timings.inference + d.timings.align + d.timings.plan + d.timings.prosody).as_secs_f64() * 1000.0,
            });
            writeln!(f, "{line}").unwrap();
        }
    }
}
