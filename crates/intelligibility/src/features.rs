//! Feature extraction: [`ScoringResult`] / [`FreeSpeechResult`] to
//! [`IntelligibilityFeatures`].
//!
//! Both extractors share one definition so that a model fitted on read speech
//! (speechocean762) sees the same quantities on free speech:
//!
//! * `phone_accuracy`: share of phones whose verdict is "no error".
//! * `weighted_error_load`: sum over erroneous phones of the expected phone's
//!   functional load (`content/skills.yaml`, 1 to 5, divided by 5), over all phones.
//! * `word_accuracy`: share of words with `score_0_100 >= 60`.
//! * `stress_accuracy`: share of polysyllabic words whose stress verdict is
//!   correct (only words with a stress result); `None` without any.
//! * `prosody_0_100`: `ProsodyScore.score_0_100`.
//! * `speech_rate_wpm`: words over the time from the first word start to the
//!   last word end, per minute (read speech too).
//! * `pause_ratio`: inter-word gaps of at least [`PAUSE_MIN_MS`] over the same span.
//! * `scored_ratio`: 1.0 for read speech, `scored_word_ratio` for free speech.
//! * `snr_db`: `AudioQuality.snr_db`.

use clearspeak_domain::{
    FreeSpeechResult, IntelligibilityFeatures, Phoneme, ProsodyScore, ScoringResult, WordScore,
};

/// Word score at or above which a word counts as accurate.
pub const WORD_OK_MIN: u8 = 60;
/// Shortest inter-word gap counted as a pause, ms (the `FluencyMetrics` rule).
pub const PAUSE_MIN_MS: u32 = 250;

/// Functional load (1 to 5) of a phoneme, from `content/skills.yaml` v1.1.0
/// (`phone:<X>` rows; provisional values after Brown 1988).
pub fn functional_load(p: Phoneme) -> u8 {
    use Phoneme::*;
    match p {
        Ae | D | Eh | Ih | Iy | L | N | R | S | T | Th | V | W | Z => 5,
        Dh | Oy | Uh | Zh => 2,
        _ => 3,
    }
}

/// Features of a read-speech result.
pub fn features_from_read(r: &ScoringResult) -> IntelligibilityFeatures {
    let words: Vec<&WordScore> = r.words.iter().collect();
    build(&words, r.prosody.as_ref(), 1.0, r.audio_quality.snr_db)
}

/// Features of a free-speech result (only the scored words count for the
/// pronunciation features; timing uses every recognised word).
pub fn features_from_free(r: &FreeSpeechResult) -> IntelligibilityFeatures {
    let scored: Vec<&WordScore> = r.words.iter().filter_map(|w| w.score.as_ref()).collect();
    let mut f = build(
        &scored,
        r.prosody.as_ref(),
        r.scored_word_ratio.clamp(0.0, 1.0),
        r.audio_quality.snr_db,
    );
    let spans: Vec<(u32, u32)> = r.words.iter().map(|w| (w.start_ms, w.end_ms)).collect();
    let (rate, pause) = timing(&spans);
    f.speech_rate_wpm = rate;
    f.pause_ratio = pause;
    f
}

fn build(
    words: &[&WordScore],
    prosody: Option<&ProsodyScore>,
    scored_ratio: f32,
    snr_db: f32,
) -> IntelligibilityFeatures {
    let (mut n, mut ok, mut load) = (0u32, 0u32, 0f32);
    for p in words.iter().flat_map(|w| &w.phones) {
        n += 1;
        match p.error {
            None => ok += 1,
            Some(_) => load += f32::from(functional_load(p.expected)) / 5.0,
        }
    }
    let share = |a: u32, b: u32| if b == 0 { 0.0 } else { a as f32 / b as f32 };
    let words_ok = words
        .iter()
        .filter(|w| w.score_0_100 >= WORD_OK_MIN)
        .count() as u32;
    let stress: Vec<bool> = words
        .iter()
        .filter_map(|w| w.stress.map(|s| s.correct))
        .collect();
    let stress_ok = stress.iter().filter(|c| **c).count() as u32;
    let spans: Vec<(u32, u32)> = words.iter().map(|w| (w.start_ms, w.end_ms)).collect();
    let (speech_rate_wpm, pause_ratio) = timing(&spans);
    IntelligibilityFeatures {
        phone_accuracy: share(ok, n),
        weighted_error_load: if n == 0 { 0.0 } else { load / n as f32 },
        word_accuracy: share(words_ok, words.len() as u32),
        stress_accuracy: (!stress.is_empty()).then(|| share(stress_ok, stress.len() as u32)),
        prosody_0_100: prosody.map(|p| f32::from(p.score_0_100)),
        speech_rate_wpm,
        pause_ratio,
        scored_ratio,
        snr_db,
    }
}

