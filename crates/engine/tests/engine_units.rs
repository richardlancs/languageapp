//! Unit and property tests for the Phase 2 engine (learner model, scheduler,
//! selector, placement, progress) against the real content.

mod support;

use clearspeak_domain::{
    AudioQuality, ChoiceReason, EvidenceSource, Item, LearnerState, MasteryState, PhoneError,
    PhoneScore, Phoneme, ScoringResult, SessionKind, SkillEvidence, SkillId, Trend, WordScore,
};
use clearspeak_engine::scheduler::{self, Rating, SchedulerConfig};
use clearspeak_engine::skills::{PRIOR_HIGH, PRIOR_UNLISTED};
use clearspeak_engine::{EngineConfig, learner, placement, progress, selector};
use proptest::prelude::*;
use support::day;
use uuid::Uuid;

fn sk(s: &str) -> SkillId {
    s.parse().unwrap()
}

fn phone(e: Phoneme, score: u8, error: bool, conf: f32) -> PhoneScore {
    PhoneScore {
        expected: e,
        recognized: Some(e),
        start_ms: 0,
        end_ms: 0,
        gop: 0.0,
        score_0_100: score,
        error: error.then_some(PhoneError::Substitution),
        confidence: conf,
        level: None,
        p_accented: None,
        p_wrong: None,
    }
}

fn result(phones: Vec<PhoneScore>, attempt: u128) -> ScoringResult {
    ScoringResult {
        attempt_id: Uuid::from_u128(attempt),
        model_version: "t".into(),
        audio_quality: AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
        words: vec![WordScore {
            text: "x".into(),
            start_ms: 0,
            end_ms: 0,
            score_0_100: 50,
            stress: None,
            phones,
        }],
        prosody: None,
        overall_0_100: 50,
        utterance_check: None,
        strictness: None,
    }
}

fn item(skills: &[&str], phones: &str) -> Item {
    Item {
        id: Uuid::from_u128(77),
        content_id: "t-1".into(),
        kind: clearspeak_domain::ItemKind::Word,
        text: "t".into(),
        phones: phones.into(),
        skills: skills.iter().map(|s| sk(s)).collect(),
        primary_skill: Some(sk(skills[0])),
        level: clearspeak_domain::CefrLevel::A2,
        l1_tags: vec![],
    }
}

fn ev(skill: &str, success: f32, weight: f32, attempt: u128, d: i64) -> SkillEvidence {
    SkillEvidence {
        attempt_id: Uuid::from_u128(attempt),
        item_id: Uuid::nil(),
        skill_id: sk(skill),
        success,
        weight,
        source: EvidenceSource::Practice,
        observed_at: day(d),
    }
}

#[test]
fn skill_table_loads_with_l1_priors() {
    let t = support::shared().skills.clone();
    assert!(t.len() >= 80);
    assert_eq!(t.prior(&sk("contrast:L-R"), Some("ja")), PRIOR_HIGH);
    assert_eq!(t.prior(&sk("phone:M"), Some("ja")), PRIOR_UNLISTED);
    // zh plain phones use the population priors from content/priors/zh.json.
    let zh_ah = t.prior(&sk("phone:AH"), Some("zh"));
    assert!(
        zh_ah > 0.8 && zh_ah < 0.95 && zh_ah != PRIOR_UNLISTED,
        "{zh_ah}"
    );
    // Context skills keep the profile-based prior.
    assert_ne!(t.prior(&sk("phone:T@coda"), Some("zh")), zh_ah);
    assert!(t.priority(&sk("contrast:L-R"), Some("ja")) > t.priority(&sk("contrast:L-R"), None));
    assert!(t.priority(&sk("contrast:L-R"), Some("ja")) <= 1.0);
    assert_eq!(
        t.priority(&sk("phone:L@cluster"), Some("ja")),
        0.0,
        "unknown skill"
    );
}

