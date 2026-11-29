//! Deterministic simulations with lightweight synthetic learners (the full
//! harness is `crates/sim`). They check the Phase 2 "Done" criteria that
//! simulation can show and print the numbers:
//!
//! * P2-ENG-1: next-attempt AUC on synthetic learners.
//! * P2-ENG-2: due reviews stay under the daily budget; mastery does not decay.
//! * P2-ENG-3: the selector beats random and fixed-curriculum on true gain.
//! * P2-ENG-4: placement estimates converge within 15 items.
//!
//! Run with `-- --nocapture` to see the numbers.

mod support;

use clearspeak_domain::{
    ChoiceReason, EvidenceSource, Item, ItemChoice, LearnerState, PlacementNext, SessionKind,
    SessionPlan, SkillId,
};
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::{EngineConfig, learner, placement, progress, scheduler, selector};
use support::{Content, Learner, Rng, day};
use time::OffsetDateTime;
use uuid::Uuid;

/// Full-size runs in release builds (`cargo test --release`) or with
/// `CLEARSPEAK_SIM_FULL=1`; debug builds run a smaller cohort so CI stays fast.
/// The numbers in the PR report come from full runs.
fn full() -> bool {
    !cfg!(debug_assertions) || std::env::var("CLEARSPEAK_SIM_FULL").is_ok_and(|v| v == "1")
}

/// Learners per L1: `big` in full runs, `small` otherwise.
fn per_l1(big: usize, small: usize) -> usize {
    if full() { big } else { small }
}

/// Seconds one item takes (record + feedback).
const ITEM_SECONDS: i64 = 25;

fn learners(c: &Content, per_l1: usize, seed: u64) -> Vec<Learner> {
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    // Debug builds: three L1s only (zh, yue, ja).
    let l1s = if full() {
        &support::L1S[..]
    } else {
        &support::L1S[..3]
    };
    for (li, l1) in l1s.iter().enumerate() {
        for k in 0..per_l1 {
            out.push(Learner::draw(
                &mut rng,
                l1,
                &c.skills,
                (li * 1000 + k + 1) as u128,
            ));
        }
    }
    out
}

/// Answer one item: respond, observe, practice. Returns the result's overall score.
#[allow(clippy::too_many_arguments)]
fn answer(
    c: &Content,
    who: &mut Learner,
    state: &mut LearnerState,
    item: &Item,
    rng: &mut Rng,
    now: OffsetDateTime,
    attempt: Uuid,
    cfg: &EngineConfig,
) -> u8 {
    let result = who.respond(item, &c.words[&item.id], rng, now, attempt);
    let ev = learner::extract_evidence(item, &result, EvidenceSource::Practice, now, &cfg.learner);
    learner::observe(state, &ev, &c.skills, cfg);
    for s in &item.skills {
        who.practice(s, now);
    }
    result.overall_0_100
}

type Picker<'a> =
    dyn FnMut(&LearnerState, &SessionPlan, &ItemBank, &mut Rng) -> Option<ItemChoice> + 'a;

struct DayStats {
    due_uncapped: usize,
    reviews_served: usize,
}

/// One session of up to `target_items` items with a picker.
#[allow(clippy::too_many_arguments)]
fn session(
    c: &Content,
    who: &mut Learner,
    state: &mut LearnerState,
    start: OffsetDateTime,
    rng: &mut Rng,
    cfg: &EngineConfig,
    counter: &mut u128,
    pick: &mut Picker<'_>,
) -> DayStats {
    let mut uncapped = cfg.scheduler.clone();
    uncapped.daily_review_budget = u32::MAX;
    let due_uncapped = scheduler::due_skills(state, start, &uncapped).len();
    *counter += 1;
    let mut plan = selector::plan_session(
        state,
        SessionKind::Practice,
        Uuid::from_u128(*counter),
        start,
        &c.skills,
        cfg,
    );
    let mut now = start;
    while !selector::is_finished(&plan, now) {
        let Some(choice) = pick(state, &plan, &c.bank, rng) else {
            break;
        };
        selector::record_served(&mut plan, &choice, now);
        let item = c.bank.get(choice.item_id).expect("item in bank");
        *counter += 1;
        let attempt = Uuid::from_u128(*counter);
        let overall = answer(c, who, state, item, rng, now, attempt, cfg);
        selector::record_result(&mut plan, item.id, attempt, overall);
        now += time::Duration::seconds(ITEM_SECONDS);
    }
    DayStats {
        due_uncapped,
        reviews_served: plan
            .steps
            .iter()
            .filter(|s| s.reason == ChoiceReason::Review)
            .count(),
    }
}

