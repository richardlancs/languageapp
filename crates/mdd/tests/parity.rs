//! Parity with the Python training code: `crates/mdd/tests/fixtures/parity.json` holds
//! speechocean762 test phones and the predictions `ml/mdd/train.py` made for them with
//! the committed model `ml/mdd/model/mdd-gbdt-v1.json`.

use std::path::PathBuf;

use clearspeak_domain::{PhoneLevel, Phoneme, Strictness};
use clearspeak_mdd::{Classifier, FreeFeatures, PhoneFeatures, SegmentFeatures};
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

#[derive(Deserialize)]
struct FixtureV2 {
    model: String,
    threshold: f64,
    utterances: Vec<UttV2>,
}

#[derive(Deserialize)]
struct UttV2 {
    l1: Option<String>,
    rows: Vec<RowV2>,
}

#[derive(Deserialize)]
struct RowV2 {
    #[serde(flatten)]
    base: RowBase,
    deletion_delta: f32,
    sub_delta: f32,
    sub_best: Option<String>,
    blank_mean: f32,
    window_expected_peak: f32,
    raw: f64,
    p_error: f64,
}

#[derive(Deserialize)]
struct RowBase {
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
}

/// The v2 model (segment + context features) against `train.py --v2`'s
/// predictions on whole so762 test utterances.
#[test]
fn rust_matches_python_predictions_v2() {
    let fx: FixtureV2 = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/parity_v2.json")).expect("fixture"),
    )
    .expect("parse fixture");
    let clf = Classifier::load(&root().join("../..").join(&fx.model)).expect("load v2 model");
    assert!(clf.uses_segment_features());
    assert!((f64::from(clf.threshold().unwrap()) - fx.threshold).abs() < 1e-6);
    let (mut max_raw, mut max_p, mut n) = (0f64, 0f64, 0);
    for u in &fx.utterances {
        let feats: Vec<PhoneFeatures> = u
            .rows
            .iter()
            .map(|r| {
                let b = &r.base;
                PhoneFeatures {
                    expected: phone(&b.expected),
                    prev: b.prev.as_deref().map(phone),
                    next: b.next.as_deref().map(phone),
                    gop: b.gop,
                    mean_log_posteriors: b.mlp.clone().try_into().expect("39 values"),
                    duration_ms: b.duration_ms,
                    frames: b.frames,
                    index_in_word: b.index_in_word,
                    word_len: b.word_len,
                    stress: b.stress,
                }
            })
            .collect();
        let seg: Vec<SegmentFeatures> = u
            .rows
            .iter()
            .map(|r| SegmentFeatures {
                deletion_delta: r.deletion_delta,
                sub_delta: r.sub_delta,
                sub_best: r.sub_best.as_deref().map(phone),
                blank_mean: r.blank_mean,
                window_expected_peak: r.window_expected_peak,
            })
            .collect();
        let l1 = u.l1.as_deref();
        let raw = clf
            .raw_scores_utterance(&feats, Some(&seg), l1)
            .expect("trained");
        let v = clf.classify_utterance(&feats, Some(&seg), l1);
        for ((r, raw), v) in u.rows.iter().zip(raw).zip(v) {
            max_raw = max_raw.max((raw - r.raw).abs());
            max_p = max_p.max((f64::from(v.p_error) - r.p_error).abs());
            n += 1;
        }
    }
    println!("v2: {n} rows, max |raw diff| = {max_raw:e}, max |p diff| = {max_p:e}");
    assert!(n >= 200);
    assert!(max_raw < 1e-4, "raw score diff {max_raw}");
    assert!(max_p < 1e-4, "p_error diff {max_p}");
}

#[derive(Deserialize)]
struct FixtureV3 {
    model: String,
    utterances: Vec<UttV3>,
}

#[derive(Deserialize)]
struct UttV3 {
    l1: Option<String>,
    rows: Vec<RowV3>,
}

#[derive(Deserialize)]
struct RowV3 {
    #[serde(flatten)]
    base: RowBase,
    deletion_delta: f32,
    sub_delta: f32,
    sub_best: Option<String>,
    blank_mean: f32,
    window_expected_peak: f32,
    free: Option<FreeRow>,
    raw_accented: f64,
    p_accented: f64,
    raw_wrong: f64,
    p_wrong: f64,
    confidence: f64,
    /// Level per strictness, as `train_v3.py::decide` gave it.
    levels: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct FreeRow {
    word_lr: f32,
    #[serde(rename = "match")]
    matched: bool,
    post: f32,
    ins_adj: bool,
}

fn level_name(l: PhoneLevel) -> &'static str {
    match l {
        PhoneLevel::Native => "native",
        PhoneLevel::Accented => "accented",
        PhoneLevel::Wrong => "wrong",
        PhoneLevel::Unjudged => "unjudged",
    }
}