#[test]
fn evidence_is_one_per_skill_and_respects_confidence() {
    let cfg = learner::LearnerModelConfig::default();
    let it = item(
        &["contrast:L-R", "phone:L", "phone:R", "phone:K@coda"],
        "L AY1 K",
    );
    let r = result(
        vec![
            phone(Phoneme::L, 90, false, 0.9),
            phone(Phoneme::Ay, 90, false, 0.9),
            phone(Phoneme::K, 95, true, 0.3), // below confidence: ignored
        ],
        1,
    );
    let e = learner::extract_evidence(&it, &r, EvidenceSource::Practice, day(0), &cfg);
    let ids: Vec<String> = e.iter().map(|e| e.skill_id.to_string()).collect();
    assert_eq!(ids, ["contrast:L-R", "phone:L"]);
    assert!((e[0].success - 0.9).abs() < 1e-6);
    assert!((e[0].weight - 0.9).abs() < 1e-6);

    // An error verdict is capped.
    let r = result(vec![phone(Phoneme::L, 95, true, 1.0)], 2);
    let e = learner::extract_evidence(&it, &r, EvidenceSource::Placement, day(0), &cfg);
    assert!(e[0].success <= learner::ERROR_SUCCESS_CAP);

    // Perception evidence weighs less.
    let r = result(vec![phone(Phoneme::L, 90, false, 1.0)], 3);
    let e = learner::extract_evidence(&it, &r, EvidenceSource::Perception, day(0), &cfg);
    assert!((e[0].weight - cfg.perception_weight).abs() < 1e-6);

    // Too-short audio gives nothing.
    let mut r = result(vec![phone(Phoneme::L, 90, false, 1.0)], 4);
    r.audio_quality.too_short = true;
    assert!(learner::extract_evidence(&it, &r, EvidenceSource::Practice, day(0), &cfg).is_empty());
}

#[test]
fn coda_context_only_counts_coda_phones() {
    let cfg = learner::LearnerModelConfig::default();
    let it = item(&["phone:T@coda"], "T AE1 T");
    let r = result(
        vec![
            phone(Phoneme::T, 20, true, 1.0),
            phone(Phoneme::Ae, 90, false, 1.0),
            phone(Phoneme::T, 90, false, 1.0),
        ],
        1,
    );
    let e = learner::extract_evidence(&it, &r, EvidenceSource::Practice, day(0), &cfg);
    assert_eq!(e.len(), 1);
    assert!((e[0].success - 0.9).abs() < 1e-6, "onset T must not count");
}

#[test]
fn apply_evidence_dedupes_and_replays_identically() {
    let t = support::shared().skills.clone();
    let cfg = EngineConfig::default();
    let stream = vec![
        ev("contrast:L-R", 0.2, 0.9, 1, 0),
        ev("contrast:L-R", 0.2, 0.9, 1, 0), // repeat of the same key
        ev("contrast:L-R", 0.9, 0.9, 2, 1),
        ev("phone:TH", 0.5, 0.7, 2, 1),
    ];
    let mut a = LearnerState::new(Uuid::nil(), Some("ja".into()), None, day(0));
    let changed = learner::observe(&mut a, &stream, &t, &cfg);
    assert_eq!(changed.len(), 3);
    assert_eq!(a.skills[&sk("contrast:L-R")].attempts, 2);
    let mut b = LearnerState::new(Uuid::nil(), Some("ja".into()), None, day(0));
    learner::observe(&mut b, &stream, &t, &cfg);
    assert_eq!(a, b, "replay must be deterministic");
    assert_eq!(a.as_of, day(1));
    // apply_evidence (Beta only) agrees on p_mastery.
    let mut c = LearnerState::new(Uuid::nil(), Some("ja".into()), None, day(0));
    learner::apply_evidence(&mut c, &stream, &t, &cfg.learner);
    assert_eq!(
        c.skills[&sk("contrast:L-R")].p_mastery,
        a.skills[&sk("contrast:L-R")].p_mastery
    );
    assert_eq!(c.skills[&sk("contrast:L-R")].stability, 0.0);
}

