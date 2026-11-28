//! Rust evaluator vs `ml/intelligibility/fit.py` on the committed fixture:
//! the same features must give the same raw and calibrated scores.

use clearspeak_domain::IntelligibilityFeatures;
use clearspeak_intelligibility::IntelligibilityModel;
use serde::Deserialize;

#[derive(Deserialize)]
struct Row {
    utt: String,
    features: IntelligibilityFeatures,
    raw: f32,
    calibrated: f32,
}

#[derive(Deserialize)]
struct Fixture {
    rows: Vec<Row>,
}

#[test]
fn rust_matches_python_on_the_fixture() {
    let fx: Fixture =
        serde_json::from_str(include_str!("fixtures/parity.json")).expect("fixture parses");
    let m = IntelligibilityModel::shipped();
    assert!(fx.rows.len() >= 50, "fixture has {} rows", fx.rows.len());
    let (mut max_raw, mut max_cal) = (0f32, 0f32);
    for r in &fx.rows {
        let (raw, cal) = m.raw_and_calibrated(&r.features);
        max_raw = max_raw.max((raw - r.raw).abs());
        max_cal = max_cal.max((cal - r.calibrated).abs());
        assert!(
            (raw - r.raw).abs() < 1e-3 && (cal - r.calibrated).abs() < 1e-3,
            "{}: rust raw {raw} cal {cal}, python raw {} cal {}",
            r.utt,
            r.raw,
            r.calibrated
        );
        let s = m.score(&r.features);
        assert_eq!(s.score_0_100, cal.round() as u8);
        assert!(s.ci_low_0_100 <= s.score_0_100 && s.score_0_100 <= s.ci_high_0_100);
    }
    eprintln!(
        "parity: {} rows, max |raw diff| {max_raw:.2e}, max |calibrated diff| {max_cal:.2e}",
        fx.rows.len()
    );
}

#[test]
fn shipped_model_is_monotone_in_pronunciation() {
    let m = IntelligibilityModel::shipped();
    let base = IntelligibilityFeatures {
        phone_accuracy: 0.7,
        weighted_error_load: 0.2,
        word_accuracy: 0.7,
        stress_accuracy: Some(0.8),
        prosody_0_100: Some(70.0),
        speech_rate_wpm: Some(110.0),
        pause_ratio: Some(0.1),
        scored_ratio: 1.0,
        snr_db: 30.0,
    };
    let mut prev = f32::MIN;
    for i in 0..=20 {
        let a = i as f32 / 20.0;
        let f = IntelligibilityFeatures {
            phone_accuracy: a,
            word_accuracy: a,
            weighted_error_load: (1.0 - a) * 0.7,
            ..base
        };
        let (_, cal) = m.raw_and_calibrated(&f);
        assert!(
            cal >= prev - 1e-4,
            "score fell from {prev} to {cal} at accuracy {a}"
        );
        prev = cal;
    }
}
