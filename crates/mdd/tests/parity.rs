//! Parity with the Python training code: `crates/mdd/tests/fixtures/parity.json` holds
//! speechocean762 test phones and the predictions `ml/mdd/train.py` made for them with
//! the committed model `ml/mdd/model/mdd-gbdt-v1.json`.

use std::path::PathBuf;

use clearspeak_domain::Phoneme;
use clearspeak_mdd::{Classifier, PhoneFeatures};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    threshold: f64,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    expected: String,
    prev: Option<String>,
    next: Option<String>,
    gop: f32,
    mlp: Vec<f32>,
    duration_ms: u32,
    frames: u32,
    index_in_word: u8,
    word_len: u8,
    stress: Option<u8>,
    l1: Option<String>,
    raw: f64,
    p_error: f64,
    flagged: bool,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn phone(s: &str) -> Phoneme {
    s.parse().expect("phone")
}

#[test]
fn rust_matches_python_predictions() {
    let model = root().join("../../ml/mdd/model/mdd-gbdt-v1.json");
    let clf = Classifier::load(&model).expect("load model");
    let fx: Fixture = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/parity.json")).expect("fixture"),
    )
    .expect("parse fixture");
    assert!(fx.rows.len() >= 200);
    let thr = f64::from(clf.threshold().expect("trained"));
    assert!((thr - fx.threshold).abs() < 1e-6);
    let (mut max_raw, mut max_p) = (0f64, 0f64);
    for r in &fx.rows {
        let f = PhoneFeatures {
            expected: phone(&r.expected),
            prev: r.prev.as_deref().map(phone),
            next: r.next.as_deref().map(phone),
            gop: r.gop,
            mean_log_posteriors: r.mlp.clone().try_into().expect("39 values"),
            duration_ms: r.duration_ms,
            frames: r.frames,
            index_in_word: r.index_in_word,
            word_len: r.word_len,
            stress: r.stress,
        };
        let l1 = r.l1.as_deref();
        let raw = clf.raw_score(&f, l1).expect("trained");
        let v = clf.classify(&f, l1);
        max_raw = max_raw.max((raw - r.raw).abs());
        max_p = max_p.max((f64::from(v.p_error) - r.p_error).abs());
        if (r.p_error - fx.threshold).abs() > 1e-5 {
            assert_eq!(v.error.is_some(), r.flagged, "row {:?}", r.expected);
        }
    }
    println!("max |raw diff| = {max_raw:e}, max |p diff| = {max_p:e}");
    assert!(max_raw < 1e-4, "raw score diff {max_raw}");
    assert!(max_p < 1e-4, "p_error diff {max_p}");
}

#[test]
fn load_rejects_garbage() {
    assert!(Classifier::from_json("{}").is_err());
    let missing = root().join("does-not-exist.json");
    assert!(matches!(
        Classifier::load(&missing),
        Err(clearspeak_mdd::MddError::Io { .. })
    ));
}