#[test]
fn recency_decay_lets_new_evidence_count_more() {
    let t = support::shared().skills.clone();
    let cfg = learner::LearnerModelConfig::default();
    let start = learner::initial_mastery(Uuid::nil(), &sk("phone:TH"), Some("zh"), &t, &cfg);
    let mut fresh = start.clone();
    for k in 0..10 {
        fresh = learner::update_mastery(&fresh, &ev("phone:TH", 0.0, 1.0, k, 0), &cfg);
    }
    let soon = learner::update_mastery(&fresh, &ev("phone:TH", 1.0, 1.0, 99, 0), &cfg);
    let later = learner::update_mastery(&fresh, &ev("phone:TH", 1.0, 1.0, 99, 90), &cfg);
    assert!(later.p_mastery - fresh.p_mastery > soon.p_mastery - fresh.p_mastery);
    assert!(later.uncertainty > soon.uncertainty);
}

#[test]
fn credible_interval_contains_mean_and_narrows() {
    let t = support::shared().skills.clone();
    let cfg = learner::LearnerModelConfig::default();
    let m0 = learner::initial_mastery(Uuid::nil(), &sk("contrast:L-R"), Some("ja"), &t, &cfg);
    let (lo0, hi0) = learner::credible_interval(&m0, 0.9);
    let mut m = m0.clone();
    for k in 0..20 {
        m = learner::update_mastery(&m, &ev("contrast:L-R", 0.8, 1.0, k, 0), &cfg);
    }
    let (lo, hi) = learner::credible_interval(&m, 0.9);
    assert!(lo0 < m0.p_mastery && m0.p_mastery < hi0);
    assert!(lo < m.p_mastery && m.p_mastery < hi);
    assert!(hi - lo < hi0 - lo0);
}

#[test]
fn legacy_rows_without_beta_counts_still_update() {
    let cfg = learner::LearnerModelConfig::default();
    let t = support::shared().skills.clone();
    let mut m = learner::initial_mastery(Uuid::nil(), &sk("phone:TH"), None, &t, &cfg);
    m.alpha = 0.0;
    m.beta = 0.0;
    m.p_mastery = 0.6;
    let n = learner::update_mastery(&m, &ev("phone:TH", 1.0, 1.0, 1, 0), &cfg);
    assert!(n.p_mastery > 0.6 && n.alpha > 0.0);
}

#[test]
fn predict_success_orders_the_ladder() {
    let t = support::shared().skills.clone();
    let cfg = learner::LearnerModelConfig::default();
    let m = learner::initial_mastery(Uuid::nil(), &sk("phone:TH"), None, &t, &cfg);
    let mut w = item(&["phone:TH"], "TH IH1 NG K");
    let word = learner::predict_success(&m, &w);
    w.kind = clearspeak_domain::ItemKind::Sentence;
    let sentence = learner::predict_success(&m, &w);
    w.kind = clearspeak_domain::ItemKind::Perception;
    let perception = learner::predict_success(&m, &w);
    assert!(perception > word && word > sentence);
}

fn mastery_after(ratings: &[(Rating, i64)]) -> MasteryState {
    let t = support::shared().skills.clone();
    let cfg = SchedulerConfig::default();
    let mut m =
        learner::initial_mastery(Uuid::nil(), &sk("phone:TH"), None, &t, &Default::default());
    for &(r, d) in ratings {
        m = scheduler::schedule(&m, r, day(d), &cfg);
        m.last_practiced_at = Some(day(d));
    }
    m
}

#[test]
fn fsrs_first_review_uses_initial_stability() {
    let w = scheduler::FSRS6_DEFAULT_PARAMS;
    for (r, i) in [
        (Rating::Again, 0),
        (Rating::Hard, 1),
        (Rating::Good, 2),
        (Rating::Easy, 3),
    ] {
        let m = mastery_after(&[(r, 0)]);
        assert!((m.stability - w[i]).abs() < 1e-6);
        assert!((1.0..=10.0).contains(&m.difficulty));
        assert_eq!(m.reps, 1);
    }
}