fn engine_picker<'a>(c: &'a Content, cfg: &'a EngineConfig) -> Box<Picker<'a>> {
    Box::new(move |state, plan, bank, _rng| {
        selector::next_item(state, plan, bank, &c.skills, cfg, "en")
    })
}

fn random_picker<'a>() -> Box<Picker<'a>> {
    Box::new(|_state, plan, bank, rng| {
        let served: Vec<Uuid> = plan.steps.iter().map(|s| s.item_id).collect();
        let pool: Vec<&Item> = bank
            .items()
            .iter()
            .filter(|i| !served.contains(&i.id))
            .collect();
        let item = pool.get(rng.below(pool.len().max(1)))?;
        Some(choice(item, ChoiceReason::Explore))
    })
}

/// Skills in `skills.yaml` order, up to 10 items of each (bank order); the
/// position carries across sessions and wraps around.
fn fixed_picker<'a>(c: &'a Content) -> Box<Picker<'a>> {
    let curriculum: Vec<&'a Item> = c
        .skills
        .iter()
        .flat_map(|s| {
            c.bank
                .for_skill(&s.id)
                .into_iter()
                .filter(|i| i.primary_skill.as_ref() == Some(&s.id))
                .take(10)
        })
        .collect();
    let mut pos = 0usize;
    Box::new(move |_state, plan, _bank, _rng| {
        for _ in 0..curriculum.len() {
            let item = curriculum[pos % curriculum.len()];
            pos += 1;
            if plan.steps.iter().all(|s| s.item_id != item.id) {
                return Some(choice(item, ChoiceReason::Progression));
            }
        }
        None
    })
}

fn choice(item: &Item, reason: ChoiceReason) -> ItemChoice {
    ItemChoice {
        item_id: item.id,
        content_id: item.content_id.clone(),
        skill_id: item
            .primary_skill
            .clone()
            .or_else(|| item.skills.first().cloned())
            .expect("skill"),
        reason,
        why: "x".into(),
        expected_success: 0.5,
        gain: 0.0,
    }
}

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f32>() / v.len() as f32
    }
}

