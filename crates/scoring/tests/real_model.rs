//! Real-model tests, gated on `CLEARSPEAK_ML_DIR` (the Phase 0 `ml/` directory
//! with `models/A.onnx`, `data/cmudict.dict`, `data/speechocean762` and the
//! `.venv312` Python env). Without it the test prints a note and passes.
//!
//! ```text
//! CLEARSPEAK_ML_DIR=/path/to/ml cargo test -p clearspeak-scoring --release --test real_model -- --nocapture
//! ```
//! Optional: `PARITY_MODEL_PATH` for the two parity tests (default
//! `$CLEARSPEAK_ML_DIR/models/A.onnx`). It is not `MODEL_PATH`, because the
//! service `.env` points `MODEL_PATH` at the INT8 model while both Python
//! references run fp32; mixing them fails parity for a reason that is not an
//! engine bug (INT8 moves log-posteriors by about 0.4 nats and shifts CTC
//! boundaries). `MODEL_PATH` (same default) still drives the prosody test.
//! `LEXICON_PATH`, `CLEARSPEAK_PYTHON` (default `$CLEARSPEAK_ML_DIR/.venv312/bin/python`),
//! `PARITY_N` (default 20).
//!
//! 1. GOP parity: score the first N speechocean762 test clips against their
//!    canonical phones and compare every phone's GOP with
//!    `scripts/gop_parity.py` (the `gop_eval.py` pipeline in PyTorch). The mean
//!    absolute difference per phone must be below 0.05.
//! 2. gRPC: serve the real scorer and score one clip over the wire; the service
//!    runs `ScoringResult::validate` before answering.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use clearspeak_inference::{AcousticModel, ModelConfig};
use clearspeak_mdd::Classifier;
use clearspeak_proto::scoring::v1 as pb;
use clearspeak_scoring::{ScoreInput, Scorer, ScoringService, so762};
use clearspeak_speech::audio;
use clearspeak_speech::lexicon::Lexicon;

fn env_or(name: &str, default: PathBuf) -> PathBuf {
    std::env::var(name).map(PathBuf::from).unwrap_or(default)
}

