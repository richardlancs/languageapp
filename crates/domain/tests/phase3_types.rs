//! Wire shapes of the Phase 3 domain types (must match openapi 1.2.0-draft.2).

use clearspeak_domain::{
    AudioQuality, DsarStatus, Entitlements, FluencyMetrics, FreeSpeechResult, FreeSpeechTask,
    FreeSpeechWord, IntelligibilityCalibration, PlanId, SubscriptionStatus, UsageKind, WordScore,
};
use serde_json::json;
use uuid::Uuid;

#[test]
fn enums_use_the_openapi_strings() {
    assert_eq!(
        json!(FreeSpeechTask::ConversationTurn),
        json!("conversation_turn")
    );
    assert_eq!(
        json!(IntelligibilityCalibration::So762Proxy),
        json!("so762_proxy")
    );
    assert_eq!(json!(SubscriptionStatus::PastDue), json!("past_due"));
    assert_eq!(
        json!(UsageKind::FreeSpeechSeconds),
        json!("free_speech_seconds")
    );
    assert_eq!(json!(DsarStatus::Scheduled), json!("scheduled"));
    assert_eq!(json!(PlanId::Plus), json!(PlanId::Plus.as_str()));
}

#[test]
fn free_entitlements_cap_and_unlimited_means_null() {
    let v = json!(Entitlements::PLUS);
    assert!(v["daily_attempts"].is_null());
    assert!(Entitlements::FREE.allows(UsageKind::ConversationTurns, 9, 1));
    assert!(!Entitlements::FREE.allows(UsageKind::ConversationTurns, 10, 1));
}

#[test]
fn free_speech_result_keeps_only_scored_words_for_the_engine() {
    let word = |t: &str, scored: bool| FreeSpeechWord {
        text: t.into(),
        start_ms: 0,
        end_ms: 100,
        asr_confidence: if scored { 0.9 } else { 0.3 },
        score: scored.then(|| WordScore {
            text: t.into(),
            start_ms: 0,
            end_ms: 100,
            score_0_100: 70,
            stress: None,
            phones: vec![],
        }),
    };
    let r = FreeSpeechResult {
        attempt_id: Uuid::nil(),
        model_version: "fs".into(),
        asr_model_version: "fake".into(),
        task: FreeSpeechTask::OpenQuestion,
        audio_quality: AudioQuality {
            snr_db: 20.0,
            clipped: false,
            too_short: false,
        },
        duration_ms: 200,
        transcript: "a b".into(),
        words: vec![word("a", true), word("b", false)],
        low_confidence_regions: vec![],
        prosody: None,
        fluency: FluencyMetrics::default(),
        scored_word_ratio: 0.5,
        overall_0_100: Some(70),
        intelligibility: None,
        is_partial: false,
    };
    let sr = r.to_scoring_result();
    assert_eq!(sr.words.len(), 1);
    assert_eq!(sr.overall_0_100, 70);
    let v = json!(r);
    assert!(v["words"][1]["score"].is_null());
    let back: FreeSpeechResult = serde_json::from_value(v).unwrap();
    assert_eq!(back, r);
}