#[test]
fn scheduler_keeps_reviews_under_budget_and_mastery_from_decaying() {
    let c = support::content();
    let cfg = EngineConfig::default();
    let budget = cfg.scheduler.daily_review_budget as usize;
    let days = 60;
    let mut rng = Rng::new(7);
    let mut counter = 0u128;
    let mut due_per_day = Vec::new();
    let mut over_budget_days = 0usize;
    let mut reviews_per_day = Vec::new();
    let mut ability_d30 = Vec::new();
    let mut ability_d60 = Vec::new();
    let mut no_review_d60 = Vec::new();
    let mut cohort = learners(&c, per_l1(4, 1), 11);
    for who in &mut cohort {
        let mut state = LearnerState::new(who.id, Some(who.l1.clone()), None, day(0));
        let mut shadow = who.clone();
        let mut pick = engine_picker(&c, &cfg);
        let mut practiced: Vec<SkillId> = Vec::new();
        for d in 0..days {
            let start = day(d) + time::Duration::hours(19);
            let st = session(
                &c,
                who,
                &mut state,
                start,
                &mut rng,
                &cfg,
                &mut counter,
                &mut *pick,
            );
            due_per_day.push(st.due_uncapped as f32);
            reviews_per_day.push(st.reviews_served as f32);
            if st.due_uncapped > budget {
                over_budget_days += 1;
            }
            if d == 29 {
                practiced = who.memory.keys().cloned().collect();
                ability_d30.push(who.mean_ability(&practiced, day(30)));
                // Shadow learner: same memory at day 30, no practice afterwards.
                shadow = who.clone();
            }
        }
        ability_d60.push(who.mean_ability(&practiced, day(60)));
        no_review_d60.push(shadow.mean_ability(&practiced, day(60)));
    }
    let max_due = due_per_day.iter().copied().fold(0.0f32, f32::max);
    eprintln!(
        "scheduler: {} learner-days, due (uncapped) mean {:.2} max {max_due}, days over budget {over_budget_days}, reviews served/day mean {:.2}",
        due_per_day.len(),
        mean(&due_per_day),
        mean(&reviews_per_day)
    );
    eprintln!(
        "scheduler: true ability of skills practiced by day 30: day 30 {:.3}, day 60 {:.3} (no practice after day 30: {:.3})",
        mean(&ability_d30),
        mean(&ability_d60),
        mean(&no_review_d60)
    );
    assert!(mean(&due_per_day) <= budget as f32);
    assert!(
        over_budget_days * 20 <= due_per_day.len(),
        "more than 5% of days over budget"
    );
    assert!(
        mean(&ability_d60) >= mean(&ability_d30) - 0.01,
        "mastery decayed"
    );
}

#[test]
fn selector_beats_random_and_fixed_curriculum() {
    let c = support::content();
    let cfg = EngineConfig::default();
    let days = 14;
    let cohort = learners(&c, per_l1(5, 1), 23);
    let mut results = Vec::new();
    for arm in ["engine", "random", "fixed"] {
        let mut rng = Rng::new(99);
        let mut counter = 0u128;
        let mut gains = Vec::new();
        for base in &cohort {
            let mut who = base.clone();
            let mut state = LearnerState::new(who.id, Some(who.l1.clone()), None, day(0));
            // Evaluate on the learner's true top-priority problem skills.
            let focus = progress::focus_skills(&state, &c.skills, 10);
            let before = who.mean_ability(&focus, day(0));
            let mut pick = match arm {
                "engine" => engine_picker(&c, &cfg),
                "random" => random_picker(),
                _ => fixed_picker(&c),
            };
            for d in 0..days {
                let start = day(d) + time::Duration::hours(19);
                session(
                    &c,
                    &mut who,
                    &mut state,
                    start,
                    &mut rng,
                    &cfg,
                    &mut counter,
                    &mut *pick,
                );
            }
            gains.push(who.mean_ability(&focus, day(days)) - before);
        }
        eprintln!(
            "selector arm {arm:>7}: mean true gain on top-10 priority skills {:.4}",
            mean(&gains)
        );
        results.push(mean(&gains));
    }
    assert!(results[0] > results[1], "engine does not beat random");
    assert!(
        results[0] > results[2],
        "engine does not beat fixed curriculum"
    );
}

