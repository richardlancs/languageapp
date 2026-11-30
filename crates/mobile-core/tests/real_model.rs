//! Real-model parity with the server scorer, gated on `CLEARSPEAK_ML_DIR`
//! (the Phase 0 `ml/` directory with `data/speechocean762`). Without it the
//! test prints a note and passes.
//!
//! ```text
//! set -a; . ./.env; set +a
//! cargo test -p clearspeak-mobile-core --release --test real_model -- --nocapture
//! ```
//!
//! `MODEL_PATH` (default `$CLEARSPEAK_ML_DIR/models/A.int8.onnx`) is the
//! model both sides load; `LEXICON_PATH` (default
//! `$CLEARSPEAK_ML_DIR/data/cmudict.dict`); `MOBILE_PARITY_N` clips (default 20);
//! `MOBILE_THREADS` intra-op threads (default 4); `MDD_MODEL_PATH` the
//! classifier (default `ml/mdd/model/mdd-gbdt-v2.json`, relative to the repo).
//!
//! For each speechocean762 test clip, the server path is the api-gateway's
//! `clearspeak_audio::normalise` of the WAV file followed by
//! `clearspeak_scoring::Scorer` (prosody off; the phone has none); the
//! device path is `MobileCore::score_offline` on the clip's raw PCM16 with the
//! same canonical phones as a pack item. Both use the same classifier with L1
//! `zh` and the default strictness. Every phone's expected phone, span, GOP,
//! score, verdict and confidence, and every word and overall score, must match.
//! Timings (model load, per-clip scoring, real-time factor) are printed.

#![cfg(feature = "onnx")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clearspeak_inference::{AcousticModel, ModelConfig};
use clearspeak_mdd::Classifier;
use clearspeak_mobile_core::{MobileCore, MobileCoreConfig, OnnxModel, Verdict};
use clearspeak_scoring::{ScoreInput, Scorer, so762};
use clearspeak_speech::lexicon::Lexicon;

fn env_path(name: &str, default: PathBuf) -> PathBuf {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(default)
}