#[test]
fn fsrs_spaced_good_reviews_grow_and_lapses_shrink() {
    let good = mastery_after(&[(Rating::Good, 0), (Rating::Good, 3), (Rating::Good, 12)]);
    let first = mastery_after(&[(Rating::Good, 0)]);
    assert!(good.stability > first.stability * 3.0);
    let lapse = mastery_after(&[(Rating::Good, 0), (Rating::Good, 3), (Rating::Again, 30)]);
    let before = mastery_after(&[(Rating::Good, 0), (Rating::Good, 3)]);
    assert!(lapse.stability < before.stability);
    assert_eq!(lapse.lapses, 1);
    assert!(lapse.difficulty > before.difficulty);
    // The due date is the 0.85-retention interval.
    let cfg = SchedulerConfig::default();
    let due = good.due_at.unwrap();
    let r_at_due = scheduler::retrievability(&good, due, &cfg);
    assert!((r_at_due - 0.85).abs() < 0.01, "R at due {r_at_due}");
}

#[test]
fn fsrs_same_day_reviews_use_short_term_formula() {
    let a = mastery_after(&[(Rating::Good, 0), (Rating::Good, 0)]);
    let b = mastery_after(&[(Rating::Good, 0)]);
    assert!(a.stability >= b.stability);
    assert!(
        a.stability < b.stability * 1.5,
        "same-day review must not jump"
    );
}

#[test]
fn due_skills_are_sorted_and_capped() {
    let cfg = SchedulerConfig {
        daily_review_budget: 2,
        ..SchedulerConfig::default()
    };
    let mut st = LearnerState::new(Uuid::nil(), None, None, day(0));
    for (i, s) in ["phone:TH", "phone:R", "phone:L", "phone:V"]
        .iter()
        .enumerate()
    {
        let mut m = mastery_after(&[(Rating::Good, i as i64)]);
        m.skill_id = sk(s);
        st.skills.insert(sk(s), m);
    }
    let due = scheduler::due_skills(&st, day(30), &cfg);
    assert_eq!(due, vec![sk("phone:TH"), sk("phone:R")]);
    assert!(scheduler::due_skills(&st, day(0), &cfg).is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn mastery_stays_valid(seq in proptest::collection::vec((0.0f32..=1.0, 0.0f32..=1.0, 0i64..400), 1..60)) {
        let t = support::shared().skills.clone();
        let cfg = EngineConfig::default();
        let mut st = LearnerState::new(Uuid::nil(), Some("ko".into()), None, day(0));
        let mut d = 0;
        for (k, (s, w, gap)) in seq.into_iter().enumerate() {
            d += gap / 40;
            let e = ev("contrast:L-R", s, w, k as u128, d);
            let m = learner::observe(&mut st, &[e], &t, &cfg).pop().unwrap();
            prop_assert!((0.0..=1.0).contains(&m.p_mastery));
            prop_assert!(m.uncertainty > 0.0 && m.uncertainty < 0.5);
            prop_assert!(m.alpha > 0.0 && m.beta > 0.0);
            prop_assert!(m.stability >= scheduler::S_MIN && m.stability <= scheduler::S_MAX);
            prop_assert!((1.0..=10.0).contains(&m.difficulty));
            let (lo, hi) = learner::credible_interval(&m, 0.9);
            prop_assert!(lo <= m.p_mastery && m.p_mastery <= hi);
            prop_assert!(m.due_at.unwrap() > day(d));
        }
    }

    #[test]
    fn success_moves_mastery_in_its_direction(prior_n in 0usize..20, s in 0.0f32..=1.0) {
        let t = support::shared().skills.clone();
        let cfg = learner::LearnerModelConfig::default();
        let mut m = learner::initial_mastery(Uuid::nil(), &sk("phone:R"), Some("ja"), &t, &cfg);
        for k in 0..prior_n {
            m = learner::update_mastery(&m, &ev("phone:R", 0.5, 1.0, k as u128, 0), &cfg);
        }
        let n = learner::update_mastery(&m, &ev("phone:R", s, 1.0, 999, 0), &cfg);
        if s > m.p_mastery + 1e-4 { prop_assert!(n.p_mastery > m.p_mastery); }
        if s < m.p_mastery - 1e-4 { prop_assert!(n.p_mastery < m.p_mastery); }
    }

    #[test]
    fn retrievability_decreases_with_time(s in 0.01f32..500.0, t1 in 0.0f32..400.0, dt in 0.0f32..400.0) {
        let w = scheduler::FSRS6_DEFAULT_PARAMS;
        let a = scheduler::forgetting_curve(t1, s, &w);
        let b = scheduler::forgetting_curve(t1 + dt, s, &w);
        prop_assert!((0.0..=1.0).contains(&a) && b <= a + 1e-6);
    }

    #[test]
    fn rating_is_monotone_in_success(a in 0.0f32..=1.0, b in 0.0f32..=1.0) {
        let cfg = SchedulerConfig::default();
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        prop_assert!(scheduler::rating_from_success(lo, &cfg).grade() <= scheduler::rating_from_success(hi, &cfg).grade());
    }

}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn sessions_never_repeat_and_keep_runs_short(seed in 0u64..1000, l1 in 0usize..6) {
        let c = support::shared();
        let cfg = EngineConfig::default();
        let mut rng = support::Rng::new(seed);
        let who = support::Learner::draw(&mut rng, support::L1S[l1], &c.skills, 1);
        let state = LearnerState::new(who.id, Some(who.l1.clone()), None, day(0));
        let mut plan = selector::plan_session(&state, SessionKind::Practice, Uuid::from_u128(1), day(0), &c.skills, &cfg);
        prop_assert!(plan.focus_skills.len() <= 3);
        let mut served = std::collections::BTreeSet::new();
        let mut n = 0u128;
        while let Some(ch) = selector::next_item(&state, &plan, &c.bank, &c.skills, &cfg, "en") {
            prop_assert!(!ch.why.is_empty());
            prop_assert!(ch.gain >= 0.0 && (0.0..=1.0).contains(&ch.expected_success));
            if ch.reason != ChoiceReason::Retry {
                prop_assert!(served.insert(ch.item_id), "repeat");
            }
            selector::record_served(&mut plan, &ch, day(0));
            let run = plan.steps.iter().rev().take_while(|s| s.skill_id == ch.skill_id).count();
            prop_assert!(run <= 3);
            n += 1;
            // Poor attempts every 4th item to exercise retries.
            let score = if n.is_multiple_of(4) { 20 } else { 90 };
            selector::record_result(&mut plan, ch.item_id, Uuid::from_u128(n), score);
        }
        prop_assert_eq!(plan.steps.len(), 20);
    }
}

