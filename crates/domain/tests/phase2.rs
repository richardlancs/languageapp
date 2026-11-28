//! Wire-shape tests for the Phase 2 domain types.

use clearspeak_domain::{
    ChoiceReason, ItemChoice, LearnerState, MasteryState, PlacementNext, PlacementResult,
    ProsodyScore, SkillId, StressScore,
};
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

fn skill(s: &str) -> SkillId {
    s.parse().unwrap()
}

#[test]
fn learner_state_round_trips_with_skill_keys() {
    let mut state = LearnerState::new(
        Uuid::nil(),
        Some("ja".into()),
        None,
        OffsetDateTime::UNIX_EPOCH,
    );
    let id = skill("contrast:L-R");
    state.skills.insert(
        id.clone(),
        MasteryState {
            user_id: Uuid::nil(),
            skill_id: id,
            p_mastery: 0.25,
            uncertainty: 0.125,
            stability: 0.0,
            difficulty: 0.0,
            attempts: 0,
            last_practiced_at: None,
            due_at: None,
            alpha: 1.0,
            beta: 3.0,
            reps: 0,
            lapses: 0,
            trend: None,
        },
    );
    let v = serde_json::to_value(&state).unwrap();
    assert!(v["skills"]["contrast:L-R"].is_object());
    let back: LearnerState = serde_json::from_value(v).unwrap();
    assert_eq!(back, state);
}

#[test]
fn phase1_shapes_still_deserialise() {
    let m: MasteryState = serde_json::from_value(json!({
        "user_id": Uuid::nil(), "skill_id": "phone:TH", "p_mastery": 0.5, "uncertainty": 0.5,
        "stability": 0.0, "difficulty": 0.0, "attempts": 0, "last_practiced_at": null, "due_at": null
    }))
    .unwrap();
    assert_eq!(m.reps, 0);
    assert_eq!(m.trend, None);
    let s: StressScore = serde_json::from_value(
        json!({"expected_syllable": 0, "detected_syllable": 1, "correct": false}),
    )
    .unwrap();
    assert_eq!(s.syllable_count, 0);
    let p: ProsodyScore = serde_json::from_value(
        json!({"score_0_100": 70, "rhythm_npvi": null, "intonation_0_100": null}),
    )
    .unwrap();
    assert_eq!(p.lexical_stress_0_100, None);
}

#[test]
fn placement_next_is_tagged_by_status() {
    let done = PlacementNext::Done {
        result: PlacementResult {
            focus_skills: vec![skill("phone:TH")],
            level_estimate: None,
            items_answered: 14,
            converged: true,
        },
    };
    let v = serde_json::to_value(&done).unwrap();
    assert_eq!(v["status"], "done");
    assert_eq!(v["result"]["items_answered"], 14);
    let item = PlacementNext::Item {
        choice: ItemChoice {
            item_id: Uuid::nil(),
            content_id: "mp-th-s-0001".into(),
            skill_id: skill("contrast:TH-S"),
            reason: ChoiceReason::Placement,
            why: "Checking your TH sound.".into(),
            expected_success: 0.5,
            gain: 0.0,
        },
    };
    let v = serde_json::to_value(&item).unwrap();
    assert_eq!(v["status"], "item");
    assert_eq!(v["choice"]["reason"], "placement");
}
