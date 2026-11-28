//! Real-Whisper tests. They need the `whisper` feature and skip (pass) unless
//! `WHISPER_MODEL_PATH` points at a ggml model; the speech test also needs
//! `CLEARSPEAK_ML_DIR` (speechocean762 under `data/speechocean762`).
//! Nothing is downloaded.
#![cfg(feature = "whisper")]

use std::path::PathBuf;

use clearspeak_asr::{Asr, AsrRequest, WhisperAsr, normalise_word, whisper_model_path};

fn model() -> Option<PathBuf> {
    if std::env::var_os("WHISPER_MODEL_PATH").is_none_or(|v| v.is_empty()) {
        eprintln!("WHISPER_MODEL_PATH unset; skipping");
        return None;
    }
    let p = whisper_model_path();
    if !p.is_file() {
        eprintln!("{} missing; skipping", p.display());
        return None;
    }
    Some(p)
}

fn request(samples: Vec<f32>) -> AsrRequest {
    AsrRequest {
        samples_16k: samples,
        language: Some("en".into()),
        hint: None,
        timeout_ms: 120_000,
    }
}

#[tokio::test]
async fn whisper_on_silence_returns_well_formed_words() {
    let Some(path) = model() else { return };
    let asr = WhisperAsr::load(&path, 4).unwrap();
    let t = asr
        .transcribe(&request(vec![0.0; 16_000 * 2]))
        .await
        .unwrap();
    // Whisper hallucinates short phrases ("Thank you.") on digital silence; the
    // pipeline's VAD keeps silence away from it. Only check well-formedness.
    assert!(t.words.len() <= 3, "{:?}", t.text);
    assert!(t.words.iter().all(|w| w.start_ms <= w.end_ms));
}

#[tokio::test]
async fn whisper_transcribes_a_speechocean762_clip() {
    let Some(path) = model() else { return };
    let Some(ml) = std::env::var_os("CLEARSPEAK_ML_DIR").filter(|v| !v.is_empty()) else {
        eprintln!("CLEARSPEAK_ML_DIR unset; skipping");
        return;
    };
    let root = PathBuf::from(ml).join("data/speechocean762/test");
    let (Ok(scp), Ok(text)) = (
        std::fs::read_to_string(root.join("wav.scp")),
        std::fs::read_to_string(root.join("text")),
    ) else {
        eprintln!("{} missing; skipping", root.display());
        return;
    };
    let asr = WhisperAsr::load(&path, 4).unwrap();
    // The first few clips: a loose word-overlap check (non-native read speech).
    let (mut hit, mut total) = (0usize, 0usize);
    for line in scp.lines().take(5) {
        let (id, rel) = line.split_once(char::is_whitespace).unwrap();
        let Some(reference) = text
            .lines()
            .find_map(|l| l.strip_prefix(id).map(|r| r.trim().to_owned()))
        else {
            continue;
        };
        let bytes = std::fs::read(root.parent().unwrap().join(rel.trim())).unwrap();
        let samples = clearspeak_speech::audio::decode_wav(&bytes).unwrap();
        let t = asr.transcribe(&request(samples)).await.unwrap();
        assert!(t.words.iter().all(|w| w.start_ms <= w.end_ms));
        let got: Vec<String> = t.words.iter().map(|w| normalise_word(&w.text)).collect();
        for w in reference.split_whitespace() {
            total += 1;
            hit += usize::from(got.contains(&normalise_word(w)));
        }
    }
    assert!(total > 0);
    assert!(
        hit * 2 >= total,
        "only {hit}/{total} reference words recognised"
    );
}