#[test]
fn retry_follows_a_poor_attempt_once() {
    let c = support::shared();
    let cfg = EngineConfig::default();
    let state = LearnerState::new(Uuid::nil(), Some("ja".into()), None, day(0));
    let mut plan = selector::plan_session(
        &state,
        SessionKind::Practice,
        Uuid::from_u128(1),
        day(0),
        &c.skills,
        &cfg,
    );
    let first = selector::next_item(&state, &plan, &c.bank, &c.skills, &cfg, "en").unwrap();
    assert_ne!(first.reason, ChoiceReason::Retry);
    assert!(!first.why.is_empty());
    selector::record_served(&mut plan, &first, day(0));
    assert!(selector::record_result(
        &mut plan,
        first.item_id,
        Uuid::from_u128(5),
        10
    ));
    assert!(!selector::record_result(
        &mut plan,
        first.item_id,
        Uuid::from_u128(5),
        10
    ));
    let retry = selector::next_item(&state, &plan, &c.bank, &c.skills, &cfg, "en").unwrap();
    assert_eq!(
        (retry.reason, retry.item_id),
        (ChoiceReason::Retry, first.item_id)
    );
    selector::record_served(&mut plan, &retry, day(0));
    selector::record_result(&mut plan, retry.item_id, Uuid::from_u128(6), 10);
    let next = selector::next_item(&state, &plan, &c.bank, &c.skills, &cfg, "en").unwrap();
    assert_ne!(next.reason, ChoiceReason::Retry);
    assert_ne!(next.item_id, first.item_id);
}

