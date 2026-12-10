//! Start-up guards: the golden-clip self-test and the classifier `feature_source` check.
//!
//! The real-model test at the bottom is gated on `CLEARSPEAK_ML_DIR` like `real_model.rs`.

use std::path::{Path, PathBuf};

use clearspeak_inference::{ModelConfig, sha256_hex};
use clearspeak_scoring::config::{
    Config, GoldenClip, GoldenSet, ProsodyChoice, SourceCheck, check_classifier_source,
    diff_golden, flag_overlap,
};

const INT8: &str = "A.int8.onnx+mdd-gbdt-p1-v2";
const FP32: &str = "A.onnx+mdd-gbdt-p1-v2";

fn golden() -> GoldenSet {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/expected.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn golden_files_are_complete_and_small() {
    let g = golden();
    for key in [INT8, FP32] {
        let e = g.get(key).unwrap_or_else(|| panic!("no entry for {key}"));
        assert_eq!(e.len(), 5, "{key}");
        let natives = e.values().filter(|c| c.kind == "native").count();
        assert_eq!(
            (natives, e.len() - natives),
            (2, 3),
            "{key}: 2 native + 3 error clips"
        );
        for (id, c) in e {
            let wav = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/golden/clips")
                .join(format!("{id}.wav"));
            let size = std::fs::metadata(&wav).unwrap().len();
            assert!(size < 200_000, "{id}.wav is {size} bytes");
            if c.kind == "native" {
                assert!(
                    c.flags.is_empty(),
                    "{key} {id}: native clip must have no flags"
                );
            } else {
                assert!(c.flags.len() >= 4, "{key} {id}: error clip must be flagged");
            }
        }
    }
}

#[test]
fn swapping_int8_and_fp32_verdicts_is_detected() {
    let g = golden();
    assert!(diff_golden(&g[INT8], &g[INT8]).is_empty());
    assert!(diff_golden(&g[FP32], &g[FP32]).is_empty());
    let d = diff_golden(&g[INT8], &g[FP32]);
    assert!(!d.is_empty(), "INT8 verdicts must not pass as fp32 ones");
}

#[test]
fn an_extra_flag_on_a_native_clip_or_a_big_score_change_fails() {
    let g = golden();
    let want = &g[INT8];
    let mut got = want.clone();
    let native = got.values_mut().find(|c| c.kind == "native").unwrap();
    native.flags.push("0.0:B:substitution".into());
    assert!(!diff_golden(want, &got).is_empty());
    let mut got = want.clone();
    let c: &mut GoldenClip = got.values_mut().find(|c| c.kind == "errors").unwrap();
    c.overall = c.overall.saturating_add(10);
    assert!(!diff_golden(want, &got).is_empty());
    let mut missing = want.clone();
    missing.remove("069020075");
    assert!(!diff_golden(want, &missing).is_empty());
}

#[test]
fn error_type_flips_on_borderline_phones_are_tolerated() {
    let a: Vec<String> = vec!["0.0:SH:deletion".into(), "0.1:IY:deletion".into()];
    let b: Vec<String> = vec!["0.0:SH:substitution".into(), "0.1:IY:deletion".into()];
    assert!((flag_overlap(&a, &b) - 1.0).abs() < 1e-9);
    assert!(flag_overlap(&a, &[]) < 0.1);
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cs-selftest-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn classifier_with(dir: &Path, feature_source: Option<serde_json::Value>) -> PathBuf {
    let mut v = serde_json::json!({"format": "clearspeak-mdd-gbdt-v3", "version": "test"});
    if let Some(f) = feature_source {
        v["feature_source"] = f;
    }
    let p = dir.join("classifier.json");
    std::fs::write(&p, v.to_string()).unwrap();
    p
}

#[test]
fn classifier_feature_source_must_match_the_served_model() {
    let dir = scratch("source");
    let model = dir.join("A.int8.onnx");
    std::fs::write(&model, b"pretend weights").unwrap();
    let sha = sha256_hex(b"pretend weights");

    let ok = classifier_with(
        &dir,
        Some(serde_json::json!({"model_file": "A.int8.onnx", "sha256": sha})),
    );
    assert_eq!(
        check_classifier_source(&ok, &model).unwrap(),
        SourceCheck::Match
    );

    // v3 files use the `model` key.
    let v3_key = classifier_with(
        &dir,
        Some(serde_json::json!({"model": "A.int8.onnx", "sha256": sha})),
    );
    assert_eq!(
        check_classifier_source(&v3_key, &model).unwrap(),
        SourceCheck::Match
    );

    // A declared hash is authoritative: the same bytes under another name
    // (deployments mount the model as `model.onnx`) are accepted.
    let renamed = classifier_with(
        &dir,
        Some(serde_json::json!({"model": "A.onnx", "sha256": sha})),
    );
    assert_eq!(
        check_classifier_source(&renamed, &model).unwrap(),
        SourceCheck::Match
    );

    // Without a hash, the name must match.
    let other_file = classifier_with(&dir, Some(serde_json::json!({"model": "A.onnx"})));
    let e = check_classifier_source(&other_file, &model)
        .unwrap_err()
        .to_string();
    assert!(e.contains("A.onnx") && e.contains("A.int8.onnx"), "{e}");

    // A different hash fails, and the message names the declared training file.
    let other_hash = classifier_with(
        &dir,
        Some(serde_json::json!({"model": "A.onnx", "sha256": sha256_hex(b"other")})),
    );
    let e = check_classifier_source(&other_hash, &model)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("sha256") && e.contains("features from A.onnx"),
        "{e}"
    );

    let none = classifier_with(&dir, None);
    assert_eq!(
        check_classifier_source(&none, &model).unwrap(),
        SourceCheck::NotDeclared
    );
    assert_eq!(
        check_classifier_source(&dir.join("missing.json"), &model).unwrap(),
        SourceCheck::Unreadable
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_mismatched_classifier_refuses_to_start() {
    let dir = scratch("refuse");
    let model = dir.join("A.int8.onnx");
    std::fs::write(&model, b"pretend weights").unwrap();
    let classifier = classifier_with(
        &dir,
        Some(serde_json::json!({"model_file": "A.onnx", "sha256": sha256_hex(b"fp32")})),
    );
    let cfg = Config {
        model: ModelConfig::new(&model),
        lexicon: dir.join("no-lexicon"),
        mdd_model: Some(classifier),
        grpc_addr: "127.0.0.1:0".parse().unwrap(),
        audio_dir: None,
        prosody: ProsodyChoice::Off,
    };
    let Err(e) = cfg.build_scorer() else {
        panic!("a mismatched classifier must refuse to start");
    };
    let e = e.to_string();
    assert!(
        e.contains("trained on") && e.contains("A.onnx"),
        "unexpected error: {e}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// With the real model: `build_scorer` runs the self-test (default on) and must pass.
#[test]
fn real_model_passes_the_self_test() {
    let Ok(ml) = std::env::var("CLEARSPEAK_ML_DIR") else {
        eprintln!("CLEARSPEAK_ML_DIR not set; skipping the real-model self-test");
        return;
    };
    let ml = PathBuf::from(ml);
    let path = std::env::var("MODEL_PATH").map_or_else(|_| ml.join("models/A.onnx"), PathBuf::from);
    let lexicon =
        std::env::var("LEXICON_PATH").map_or_else(|_| ml.join("data/cmudict.dict"), PathBuf::from);
    let cfg = Config {
        model: ModelConfig::new(path),
        lexicon,
        mdd_model: clearspeak_scoring::config::default_mdd_model(),
        grpc_addr: "127.0.0.1:0".parse().unwrap(),
        audio_dir: None,
        prosody: ProsodyChoice::Builtin,
    };
    cfg.build_scorer()
        .expect("the served pair must pass the self-test");
}