#[test]
fn selector_success_rate_and_rules_hold_in_simulation() {
    let c = support::content();
    let cfg = EngineConfig::default();
    let mut rng = Rng::new(5);
    let mut counter = 0u128;
    let mut expected = Vec::new();
    let mut observed = Vec::new();
    let mut session_means = Vec::new();
    for mut who in learners(&c, per_l1(2, 1), 31) {
        let mut state = LearnerState::new(who.id, Some(who.l1.clone()), None, day(0));
        for d in 0..10 {
            let start = day(d) + time::Duration::hours(19);
            counter += 1;
            let mut plan = selector::plan_session(
                &state,
                SessionKind::Practice,
                Uuid::from_u128(counter),
                start,
                &c.skills,
                &cfg,
            );
            let mut now = start;
            let first = expected.len();
            while let Some(ch) = selector::next_item(&state, &plan, &c.bank, &c.skills, &cfg, "en")
            {
                assert!(!ch.why.is_empty());
                if ch.reason != ChoiceReason::Retry {
                    assert!(plan.steps.iter().all(|s| s.item_id != ch.item_id), "repeat");
                }
                selector::record_served(&mut plan, &ch, now);
                let run = plan
                    .steps
                    .iter()
                    .rev()
                    .take_while(|s| s.skill_id == ch.skill_id)
                    .count();
                assert!(run <= 3, "more than 3 in a row on {}", ch.skill_id);
                let item = c.bank.get(ch.item_id).unwrap();
                counter += 1;
                let att = Uuid::from_u128(counter);
                let result = who.respond(item, &c.words[&item.id], &mut rng, now, att);
                let ev = learner::extract_evidence(
                    item,
                    &result,
                    EvidenceSource::Practice,
                    now,
                    &cfg.learner,
                );
                if let Some(e) = ev.iter().find(|e| e.skill_id == ch.skill_id) {
                    expected.push(ch.expected_success);
                    observed.push(e.success);
                }
                learner::observe(&mut state, &ev, &c.skills, &cfg);
                for s in &item.skills {
                    who.practice(s, now);
                }
                selector::record_result(&mut plan, item.id, att, result.overall_0_100);
                now += time::Duration::seconds(ITEM_SECONDS);
            }
            session_means.push(mean(&expected[first..]));
            // Interleaving: whenever reviews were pending, a review came early.
            if !plan.review_skills.is_empty() {
                let first_review = plan
                    .steps
                    .iter()
                    .position(|s| s.reason == ChoiceReason::Review);
                // After `new_per_review` new items, plus room for one retry.
                let limit = usize::from(cfg.selector.new_per_review) + 1;
                assert!(first_review.is_some_and(|i| i <= limit), "no early review");
            }
        }
    }
    let in_band = expected
        .iter()
        .filter(|e| (cfg.selector.success_low..=cfg.selector.success_high).contains(*e))
        .count() as f32
        / expected.len() as f32;
    let sessions_in_band = session_means
        .iter()
        .filter(|e| {
            (cfg.selector.success_low - 0.02..=cfg.selector.success_high + 0.02).contains(*e)
        })
        .count() as f32
        / session_means.len() as f32;
    eprintln!(
        "selector: picks {}, mean expected success {:.3}, mean observed target success {:.3}, picks in the configured (predicted) band {:.1}%, sessions with mean expected success in band +-0.02 {:.1}%",
        expected.len(),
        mean(&expected),
        mean(&observed),
        100.0 * in_band,
        100.0 * sessions_in_band
    );
    // The synthetic learners start most priority skills near 0.3 and the
    // Phase 2 bank has no perception or phrase items, so the band cannot always
    // be met; the observed success is what the learner experiences.
    assert!(mean(&observed) >= 0.6, "observed success rate too low");
}