#[test]
fn reviews_are_interleaved_and_review_sessions_end() {
    let c = support::shared();
    let cfg = EngineConfig::default();
    let mut state = LearnerState::new(Uuid::nil(), Some("zh".into()), None, day(0));
    // Two skills practiced long ago are due.
    for s in ["phone:TH", "contrast:IY-IH"] {
        let mut m = mastery_after(&[(Rating::Good, 0)]);
        m.skill_id = sk(s);
        m.attempts = 1;
        state.skills.insert(sk(s), m);
    }
    let now = day(40);
    let mut plan = selector::plan_session(
        &state,
        SessionKind::Practice,
        Uuid::from_u128(1),
        now,
        &c.skills,
        &cfg,
    );
    assert_eq!(plan.review_skills.len(), 2);
    for k in 0..8u128 {
        let ch = selector::next_item(&state, &plan, &c.bank, &c.skills, &cfg, "en").unwrap();
        selector::record_served(&mut plan, &ch, now);
        selector::record_result(&mut plan, ch.item_id, Uuid::from_u128(k + 10), 90);
    }
    let reviews: Vec<usize> = plan
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.reason == ChoiceReason::Review)
        .map(|(i, _)| i)
        .collect();
    let slot = usize::from(cfg.selector.new_per_review);
    assert!(reviews.len() >= 2 && reviews[0] <= slot, "{reviews:?}");
    assert!(
        plan.steps
            .iter()
            .any(|s| s.reason == ChoiceReason::Review && s.skill_id == sk("phone:TH"))
    );

    let mut rplan = selector::plan_session(
        &state,
        SessionKind::Review,
        Uuid::from_u128(2),
        now,
        &c.skills,
        &cfg,
    );
    let mut n = 0;
    while let Some(ch) = selector::next_item(&state, &rplan, &c.bank, &c.skills, &cfg, "en") {
        assert_eq!(ch.reason, ChoiceReason::Review);
        assert!(ch.why.starts_with("Review:"));
        selector::record_served(&mut rplan, &ch, now);
        n += 1;
    }
    assert_eq!(n, 2);
}

#[test]
fn summary_reports_average_and_changes() {
    let c = support::shared();
    let cfg = EngineConfig::default();
    let before = LearnerState::new(Uuid::nil(), Some("ja".into()), None, day(0));
    let pl =
        placement::placement_start(before.clone(), Uuid::from_u128(1), day(0), &c.skills, &cfg);
    let before = pl.learner;
    let mut after = before.clone();
    let mut plan = selector::plan_session(
        &before,
        SessionKind::Practice,
        Uuid::from_u128(3),
        day(0),
        &c.skills,
        &cfg,
    );
    let ch = selector::next_item(&before, &plan, &c.bank, &c.skills, &cfg, "en").unwrap();
    selector::record_served(&mut plan, &ch, day(0));
    selector::record_result(&mut plan, ch.item_id, Uuid::from_u128(4), 81);
    learner::observe(
        &mut after,
        &[ev("contrast:L-R", 1.0, 1.0, 4, 0)],
        &c.skills,
        &cfg,
    );
    let s = selector::summarize(&plan, &before, &after, day(0) + time::Duration::minutes(5));
    assert_eq!(s.items_completed, 1);
    assert_eq!(s.average_overall_0_100, Some(81));
    assert_eq!(s.duration_s, 300);
    assert_eq!(s.mastery_changes.len(), 1);
    assert!(s.mastery_changes[0].p_after > s.mastery_changes[0].p_before);
}

#[test]
fn focus_skills_follow_l1_priority() {
    let t = support::shared().skills.clone();
    let st = LearnerState::new(Uuid::nil(), Some("ja".into()), None, day(0));
    let f = progress::focus_skills(&st, &t, 3);
    assert_eq!(f.len(), 3);
    assert!(f.contains(&sk("contrast:L-R")), "{f:?}");
    let mut st2 = st.clone();
    let mut m = learner::initial_mastery(
        Uuid::nil(),
        &sk("contrast:L-R"),
        Some("ja"),
        &t,
        &Default::default(),
    );
    m.p_mastery = 0.95;
    st2.skills.insert(sk("contrast:L-R"), m);
    assert!(!progress::focus_skills(&st2, &t, 3).contains(&sk("contrast:L-R")));
}