fn env_num(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// The `data` chunk of a 16-bit PCM WAV file.
fn wav_pcm(bytes: &[u8]) -> Vec<u8> {
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let len = u32::from_le_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
        if id == b"data" {
            return bytes[i + 8..(i + 8 + len).min(bytes.len())].to_vec();
        }
        i += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

#[test]
fn real_model_parity_with_server_scorer() {
    let Some(ml) = std::env::var("CLEARSPEAK_ML_DIR")
        .ok()
        .filter(|v| !v.is_empty())
    else {
        eprintln!("CLEARSPEAK_ML_DIR not set; skipping the mobile real-model parity test");
        return;
    };
    let ml = PathBuf::from(ml);
    let model_path = env_path("MODEL_PATH", ml.join("models/A.int8.onnx"));
    let lexicon_path = env_path("LEXICON_PATH", ml.join("data/cmudict.dict"));
    let n = env_num("MOBILE_PARITY_N", 20);
    let threads = env_num("MOBILE_THREADS", 4);
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    // `MDD_MODEL_PATH` (relative to the repo root) picks the classifier; v2 by default.
    let mdd = repo.join(
        std::env::var("MDD_MODEL_PATH")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "ml/mdd/model/mdd-gbdt-v2.json".into()),
    );
    let model_bytes = std::fs::metadata(&model_path).map(|m| m.len()).unwrap_or(0);

    // Server scorer.
    let mut cfg = ModelConfig::new(&model_path);
    cfg.intra_threads = threads;
    let server_model = AcousticModel::load(&cfg).expect("load server model");
    let lexicon = Lexicon::load_cmudict(&lexicon_path).expect("lexicon");
    let server = Scorer::new(
        Box::new(server_model),
        lexicon,
        Classifier::load(&mdd).expect("classifier"),
    )
    .expect("scorer")
    .with_prosody(None);

    // Device core with the same model through the `LocalModel` seam.
    let t = Instant::now();
    let model = OnnxModel::load(
        &model_path.display().to_string(),
        None,
        None,
        threads as u32,
    )
    .expect("load OnnxModel");
    let load_ms = t.elapsed().as_secs_f64() * 1000.0;
    let core = MobileCore::with_model(
        MobileCoreConfig {
            content_dir: repo.join("content").display().to_string(),
            model_path: None,
            model_vocab_path: None,
            model_version: None,
            mdd_model_path: Some(mdd.display().to_string()),
            lexicon_path: None,
            l1: Some("zh".into()),
            accent: "us".into(),
            threads: threads as u32,
        },
        Arc::new(model),
    )
    .expect("core");

    let utts = so762::load(&ml.join("data/speechocean762"), "test", n).expect("so762");
    let items: Vec<serde_json::Value> = utts
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let text: Vec<&str> = u.words.iter().map(|w| w.text.as_str()).collect();
            serde_json::json!({
                "id": format!("00000000-0000-4000-8000-{i:012}"),
                "content_id": format!("so762-{}", u.id),
                "type": "sentence",
                "text": text.join(" "),
                "phones": u.words.iter().map(|w| w.phones.join(" ")).collect::<Vec<_>>().join(" "),
                "skills": ["phone:TH"], "primary_skill": null, "level": "B1", "l1_tags": [],
                "words": u.words.iter().map(|w| serde_json::json!({
                    "word": w.text, "us": w.phones.join(" "),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let manifest = serde_json::json!({
        "pack_id": "so762-parity", "version": 1, "items": items, "audio": [],
    });
    core.load_pack(manifest.to_string(), ".".into())
        .expect("load pack");

    let (mut phones, mut same_verdict, mut max_dgop, mut max_dconf) = (0usize, 0usize, 0f32, 0f32);
    let (mut device_ms, mut server_ms, mut rtf) = (Vec::new(), Vec::new(), Vec::new());
    for (i, u) in utts.iter().enumerate() {
        let wav = std::fs::read(&u.wav).unwrap();
        let norm =
            clearspeak_audio::normalise(&wav, "audio/wav", &clearspeak_audio::Limits::default())
                .expect("normalise");
        let secs = norm.samples.len() as f64 / 16_000.0;
        let t = Instant::now();
        let s = server
            .score(&ScoreInput {
                samples: norm.samples,
                text: items[i]["text"].as_str().unwrap().to_owned(),
                expected: u.words.clone(),
                l1: Some("zh".into()),
                ..Default::default()
            })
            .expect("server score");
        server_ms.push(t.elapsed().as_secs_f64() * 1000.0);

        let t = Instant::now();
        let d = core
            .score_offline(items[i]["id"].as_str().unwrap().to_owned(), wav_pcm(&wav))
            .expect("device score");
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        device_ms.push(ms);
        rtf.push(ms / 1000.0 / secs);

        assert!(d.first_pass);
        assert_eq!(d.model_version, s.model_version, "{}", u.id);
        assert_eq!(d.overall_0_100, s.overall_0_100, "{}: overall", u.id);
        assert_eq!(d.words.len(), s.words.len(), "{}: words", u.id);
        for (dw, sw) in d.words.iter().zip(&s.words) {
            assert_eq!(dw.score_0_100, sw.score_0_100, "{}: word {}", u.id, sw.text);
        }
        let sp: Vec<_> = s.words.iter().flat_map(|w| &w.phones).collect();
        assert_eq!(d.phones.len(), sp.len(), "{}: phones", u.id);
        for (dp, sp) in d.phones.iter().zip(sp) {
            phones += 1;
            assert_eq!(dp.expected, sp.expected.to_string());
            assert_eq!(
                (dp.start_ms, dp.end_ms),
                (sp.start_ms, sp.end_ms),
                "{}",
                u.id
            );
            assert_eq!(dp.score_0_100, sp.score_0_100, "{}: {}", u.id, dp.expected);
            max_dgop = max_dgop.max((dp.gop - sp.gop).abs());
            max_dconf = max_dconf.max((dp.confidence - sp.confidence).abs());
            let sv = match sp.error {
                None => Verdict::Correct,
                Some(clearspeak_domain::PhoneError::Substitution) => Verdict::Substitution,
                Some(clearspeak_domain::PhoneError::Deletion) => Verdict::Deletion,
                Some(clearspeak_domain::PhoneError::Insertion) => Verdict::Insertion,
                Some(clearspeak_domain::PhoneError::Distortion) => Verdict::Distortion,
            };
            if dp.verdict == sv && dp.recognized == sp.recognized.map(|p| p.to_string()) {
                same_verdict += 1;
            }
        }
    }
    let audio_s: f64 = rtf
        .iter()
        .zip(&device_ms)
        .map(|(r, ms)| ms / 1000.0 / r)
        .sum();
    eprintln!(
        "mobile parity: {} clips ({audio_s:.1} s of trimmed audio), {phones} phones, \
         verdict+recognized agreement {same_verdict}/{phones}, max |dGOP| {max_dgop:.2e}, \
         max |dconf| {max_dconf:.2e}",
        utts.len()
    );
    eprintln!(
        "model {} ({:.1} MB), {threads} threads: load {load_ms:.0} ms; device score p50 {:.0} ms, \
         p90 {:.0} ms; server score p50 {:.0} ms; device RTF p50 {:.3}, max {:.3}",
        model_path.file_name().unwrap().to_string_lossy(),
        model_bytes as f64 / 1e6,
        pct(&mut device_ms.clone(), 0.5),
        pct(&mut device_ms.clone(), 0.9),
        pct(&mut server_ms.clone(), 0.5),
        pct(&mut rtf.clone(), 0.5),
        pct(&mut rtf.clone(), 1.0),
    );
    assert_eq!(same_verdict, phones, "verdicts differ");
    assert!(max_dgop < 1e-4, "GOP differs by {max_dgop}");
    assert!(max_dconf < 1e-4, "confidence differs by {max_dconf}");
}