/// The v3 model (two heads, three levels) against `train_v3.py`'s predictions
/// on whole so762 test utterances: both raw scores, both calibrated
/// probabilities, the confidence and the level at every strictness.
#[test]
fn rust_matches_python_predictions_v3() {
    let fx: FixtureV3 = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/parity_v3.json")).expect("fixture"),
    )
    .expect("parse fixture");
    let clf = Classifier::load(&root().join("../..").join(&fx.model)).expect("load v3 model");
    assert!(clf.is_three_level());
    assert!(clf.uses_segment_features());
    let fs = clf.feature_source().expect("v3 has a feature source");
    assert_eq!(fs.model, "A.int8.onnx");
    clf.check_feature_source("/somewhere/A.int8.onnx", &fs.sha256.to_uppercase())
        .expect("same model passes");
    assert!(clf.check_feature_source("A.onnx", &fs.sha256).is_err());
    assert!(
        clf.check_feature_source("A.int8.onnx", &"0".repeat(64))
            .is_err()
    );
    let strict = [
        ("intelligible", Strictness::Intelligible),
        ("clear", Strictness::Clear),
        ("near_native", Strictness::NearNative),
    ];
    let (mut max_raw, mut max_p, mut max_c, mut n, mut flagged) = (0f64, 0f64, 0f64, 0, 0);
    for u in &fx.utterances {
        let feats: Vec<PhoneFeatures> = u
            .rows
            .iter()
            .map(|r| {
                let b = &r.base;
                PhoneFeatures {
                    expected: phone(&b.expected),
                    prev: b.prev.as_deref().map(phone),
                    next: b.next.as_deref().map(phone),
                    gop: b.gop,
                    mean_log_posteriors: b.mlp.clone().try_into().expect("39 values"),
                    duration_ms: b.duration_ms,
                    frames: b.frames,
                    index_in_word: b.index_in_word,
                    word_len: b.word_len,
                    stress: b.stress,
                }
            })
            .collect();
        let seg: Vec<SegmentFeatures> = u
            .rows
            .iter()
            .map(|r| SegmentFeatures {
                deletion_delta: r.deletion_delta,
                sub_delta: r.sub_delta,
                sub_best: r.sub_best.as_deref().map(phone),
                blank_mean: r.blank_mean,
                window_expected_peak: r.window_expected_peak,
            })
            .collect();
        let free: Option<Vec<FreeFeatures>> = u
            .rows
            .iter()
            .map(|r| {
                r.free.as_ref().map(|f| FreeFeatures {
                    word_lr_per_frame: f.word_lr,
                    free_match: f.matched,
                    free_posterior: f.post,
                    insertion_adjacent: f.ins_adj,
                })
            })
            .collect();
        assert_eq!(free.is_some(), clf.uses_free_features());
        let free = free.as_deref();
        let l1 = u.l1.as_deref();
        let raw = clf
            .raw_scores_levels(&feats, Some(&seg), free, l1)
            .expect("v3");
        for (key, s) in strict {
            let t = clf.level_thresholds(s).expect("v3");
            let v = clf.classify_levels_free(&feats, Some(&seg), free, l1, s);
            for ((r, f), v) in u.rows.iter().zip(&feats).zip(&v) {
                // Skip rows that sit on a decision boundary (float noise could flip them).
                let near = |p: f64, t: f64| (p - t).abs() < 1e-6;
                if near(r.p_wrong, t.wrong)
                    || near(r.p_accented, t.accented)
                    || near(r.confidence, t.unjudged_below)
                {
                    continue;
                }
                assert_eq!(
                    level_name(v.level),
                    r.levels[key],
                    "{key} {:?}",
                    r.base.expected
                );
                assert_eq!(v.error.is_some(), v.level == PhoneLevel::Wrong);
                if v.level != PhoneLevel::Wrong {
                    assert_eq!(v.recognized, Some(f.expected));
                } else {
                    flagged += 1;
                }
            }
        }
        let v = clf.classify_levels_free(&feats, Some(&seg), free, l1, Strictness::Clear);
        for ((r, (ra, rw)), v) in u.rows.iter().zip(raw).zip(v) {
            max_raw = max_raw
                .max((ra - r.raw_accented).abs())
                .max((rw - r.raw_wrong).abs());
            max_p = max_p
                .max((f64::from(v.p_accented) - r.p_accented).abs())
                .max((f64::from(v.p_wrong) - r.p_wrong).abs());
            max_c = max_c.max((f64::from(v.confidence) - r.confidence).abs());
            n += 1;
        }
        // The pre-5A API still works on a v3 model: the wrong head at the clear
        // threshold (free-decode columns NaN, so only comparable without them).
        let old = clf.classify_utterance(&feats, Some(&seg), l1);
        assert_eq!(old.len(), feats.len());
        if !clf.uses_free_features() {
            for (o, r) in old.iter().zip(&u.rows) {
                assert!((f64::from(o.p_error) - r.p_wrong).abs() < 1e-4);
            }
        }
    }
    println!(
        "v3: {n} rows, max |raw diff| = {max_raw:e}, max |p diff| = {max_p:e}, \
         max |confidence diff| = {max_c:e}, {flagged} wrong verdicts checked"
    );
    assert!(n >= 200);
    assert!(flagged > 0);
    assert!(max_raw < 1e-4, "raw score diff {max_raw}");
    assert!(max_p < 1e-4, "p diff {max_p}");
    assert!(max_c < 1e-4, "confidence diff {max_c}");
}

/// A v2 model has no feature source and maps onto two levels only.
#[test]
fn v2_model_through_level_api() {
    let clf = Classifier::load(&root().join("../../ml/mdd/model/mdd-gbdt-v2.json")).expect("v2");
    assert!(!clf.is_three_level());
    assert!(clf.feature_source().is_none());
    assert!(
        clf.check_feature_source("A.int8.onnx", &"0".repeat(64))
            .is_err()
    );
    assert!(clf.level_thresholds(Strictness::Clear).is_none());
}