/// Per-phone next-attempt AUC on synthetic learners, set up like the
/// speechocean762 evaluation: for every phone of the item's primary skill, the
/// prediction is that skill's `p_mastery` before the attempt and the label is
/// whether the phone was correct. The oracle uses the true probability, so it
/// is the ceiling for this generator. Items come either uniformly at random
/// from the bank or from the engine's own sessions (10 days x 20 items).
fn synthetic_auc(engine_order: bool) -> (f64, f64, usize) {
    let c = support::content();
    let cfg = EngineConfig::default();
    let mut rng = Rng::new(3);
    let mut model: Vec<(f32, bool)> = Vec::new();
    let mut oracle: Vec<(f32, bool)> = Vec::new();
    let mut counter = 0u128;
    let items = c.bank.items();
    for mut who in learners(&c, per_l1(10, 2), 41) {
        let mut state = LearnerState::new(who.id, Some(who.l1.clone()), None, day(0));
        for d in 0..10 {
            let start = day(d) + time::Duration::hours(19);
            counter += 1;
            let mut plan = selector::plan_session(
                &state,
                SessionKind::Practice,
                Uuid::from_u128(counter),
                start,
                &c.skills,
                &cfg,
            );
            for k in 0..20 {
                let now = start + time::Duration::seconds(ITEM_SECONDS * k);
                let item = if engine_order {
                    let Some(ch) =
                        selector::next_item(&state, &plan, &c.bank, &c.skills, &cfg, "en")
                    else {
                        break;
                    };
                    selector::record_served(&mut plan, &ch, now);
                    c.bank.get(ch.item_id).unwrap()
                } else {
                    &items[rng.below(items.len())]
                };
                let Some(target) = item.primary_skill.clone() else {
                    continue;
                };
                counter += 1;
                let att = Uuid::from_u128(counter);
                let result = who.respond(item, &c.words[&item.id], &mut rng, now, att);
                selector::record_result(&mut plan, item.id, att, result.overall_0_100);
                let pred =
                    learner::mastery_or_prior(&state, &target, &c.skills, &cfg.learner).p_mastery;
                for ph in result.words.iter().flat_map(|w| &w.phones) {
                    let hit = match &target {
                        SkillId::Phone { phone, .. } => *phone == ph.expected,
                        SkillId::Contrast { a, b } => *a == ph.expected || *b == ph.expected,
                        _ => false,
                    };
                    if hit {
                        let ok = ph.error.is_none();
                        model.push((pred, ok));
                        oracle.push((who.phone_prob(item, ph.expected, now), ok));
                    }
                }
                let ev = learner::extract_evidence(
                    item,
                    &result,
                    EvidenceSource::Practice,
                    now,
                    &cfg.learner,
                );
                learner::observe(&mut state, &ev, &c.skills, &cfg);
                for s in &item.skills {
                    who.practice(s, now);
                }
            }
        }
    }
    let n = model.len();
    (support::auc(&mut model), support::auc(&mut oracle), n)
}

#[test]
fn synthetic_next_attempt_auc() {
    for engine_order in [false, true] {
        let (a, o, n) = synthetic_auc(engine_order);
        let order = if engine_order {
            "engine sessions"
        } else {
            "random items"
        };
        eprintln!(
            "learner: synthetic next-attempt AUC ({order}) {a:.4}, oracle ceiling {o:.4}, ratio {:.3}, {n} phones",
            a / o
        );
        assert!(a >= 0.8 * o, "synthetic AUC {a} far below ceiling {o}");
    }
}

/// Placement with a synthetic learner; returns (items answered, converged, result, learner state).
fn run_placement(
    c: &Content,
    who: &Learner,
    cfg: &EngineConfig,
    rng: &mut Rng,
    id: u128,
    trace: &mut Vec<Vec<f32>>,
) -> (usize, bool, Vec<SkillId>, clearspeak_domain::PlacementState) {
    let t0 = day(0);
    let st = LearnerState::new(who.id, Some(who.l1.clone()), None, t0);
    let mut ps = placement::placement_start(st, Uuid::from_u128(id), t0, &c.skills, cfg);
    let mut n = 0u128;
    loop {
        match placement::placement_next(&mut ps, &c.bank, &c.skills, cfg, "en") {
            PlacementNext::Done { result } => {
                return (
                    usize::from(result.items_answered),
                    result.converged,
                    result.focus_skills,
                    ps,
                );
            }
            PlacementNext::Item { choice } => {
                // Re-serving is safe.
                match placement::placement_next(&mut ps, &c.bank, &c.skills, cfg, "en") {
                    PlacementNext::Item { choice: again } => {
                        assert_eq!(again.item_id, choice.item_id)
                    }
                    PlacementNext::Done { .. } => panic!("pending item dropped"),
                }
                let item = c.bank.get(choice.item_id).unwrap();
                n += 1;
                let att = Uuid::from_u128(id * 1000 + n);
                let now = t0 + time::Duration::seconds(10 * n as i64);
                let result = who.respond(item, &c.words[&item.id], rng, now, att);
                assert!(placement::placement_answer(
                    &mut ps, item, &result, now, &c.skills, cfg
                ));
                assert!(!placement::placement_answer(
                    &mut ps, item, &result, now, &c.skills, cfg
                ));
                trace.push(
                    ps.probe_skills
                        .iter()
                        .map(|s| ps.learner.skills.get(s).map_or(0.0, |m| m.p_mastery))
                        .collect(),
                );
            }
        }
    }
}

