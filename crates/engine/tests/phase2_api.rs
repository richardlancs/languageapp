//! Pins the Phase 2 engine API shapes (bodies are placeholders on phase2/foundation).

use clearspeak_domain::{CefrLevel, Item, ItemKind, LearnerState, PlacementNext, SessionKind};
use clearspeak_engine::EngineConfig;
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;
use clearspeak_engine::{placement, scheduler, selector};
use time::OffsetDateTime;
use uuid::Uuid;

fn item(n: u128, skill: &str) -> Item {
    Item {
        id: Uuid::from_u128(n),
        content_id: format!("w-{n}"),
        kind: ItemKind::Word,
        text: "think".into(),
        phones: "TH IH1 NG K".into(),
        skills: vec![skill.parse().unwrap()],
        primary_skill: Some(skill.parse().unwrap()),
        level: CefrLevel::A2,
        l1_tags: vec![],
    }
}

#[test]
fn session_does_not_repeat_items() {
    let bank = ItemBank::new(vec![item(1, "phone:TH"), item(2, "phone:R")]);
    let skills = SkillTable::default();
    let cfg = EngineConfig::default();
    let now = OffsetDateTime::UNIX_EPOCH;
    let learner = LearnerState::new(Uuid::nil(), Some("ja".into()), None, now);
    let mut plan = selector::plan_session(
        &learner,
        SessionKind::Practice,
        Uuid::from_u128(9),
        now,
        &skills,
        &cfg,
    );
    let first = selector::next_item(&learner, &plan, &bank, &skills, &cfg, "en").unwrap();
    selector::record_served(&mut plan, &first, now);
    let second = selector::next_item(&learner, &plan, &bank, &skills, &cfg, "en").unwrap();
    assert_ne!(first.item_id, second.item_id);
    assert!(!first.why.is_empty());
}

#[test]
fn placement_ends_when_bank_is_empty() {
    let skills = SkillTable::default();
    let cfg = EngineConfig::default();
    let now = OffsetDateTime::UNIX_EPOCH;
    let learner = LearnerState::new(Uuid::nil(), None, None, now);
    let mut state = placement::placement_start(learner, Uuid::from_u128(7), now, &skills, &cfg);
    let next = placement::placement_next(&mut state, &ItemBank::default(), &skills, &cfg, "en");
    assert!(matches!(next, PlacementNext::Done { .. }));
}

#[test]
fn ratings_follow_success() {
    let cfg = scheduler::SchedulerConfig::default();
    assert_eq!(
        scheduler::rating_from_success(0.0, &cfg),
        scheduler::Rating::Again
    );
    assert_eq!(
        scheduler::rating_from_success(1.0, &cfg),
        scheduler::Rating::Easy
    );
}