/// `(words per minute, pause ratio)` over word spans in time order; `None`
/// with fewer than two words or a zero-length span.
fn timing(spans: &[(u32, u32)]) -> (Option<f32>, Option<f32>) {
    if spans.len() < 2 {
        return (None, None);
    }
    let start = spans.iter().map(|s| s.0).min().unwrap_or(0);
    let end = spans.iter().map(|s| s.1).max().unwrap_or(0);
    if end <= start {
        return (None, None);
    }
    let total = (end - start) as f32;
    let pauses: u32 = spans
        .windows(2)
        .map(|w| w[1].0.saturating_sub(w[0].1))
        .filter(|g| *g >= PAUSE_MIN_MS)
        .sum();
    (
        Some(spans.len() as f32 * 60_000.0 / total),
        Some((pauses as f32 / total).clamp(0.0, 1.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn phone(p: &str, err: bool) -> serde_json::Value {
        json!({"expected": p, "recognized": if err { serde_json::Value::Null } else { json!(p) },
               "start_ms": 0, "end_ms": 20, "gop": 0.0, "score_0_100": if err { 10 } else { 95 },
               "error": if err { json!("deletion") } else { serde_json::Value::Null }, "confidence": 0.9})
    }

    fn word(
        text: &str,
        start: u32,
        end: u32,
        score: u8,
        phones: Vec<serde_json::Value>,
        stress: Option<bool>,
    ) -> serde_json::Value {
        let stress = stress.map(|c| {
            json!({"expected_syllable": 0, "detected_syllable": if c { 0 } else { 1 },
                                           "correct": c, "syllable_count": 2, "confidence": 0.9})
        });
        json!({"text": text, "start_ms": start, "end_ms": end, "score_0_100": score, "stress": stress, "phones": phones})
    }

    fn result() -> ScoringResult {
        serde_json::from_value(json!({
            "attempt_id": "00000000-0000-0000-0000-000000000000",
            "model_version": "test",
            "audio_quality": {"snr_db": 30.0, "clipped": false, "too_short": false},
            "words": [
                word("the", 0, 200, 90, vec![phone("DH", false), phone("AH", false)], None),
                word("rabbit", 300, 900, 50, vec![phone("R", true), phone("AE", false), phone("B", false),
                                                  phone("IH", false), phone("T", true)], Some(false)),
                word("ran", 1500, 2000, 80, vec![phone("R", false), phone("AE", false), phone("N", false)], None),
            ],
            "prosody": {"score_0_100": 64, "rhythm_npvi": null, "intonation_0_100": null},
            "overall_0_100": 73
        }))
        .unwrap()
    }

    #[test]
    fn read_features() {
        let f = features_from_read(&result());
        assert!((f.phone_accuracy - 8.0 / 10.0).abs() < 1e-6);
        // R and T both have functional load 5: (1 + 1) / 10 phones.
        assert!((f.weighted_error_load - 0.2).abs() < 1e-6);
        assert!((f.word_accuracy - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(f.stress_accuracy, Some(0.0));
        assert_eq!(f.prosody_0_100, Some(64.0));
        // 3 words over 2 s; gaps 100 ms (not a pause) and 600 ms (a pause).
        assert!((f.speech_rate_wpm.unwrap() - 90.0).abs() < 1e-4);
        assert!((f.pause_ratio.unwrap() - 0.3).abs() < 1e-6);
        assert_eq!(f.scored_ratio, 1.0);
        assert_eq!(f.snr_db, 30.0);
    }

    #[test]
    fn empty_and_single_word() {
        let mut r = result();
        r.words.truncate(1);
        let f = features_from_read(&r);
        assert_eq!(f.speech_rate_wpm, None);
        assert_eq!(f.stress_accuracy, None);
        r.words.clear();
        let f = features_from_read(&r);
        assert_eq!(f.phone_accuracy, 0.0);
        assert_eq!(f.word_accuracy, 0.0);
    }

    #[test]
    fn free_features_use_scored_words_for_pronunciation_and_all_words_for_timing() {
        let r = result();
        let mut words: Vec<serde_json::Value> = r
            .words
            .iter()
            .map(|w| {
                json!({"text": w.text, "start_ms": w.start_ms, "end_ms": w.end_ms,
                            "asr_confidence": 0.9, "score": w})
            })
            .collect();
        // An unscored low-confidence word at the end, after a 1 s pause.
        words.push(json!({"text": "away", "start_ms": 3000, "end_ms": 3400, "asr_confidence": 0.3, "score": null}));
        let fr: FreeSpeechResult = serde_json::from_value(json!({
            "attempt_id": "00000000-0000-0000-0000-000000000000", "model_version": "t", "asr_model_version": "fake",
            "task": "open_question", "audio_quality": {"snr_db": 25.0, "clipped": false, "too_short": false},
            "duration_ms": 3500, "transcript": "the rabbit ran away", "words": words, "low_confidence_regions": [],
            "prosody": null,
            "fluency": {"speech_rate_wpm": 0.0, "articulation_rate_sps": 0.0, "pause_count": 0, "long_pause_count": 0,
                        "mean_pause_ms": 0, "filled_pause_count": 0},
            "scored_word_ratio": 0.75, "overall_0_100": 73, "intelligibility": null, "is_partial": false
        }))
        .unwrap();
        let f = features_from_free(&fr);
        let read = features_from_read(&r);
        assert_eq!(f.phone_accuracy, read.phone_accuracy);
        assert_eq!(f.word_accuracy, read.word_accuracy);
        assert_eq!(f.prosody_0_100, None);
        assert_eq!(f.scored_ratio, 0.75);
        // 4 words over 3.4 s; pauses 600 + 1000 ms.
        assert!((f.speech_rate_wpm.unwrap() - 4.0 * 60.0 / 3.4).abs() < 1e-3);
        assert!((f.pause_ratio.unwrap() - 1.6 / 3.4).abs() < 1e-5);
    }
}