#[test]
fn trend_compares_with_a_week_ago() {
    let h = [(day(0), 0.3), (day(4), 0.35), (day(8), 0.45)];
    assert_eq!(progress::trend(&h, day(8)), Some(Trend::Improving));
    let h = [(day(0), 0.5), (day(8), 0.52)];
    assert_eq!(progress::trend(&h, day(8)), Some(Trend::Stable));
    let h = [(day(0), 0.6), (day(8), 0.4)];
    assert_eq!(progress::trend(&h, day(8)), Some(Trend::Declining));
    assert_eq!(progress::trend(&[(day(0), 0.5)], day(8)), None);
    let m = learner::with_trend(mastery_after(&[]), &h, day(8));
    assert_eq!(m.trend, Some(Trend::Declining));
}

#[test]
fn placement_is_deterministic_and_idempotent() {
    let c = support::shared();
    let cfg = EngineConfig::default();
    let run = || {
        let st = LearnerState::new(Uuid::nil(), Some("ko".into()), None, day(0));
        let mut ps = placement::placement_start(st, Uuid::from_u128(1), day(0), &c.skills, &cfg);
        assert_eq!(
            ps.probe_skills.len(),
            usize::from(cfg.placement.probe_skills)
        );
        let mut ids = Vec::new();
        for k in 0..30u128 {
            match placement::placement_next(&mut ps, &c.bank, &c.skills, &cfg, "en") {
                clearspeak_domain::PlacementNext::Item { choice } => {
                    assert_eq!(choice.reason, ChoiceReason::Placement);
                    let it = c.bank.get(choice.item_id).unwrap();
                    let ph = it
                        .phones
                        .split_whitespace()
                        .filter_map(|t| t.parse::<clearspeak_domain::PhoneToken>().ok())
                        .map(|t| phone(t.phoneme, 60, false, 0.9))
                        .collect();
                    let r = result(ph, 100 + k);
                    assert!(placement::placement_answer(
                        &mut ps,
                        it,
                        &r,
                        day(0),
                        &c.skills,
                        &cfg
                    ));
                    assert!(!placement::placement_answer(
                        &mut ps,
                        it,
                        &r,
                        day(0),
                        &c.skills,
                        &cfg
                    ));
                    ids.push(choice.item_id);
                }
                clearspeak_domain::PlacementNext::Done { result } => {
                    assert!((12..=20).contains(&result.items_answered));
                    assert_eq!(result.focus_skills.len(), 3);
                    assert!(result.level_estimate.is_some());
                    return (ids, result);
                }
            }
        }
        panic!("placement did not finish");
    };
    assert_eq!(run(), run());
}

#[test]
fn placement_serves_noun_verb_stress_pairs_late() {
    let c = support::shared();
    let cfg = EngineConfig::default();
    for l1 in support::L1S {
        let st = LearnerState::new(Uuid::nil(), Some(l1.into()), None, day(0));
        let mut ps = placement::placement_start(st, Uuid::from_u128(7), day(0), &c.skills, &cfg);
        for k in 0..8u128 {
            let clearspeak_domain::PlacementNext::Item { choice } =
                placement::placement_next(&mut ps, &c.bank, &c.skills, &cfg, "en")
            else {
                break;
            };
            let it = c.bank.get(choice.item_id).unwrap();
            assert!(
                !(it.content_id.starts_with("mp-stress-") || it.text.contains("(noun)")),
                "{l1}: stress pair {:?} served as probe {}",
                it.text,
                k + 1
            );
            let ph = it
                .phones
                .split_whitespace()
                .filter_map(|t| t.parse::<clearspeak_domain::PhoneToken>().ok())
                .map(|t| phone(t.phoneme, 60, false, 0.9))
                .collect();
            placement::placement_answer(&mut ps, it, &result(ph, 200 + k), day(0), &c.skills, &cfg);
        }
    }
}