#[test]
fn real_model_gop_parity_and_grpc() {
    let Ok(ml) = std::env::var("CLEARSPEAK_ML_DIR") else {
        eprintln!("CLEARSPEAK_ML_DIR not set; skipping the real-model test");
        return;
    };
    let ml = PathBuf::from(ml);
    let so = ml.join("data/speechocean762");
    let n: usize = std::env::var("PARITY_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    let mut cfg = ModelConfig::new(env_or("PARITY_MODEL_PATH", ml.join("models/A.onnx")));
    cfg.intra_threads = 4;
    let model = AcousticModel::load(&cfg).expect("load model");
    let lexicon = Lexicon::load_cmudict(&env_or("LEXICON_PATH", ml.join("data/cmudict.dict")))
        .expect("load lexicon");
    let scorer = Arc::new(
        Scorer::new(Box::new(model), lexicon, Classifier::threshold_baseline()).expect("scorer"),
    );

    // 1. Rust GOPs against the corpus phones.
    let utts = so762::load(&so, "test", n).expect("load so762");
    let mut rust: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for u in &utts {
        let samples = audio::decode_wav(&std::fs::read(&u.wav).unwrap()).unwrap();
        let r = scorer
            .score(&ScoreInput {
                attempt_id: Default::default(),
                samples,
                text: String::new(),
                expected: u.words.clone(),
                l1: None,
                ..Default::default()
            })
            .unwrap();
        r.validate().unwrap();
        rust.insert(
            u.id.clone(),
            r.words
                .iter()
                .flat_map(|w| &w.phones)
                .map(|p| p.gop)
                .collect(),
        );
    }
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let rust_json = tmp.join("gop_rust.json");
    let ref_json = tmp.join("gop_ref.json");
    std::fs::write(&rust_json, serde_json::to_string(&rust).unwrap()).unwrap();

    let py = env_or("CLEARSPEAK_PYTHON", ml.join(".venv312/bin/python"));
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/gop_parity.py");
    let st = Command::new(&py)
        .env("HF_HUB_OFFLINE", "1")
        .arg(&script)
        .arg("--so762")
        .arg(&so)
        .arg("--n")
        .arg(n.to_string())
        .arg("--out")
        .arg(&ref_json)
        .status()
        .expect("run python reference");
    assert!(st.success(), "python reference failed");

    let reference: BTreeMap<String, Vec<Option<f32>>> =
        serde_json::from_str(&std::fs::read_to_string(&ref_json).unwrap()).unwrap();
    let mut diffs = Vec::new();
    for (utt, r) in &reference {
        let got = &rust[utt];
        assert_eq!(got.len(), r.len(), "{utt}: phone count");
        for (a, b) in got.iter().zip(r) {
            if let Some(b) = b {
                diffs.push((a - b).abs());
            }
        }
    }
    let mean = diffs.iter().sum::<f32>() / diffs.len() as f32;
    let max = diffs.iter().copied().fold(0.0, f32::max);
    eprintln!(
        "GOP parity: {} clips, {} phones, mean |dGOP| {mean:.4}, max {max:.4}",
        reference.len(),
        diffs.len()
    );
    assert!(mean < 0.05, "mean abs GOP diff {mean} >= 0.05");

    // 2. gRPC with the real model.
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let incoming =
            tonic::transport::server::TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = incoming.local_addr().unwrap();
        tokio::spawn(
            tonic::transport::Server::builder()
                .add_service(ScoringService::new(scorer.clone(), None).into_server())
                .serve_with_incoming(incoming),
        );
        let mut client = pb::scoring_client::ScoringClient::connect(format!("http://{addr}"))
            .await
            .unwrap();
        let u = &utts[0];
        let bytes = std::fs::read(&u.wav).unwrap();
        let samples = audio::decode_wav(&bytes).unwrap();
        let pcm: Vec<u8> = samples
            .iter()
            .flat_map(|v| ((v * 32768.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes())
            .collect();
        let mut req = tonic::Request::new(pb::ScoreRequest {
            attempt_id: "0b8f7f0e-4a59-4f5e-9d3b-2f0d1b9a7c11".into(),
            audio: Some(pb::score_request::Audio::Pcm16Mono16k(pcm)),
            target_text: u.text.clone(),
            expected: vec![],
            l1: "zh".into(),
            target_accent: pb::Accent::Us as i32,
            reference_audio_key: String::new(),
            sentence_stress: vec![],
            strictness: None,
        });
        req.set_timeout(std::time::Duration::from_millis(1500));
        let r = client.score(req).await.expect("gRPC Score").into_inner();
        eprintln!(
            "gRPC Score {}: overall {}, {} words, model {}",
            u.id,
            r.overall_0_100,
            r.words.len(),
            r.model_version
        );
        assert_eq!(r.words.len(), u.words.len());
        assert!(r.overall_0_100 <= 100);
        let d = r.prosody_detail.expect("prosody_detail on the wire");
        assert_eq!(d.frame_ms, 20);
        assert!(!d.learner_f0_hz.is_empty() && !d.syllables.is_empty());
    });
}

/// 3. MDD feature parity: run the Rust pipeline with the committed classifier on
///    the first `MDD_PARITY_N` (default 50) so762 test clips, dump every phone's
///    `PhoneFeatures` and `p_error`, and have `ml/mdd/rust_parity.py` recompute
///    them in Python on the same ONNX model. The script fails if any feature or
///    p_error differs by more than 1e-3, any integer feature or flag differs, or
///    its independent tree walker disagrees with Rust by more than 1e-6.
#[test]
fn real_model_mdd_feature_parity() {
    let Ok(ml) = std::env::var("CLEARSPEAK_ML_DIR") else {
        eprintln!("CLEARSPEAK_ML_DIR not set; skipping the MDD parity test");
        return;
    };
    let ml = PathBuf::from(ml);
    let n: usize = std::env::var("MDD_PARITY_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut cfg = ModelConfig::new(env_or("PARITY_MODEL_PATH", ml.join("models/A.onnx")));
    cfg.intra_threads = 4;
    let model = AcousticModel::load(&cfg).expect("load model");
    let lexicon = Lexicon::load_cmudict(&env_or("LEXICON_PATH", ml.join("data/cmudict.dict")))
        .expect("load lexicon");
    let clf = Classifier::load(&repo.join("ml/mdd/model/mdd-gbdt-v2.json")).expect("classifier");
    let scorer = Scorer::new(Box::new(model), lexicon, clf).expect("scorer");
    let utts = so762::load(&ml.join("data/speechocean762"), "test", n).expect("load so762");
    let run = clearspeak_scoring::mdd_eval::run(&scorer, &utts, Some("zh")).expect("run");
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let rows = tmp.join("mdd_rows.jsonl");
    let text: String = run
        .rows
        .iter()
        .map(|r| serde_json::to_string(r).unwrap() + "\n")
        .collect();
    std::fs::write(&rows, text).unwrap();
    let py = env_or("CLEARSPEAK_PYTHON", ml.join(".venv312/bin/python"));
    let st = Command::new(&py)
        .current_dir(repo.join("ml/mdd"))
        .env("HF_HUB_OFFLINE", "1")
        .arg("rust_parity.py")
        .arg("--rows")
        .arg(&rows)
        .arg("--model")
        .arg("model/mdd-gbdt-v2.json")
        .status()
        .expect("run ml/mdd/rust_parity.py");
    assert!(st.success(), "MDD feature parity failed (see output above)");
}

/// Prosody on real clips (P2-ML-1): every clip with a polysyllabic word gets
/// stress verdicts, a `ProsodyScore` and a contour covering the clip, results
/// validate, the gRPC answer carries `prosody_detail`, and (in release builds)
/// prosody stays within its 30 ms budget per 4 s of audio at the median.
#[test]
fn real_model_prosody() {
    let Ok(ml) = std::env::var("CLEARSPEAK_ML_DIR") else {
        eprintln!("CLEARSPEAK_ML_DIR not set; skipping the real-model prosody test");
        return;
    };
    let ml = PathBuf::from(ml);
    let mut cfg = ModelConfig::new(env_or("MODEL_PATH", ml.join("models/A.onnx")));
    cfg.intra_threads = 4;
    let model = AcousticModel::load(&cfg).expect("load model");
    let lexicon = Lexicon::load_cmudict(&env_or("LEXICON_PATH", ml.join("data/cmudict.dict")))
        .expect("load lexicon");
    let scorer =
        Scorer::new(Box::new(model), lexicon, Classifier::threshold_baseline()).expect("scorer");
    let utts = so762::load(&ml.join("data/speechocean762"), "test", 20).expect("so762");
    let mut per4 = Vec::new();
    let mut stressed = 0;
    for u in &utts {
        let samples = audio::decode_wav(&std::fs::read(&u.wav).unwrap()).unwrap();
        let secs = samples.len() as f64 / 16_000.0;
        let contour_len = samples.len().div_ceil(160).div_ceil(2);
        let input = ScoreInput {
            samples,
            expected: u.words.clone(),
            ..Default::default()
        };
        let d = scorer.score_detailed(&input).unwrap();
        d.result.validate().unwrap();
        per4.push(d.timings.prosody.as_secs_f64() * 1000.0 * 4.0 / secs);
        let p = d.prosody.expect("prosody on");
        assert_eq!(
            p.detail.learner_f0_hz.len(),
            contour_len,
            "{}: one F0 value per 20 ms",
            u.id
        );
        assert!(
            p.detail.learner_f0_hz.iter().flatten().count() > 10,
            "{}: voiced frames",
            u.id
        );
        let multi = u.words.iter().any(|w| {
            let vowels = w
                .phones
                .iter()
                .filter(|p| p.ends_with(['0', '1', '2']))
                .count();
            vowels >= 2 && w.phones.iter().any(|p| p.ends_with('1'))
        });
        if multi {
            assert!(
                d.result.words.iter().any(|w| w.stress.is_some()),
                "{}",
                u.id
            );
            stressed += 1;
        }
        assert!(d.result.prosody.is_some(), "{}: prosody score", u.id);
    }
    per4.sort_by(f64::total_cmp);
    eprintln!(
        "prosody per 4 s: p50 {:.2} ms, max {:.2} ms; {stressed} clips with stress verdicts",
        per4[per4.len() / 2],
        per4[per4.len() - 1]
    );
    if !cfg!(debug_assertions) {
        assert!(per4[per4.len() / 2] < 30.0, "prosody p50 over budget");
    }
}

/// 4. int8 guard: the service serves `A.int8.onnx` (dynamic int8 quantization of
///    `A.onnx`) with the v3 classifier trained on its features. Score the first
///    `INT8_GUARD_N` (default 200, about 85 s in release) so762 test clips with
///    both files in Rust, the same classifier and strictness, and require the
///    per-phone GOP drift, the share of phones whose level changes and the number
///    of clips whose utterance check flips to stay under limits set from measured
///    values (2026-12-10, ae97896) with headroom. A failure means a new
///    quantization, model file or ONNX Runtime build moved the scorer: re-measure
///    the accuracy scorecard before shipping it.
#[test]
fn int8_vs_fp32_tolerance() {
    let Ok(ml) = std::env::var("CLEARSPEAK_ML_DIR") else {
        eprintln!("CLEARSPEAK_ML_DIR not set; skipping the int8 guard test");
        return;
    };
    // Measured on so762 test, v3 classifier, default strictness (clear):
    //   N=50:  mean |dGOP| 0.098, level changed 1.56%, utterance/phone-set changes 0
    //   N=200: mean |dGOP| 0.138, level changed 2.41%, utterance/phone-set changes 3
    //   N=500: mean |dGOP| 0.139, level changed 2.58%, utterance/phone-set changes 4
    // Limits are ~1.5x the N=200 values (the default N).
    const MAX_MEAN_ABS_DGOP: f32 = 0.20;
    const MAX_LEVEL_CHANGED_SHARE: f64 = 0.04;
    const MAX_UTTERANCE_CHECK_CHANGED: usize = 6;
    let ml = PathBuf::from(ml);
    let n: usize = std::env::var("INT8_GUARD_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let clf_path = repo.join("ml/mdd/model/mdd-gbdt-v3.json");
    let scorer = |file: &str| {
        let mut cfg = ModelConfig::new(ml.join("models").join(file));
        cfg.intra_threads = 4;
        let model = AcousticModel::load(&cfg).expect("load model");
        let lexicon = Lexicon::load_cmudict(&env_or("LEXICON_PATH", ml.join("data/cmudict.dict")))
            .expect("load lexicon");
        let clf = Classifier::load(&clf_path).expect("classifier");
        Scorer::new(Box::new(model), lexicon, clf).expect("scorer")
    };
    let (fp32, int8) = (scorer("A.onnx"), scorer("A.int8.onnx"));
    let utts = so762::load(&ml.join("data/speechocean762"), "test", n).expect("load so762");
    let (mut dgop, mut changed, mut phones, mut utt_changed) = (Vec::new(), 0usize, 0usize, 0usize);
    let mut transitions: BTreeMap<String, usize> = BTreeMap::new();
    for u in &utts {
        let samples = audio::decode_wav(&std::fs::read(&u.wav).unwrap()).unwrap();
        let input = ScoreInput {
            samples,
            expected: u.words.clone(),
            ..Default::default()
        };
        let (a, b) = (fp32.score(&input).unwrap(), int8.score(&input).unwrap());
        let pa: Vec<_> = a.words.iter().flat_map(|w| &w.phones).collect();
        let pb: Vec<_> = b.words.iter().flat_map(|w| &w.phones).collect();
        let status =
            |r: &clearspeak_domain::ScoringResult| r.utterance_check.as_ref().map(|c| c.status);
        if pa.len() != pb.len() || status(&a) != status(&b) {
            // The utterance check (on target / partial / off target) flipped or the
            // scored phone set differs, so the phones do not line up. Counted, not compared.
            eprintln!(
                "{}: utterance check {:?} -> {:?}, phones {} -> {}",
                u.id,
                status(&a),
                status(&b),
                pa.len(),
                pb.len()
            );
            utt_changed += 1;
            continue;
        }
        for (x, y) in pa.iter().zip(&pb) {
            phones += 1;
            dgop.push((x.gop - y.gop).abs());
            if x.level != y.level {
                changed += 1;
                *transitions
                    .entry(format!("{:?}->{:?}", x.level, y.level))
                    .or_default() += 1;
            }
        }
    }
    let mean = dgop.iter().sum::<f32>() / dgop.len().max(1) as f32;
    let max = dgop.iter().copied().fold(0.0, f32::max);
    let share = changed as f64 / phones.max(1) as f64;
    eprintln!(
        "int8 vs fp32: {} clips, {phones} phones, mean |dGOP| {mean:.4}, max {max:.4}, \
         level changed {changed} ({:.2}%), utterance check changed {utt_changed}, \
         fp32->int8 {transitions:?}",
        utts.len(),
        100.0 * share
    );
    assert!(
        utt_changed <= MAX_UTTERANCE_CHECK_CHANGED,
        "utterance check changed on {utt_changed} clips > {MAX_UTTERANCE_CHECK_CHANGED}"
    );
    assert!(
        mean < MAX_MEAN_ABS_DGOP,
        "mean |dGOP| {mean} >= {MAX_MEAN_ABS_DGOP}"
    );
    assert!(
        share < MAX_LEVEL_CHANGED_SHARE,
        "level changed on {share:.4} of phones >= {MAX_LEVEL_CHANGED_SHARE}"
    );
}