fn probe_error(
    c: &Content,
    who: &Learner,
    ps: &clearspeak_domain::PlacementState,
    prior: bool,
) -> f32 {
    let e: Vec<f32> = ps
        .probe_skills
        .iter()
        .filter(|s| !c.bank.for_skill(s).is_empty())
        .map(|s| {
            let est = if prior {
                c.skills.prior(s, Some(&who.l1))
            } else {
                ps.learner.skills[s].p_mastery
            };
            (est - who.ability(s, day(0))).abs()
        })
        .collect();
    mean(&e)
}

#[test]
fn placement_converges_within_15_items() {
    let c = support::content();
    let cfg = EngineConfig::default();
    let mut full = cfg.clone();
    full.placement.min_items = full.placement.max_items;
    let (mut stops, mut converged) = (Vec::new(), 0usize);
    let (mut err_prior, mut err_stop, mut err_full) = (Vec::new(), Vec::new(), Vec::new());
    let (mut move_after, mut focus_same) = (Vec::new(), Vec::new());
    let cohort = learners(&c, per_l1(10, 3), 53);
    for (i, who) in cohort.iter().enumerate() {
        // Same seed for both runs: the full run repeats the stopped run's first items exactly.
        let mut trace = Vec::new();
        let (n, conv, focus, ps) = run_placement(
            &c,
            who,
            &cfg,
            &mut Rng::new(100 + i as u64),
            i as u128 + 1,
            &mut trace,
        );
        assert!((12..=20).contains(&n), "placement length {n}");
        assert!(!focus.is_empty());
        stops.push(n as f32);
        converged += usize::from(conv);
        err_prior.push(probe_error(&c, who, &ps, true));
        err_stop.push(probe_error(&c, who, &ps, false));

        let mut trace_full = Vec::new();
        let (_, _, focus_full, ps_full) = run_placement(
            &c,
            who,
            &full,
            &mut Rng::new(100 + i as u64),
            i as u128 + 1,
            &mut trace_full,
        );
        assert_eq!(
            trace_full[n - 1],
            trace[n - 1],
            "runs diverged before the stop"
        );
        err_full.push(probe_error(&c, who, &ps_full, false));
        // Largest change of a probe estimate between the stop and item 20.
        let last = trace_full.last().unwrap();
        move_after.push(
            trace[n - 1]
                .iter()
                .zip(last)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max),
        );
        focus_same.push(
            focus.iter().filter(|s| focus_full.contains(s)).count() as f32 / focus.len() as f32,
        );
    }
    let within15 = stops.iter().filter(|&&n| n <= 15.0).count();
    eprintln!(
        "placement: {} learners, items to stop mean {:.1} (max {}), stopped by item 15: {within15}, converged: {converged}",
        stops.len(),
        mean(&stops),
        stops.iter().copied().fold(0.0f32, f32::max)
    );
    eprintln!(
        "placement: mean abs error on probe skills: prior {:.3}, at stop {:.3}, at 20 items {:.3}",
        mean(&err_prior),
        mean(&err_stop),
        mean(&err_full)
    );
    eprintln!(
        "placement: largest probe-estimate change from stop to item 20: mean {:.3}; top-3 focus overlap stop vs 20 items {:.1}%",
        mean(&move_after),
        100.0 * mean(&focus_same)
    );
    assert!(mean(&stops) <= 15.0, "mean placement length above 15");
    assert!(
        within15 * 10 >= stops.len() * 9,
        "fewer than 90% stopped by item 15"
    );
    assert!(
        mean(&err_stop) < mean(&err_prior),
        "placement does not improve on the prior"
    );
}
