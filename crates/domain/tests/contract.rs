//! Wire-contract tests for the domain types.

use clearspeak_domain::{
    AttemptStatus, ConsentType, PhoneError, PhoneToken, Phoneme, ScoringResult, SkillId, Stress,
    parse_transcription,
};
use serde_json::{Value, json};

const INVENTORY: [&str; 39] = [
    "AA", "AE", "AH", "AO", "AW", "AY", "B", "CH", "D", "DH", "EH", "ER", "EY", "F", "G", "HH",
    "IH", "IY", "JH", "K", "L", "M", "N", "NG", "OW", "OY", "P", "R", "S", "SH", "T", "TH", "UH",
    "UW", "V", "W", "Y", "Z", "ZH",
];

#[test]
fn inventory_is_exactly_the_39_arpabet_phones() {
    let symbols: Vec<&str> = Phoneme::ALL.iter().map(|p| p.as_str()).collect();
    assert_eq!(symbols, INVENTORY);
    for sym in INVENTORY {
        let p: Phoneme = sym.parse().unwrap();
        assert_eq!(serde_json::to_value(p).unwrap(), json!(sym));
        assert_eq!(serde_json::from_value::<Phoneme>(json!(sym)).unwrap(), p);
    }
    assert!("AX".parse::<Phoneme>().is_err());
    assert!("aa".parse::<Phoneme>().is_err());
    assert_eq!(Phoneme::ALL.iter().filter(|p| p.is_vowel()).count(), 15);
}

#[test]
fn phone_tokens_carry_stress_separately() {
    let toks = parse_transcription("TH IH1 NG K").unwrap();
    assert_eq!(toks.len(), 4);
    assert_eq!(
        toks[1],
        PhoneToken {
            phoneme: Phoneme::Ih,
            stress: Some(Stress::Primary)
        }
    );
    assert_eq!(toks[1].to_string(), "IH1");
    assert!("T1".parse::<PhoneToken>().is_err());
    assert!("IH3".parse::<PhoneToken>().is_err());
}

#[test]
fn skill_ids_round_trip() {
    for s in [
        "phone:TH",
        "phone:L@onset",
        "phone:T@coda",
        "contrast:L-R",
        "stress:lexical",
        "rhythm:sentence",
    ] {
        let id: SkillId = s.parse().unwrap();
        assert_eq!(id.to_string(), s);
        assert_eq!(serde_json::to_value(&id).unwrap(), json!(s));
        assert_eq!(serde_json::from_value::<SkillId>(json!(s)).unwrap(), id);
    }
    for bad in [
        "",
        "phone:",
        "phone:XX",
        "phone:L@",
        "phone:L@Onset",
        "contrast:L",
        "contrast:L-L",
        "stress:",
        "tone:high",
    ] {
        assert!(
            bad.parse::<SkillId>().is_err(),
            "{bad:?} should be rejected"
        );
    }
}

#[test]
fn attempt_state_machine() {
    use AttemptStatus::*;
    assert!(Created.can_transition_to(Uploaded));
    assert!(Uploaded.can_transition_to(Scoring));
    assert!(Scoring.can_transition_to(Scored));
    assert!(Scoring.can_transition_to(Failed));
    assert!(!Created.can_transition_to(Scored));
    assert!(!Scored.can_transition_to(Failed));
    assert!(!Failed.can_transition_to(Uploaded));
    assert!(Scored.is_terminal() && Failed.is_terminal() && !Scoring.is_terminal());
    assert_eq!(serde_json::to_value(Scoring).unwrap(), json!("scoring"));
}

#[test]
fn consent_types_match_policy() {
    let names: Vec<&str> = ConsentType::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(
        names,
        [
            "terms_of_service",
            "privacy_policy",
            "audio_processing",
            "audio_storage",
            "model_training",
            "analytics"
        ]
    );
    for c in ConsentType::ALL {
        assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
    }
}

fn sample_result() -> Value {
    json!({
        "attempt_id": "0b7e6f1e-2f43-4d7a-9a51-3f0f6f1d2c10",
        "model_version": "scoring-v1.0.0",
        "audio_quality": { "snr_db": 24.5, "clipped": false, "too_short": false },
        "words": [{
            "text": "think",
            "start_ms": 120,
            "end_ms": 540,
            "score_0_100": 62,
            "stress": null,
            "phones": [
                { "expected": "TH", "recognized": "S", "start_ms": 120, "end_ms": 230,
                  "gop": -3.25, "score_0_100": 18, "error": "substitution", "confidence": 0.875,
                  "level": "wrong", "p_accented": 0.875, "p_wrong": 0.75 },
                { "expected": "IH", "recognized": "IH", "start_ms": 230, "end_ms": 340,
                  "gop": -0.5, "score_0_100": 91, "error": null, "confidence": 0.75,
                  "level": null, "p_accented": null, "p_wrong": null },
                { "expected": "NG", "recognized": "NG", "start_ms": 340, "end_ms": 450,
                  "gop": -0.75, "score_0_100": 84, "error": null, "confidence": 0.75,
                  "level": null, "p_accented": null, "p_wrong": null },
                { "expected": "K", "recognized": null, "start_ms": 450, "end_ms": 540,
                  "gop": -5.0, "score_0_100": 5, "error": "deletion", "confidence": 0.625,
                  "level": null, "p_accented": null, "p_wrong": null }
            ]
        }],
        "prosody": null,
        "overall_0_100": 62,
        "utterance_check": { "status": "matched", "target_coverage_0_1": 1.0,
                             "recognised_phones": null, "recognised_text": null },
        "strictness": "clear"
    })
}

/// A result stored before Phase 5A (no level, probabilities, check or strictness).
#[test]
fn pre_5a_result_still_parses() {
    let mut v = sample_result();
    v.as_object_mut().unwrap().remove("utterance_check");
    v.as_object_mut().unwrap().remove("strictness");
    for p in v["words"][0]["phones"].as_array_mut().unwrap() {
        for k in ["level", "p_accented", "p_wrong"] {
            p.as_object_mut().unwrap().remove(k);
        }
    }
    let r: ScoringResult = serde_json::from_value(v).unwrap();
    r.validate().unwrap();
    assert_eq!(r.utterance_check, None);
    assert_eq!(r.words[0].phones[0].level, None);
}

#[test]
fn scoring_result_matches_contract_shape() {
    let v = sample_result();
    let r: ScoringResult = serde_json::from_value(v.clone()).unwrap();
    r.validate().unwrap();
    assert_eq!(r.words[0].phones[0].error, Some(PhoneError::Substitution));
    assert_eq!(r.words[0].phones[3].recognized, None);
    // Re-serialising gives back exactly the same JSON (nulls kept, names unchanged).
    assert_eq!(serde_json::to_value(&r).unwrap(), v);
}

#[test]
fn scoring_result_validation_rejects_bad_values() {
    let mut v = sample_result();
    v["overall_0_100"] = json!(101);
    let r: ScoringResult = serde_json::from_value(v).unwrap();
    assert!(r.validate().is_err());

    let mut v = sample_result();
    v["words"][0]["phones"][0]["confidence"] = json!(1.5);
    let r: ScoringResult = serde_json::from_value(v).unwrap();
    assert!(r.validate().is_err());

    let mut v = sample_result();
    v["words"][0]["phones"][0]["expected"] = json!("AX");
    assert!(serde_json::from_value::<ScoringResult>(v).is_err());
}
