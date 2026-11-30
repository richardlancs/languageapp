//! The simulation loop.

use std::collections::BTreeMap;

use clearspeak_domain::{
    EvidenceSource, Item, LearnerState, PlacementNext, SessionKind, SkillEvidence, SkillId,
};
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;
use clearspeak_engine::{learner, placement, selector};
use time::Duration;

use crate::model::{self, Runtime, ScorerNoise, primary, start_time};
use crate::rng::Rng;
use crate::stats::{bootstrap_ci, mean};
use crate::{ArmReport, LearnerOutcome, Policy, SimConfig, SimReport, SyntheticLearner};

const STREAM_ATTEMPT: u64 = 0xA77E;
const STREAM_SKIP: u64 = 0x5C1B;
const STREAM_PLACEMENT: u64 = 0x91AC;
const STREAM_CI: u64 = 0xC1;
/// `p_mastery` at which the simulation calls a focus skill graduated. Lower than the
/// engine's `MASTERED` (0.85), which weak skills seldom reach in a short run, so the
/// comparison between rules has something to count.
const GRADUATE_P: f32 = 0.7;

/// Draw synthetic learners from the L1 mix. Deterministic for a seed; learner
/// `i` is the same in every run with the same seed and mix.
pub fn generate_learners(config: &SimConfig, skills: &SkillTable) -> Vec<SyntheticLearner> {
    let mix: Vec<(&String, f32)> = config
        .l1_mix
        .iter()
        .filter(|(_, w)| **w > 0.0)
        .map(|(k, w)| (k, *w))
        .collect();
    let total: f32 = mix.iter().map(|(_, w)| w).sum();
    if mix.is_empty() || total <= 0.0 {
        return Vec::new();
    }
    (0..config.learners)
        .map(|i| {
            let mut rng = Rng::keyed(config.seed, &[0x11, u64::from(i)]);
            let mut x = rng.f32() * total;
            let mut l1 = mix[mix.len() - 1].0;
            for (code, w) in &mix {
                if x < *w {
                    l1 = code;
                    break;
                }
                x -= w;
            }
            model::draw_learner(config.seed, i, l1, skills)
        })
        .collect()
}

/// The skills that count for gain metrics: the learner's weakest skills that the bank can practice.
fn focus_skills(l: &SyntheticLearner, bank: &ItemBank, k: usize) -> Vec<SkillId> {
    let mut cand: Vec<(&SkillId, f32)> = l
        .true_ability
        .iter()
        .filter(|(s, _)| bank.for_skill(s).len() >= 3)
        .map(|(s, a)| (s, *a))
        .collect();
    cand.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(b.0)));
    cand.into_iter().take(k).map(|(s, _)| s.clone()).collect()
}

struct Attempt {
    ok: BTreeMap<SkillId, bool>,
    success: bool,
    p_primary: f32,
}

/// Produce an item: true per-skill outcomes (no learning applied).
fn produce(rt: &Runtime, item: &Item, day: f32, rng: &mut Rng) -> Attempt {
    let mut ok = BTreeMap::new();
    for s in &item.skills {
        ok.insert(s.clone(), rng.chance(rt.p_success(s, item, day)));
    }
    let success = primary(item)
        .and_then(|p| ok.get(p))
        .copied()
        .unwrap_or(false);
    Attempt {
        ok,
        success,
        p_primary: rt.p_attempt(item, day),
    }
}

fn ensure_entry(
    state: &mut LearnerState,
    skill: &SkillId,
    skills: &SkillTable,
    cfg: &clearspeak_engine::learner::LearnerModelConfig,
) {
    if !state.skills.contains_key(skill) {
        let m = learner::initial_mastery(state.user_id, skill, state.l1.as_deref(), skills, cfg);
        state.skills.insert(skill.clone(), m);
    }
}

struct Ctx<'a> {
    config: &'a SimConfig,
    bank: &'a ItemBank,
    skills: &'a SkillTable,
    noise: ScorerNoise,
}

fn simulate_learner(
    ctx: &Ctx<'_>,
    idx: u32,
    l: &SyntheticLearner,
    policy: &dyn Policy,
) -> LearnerOutcome {
    let cfg = ctx.config;
    let ecfg = policy.engine_config();
    let mut rt = Runtime::new(l);
    let focus = focus_skills(l, ctx.bank, cfg.focus_skills as usize);
    let mut now = start_time();
    let mut state = LearnerState::new(l.id, Some(l.l1.clone()), None, now);
    let mut out = LearnerOutcome {
        learner: idx,
        l1: l.l1.clone(),
        ..LearnerOutcome::default()
    };

    if cfg.placement && policy.runs_placement() {
        let mut rng = Rng::keyed(cfg.seed, &[STREAM_PLACEMENT, u64::from(idx)]);
        let mut ps = placement::placement_start(state.clone(), rng.uuid(), now, ctx.skills, &ecfg);
        let mut result = None;
        for k in 0..200u32 {
            match placement::placement_next(&mut ps, ctx.bank, ctx.skills, &ecfg, "en") {
                PlacementNext::Done { result: r } => {
                    result = Some(r);
                    break;
                }
                PlacementNext::Item { choice } => {
                    let Some(item) = ctx.bank.get(choice.item_id) else {
                        break;
                    };
                    let mut r =
                        Rng::keyed(cfg.seed, &[STREAM_PLACEMENT, u64::from(idx), u64::from(k)]);
                    let a = produce(&rt, item, 0.0, &mut r);
                    let res = model::synthetic_result(item, &a.ok, ctx.noise, r.uuid(), &mut r);
                    now += Duration::seconds(i64::from(cfg.seconds_per_attempt));
                    placement::placement_answer(&mut ps, item, &res, now, ctx.skills, &ecfg);
                }
            }
        }
        let result = result.unwrap_or_else(|| placement::placement_finish(&ps, ctx.skills, &ecfg));
        out.placement_items = Some(u32::from(result.items_answered));
        out.placement_converged = Some(result.converged);
        if !result.focus_skills.is_empty() {
            let hits = result
                .focus_skills
                .iter()
                .filter(|s| focus.contains(s))
                .count();
            out.placement_focus_hit = Some(hits as f32 / result.focus_skills.len() as f32);
        }
        state = ps.learner;
        state.placement_done = true;
    }

    let per_day = (cfg.minutes_per_day * 60 / cfg.seconds_per_attempt.max(1)) as usize;
    let day0 = start_time();
    let (mut attempts, mut successes, mut in_band) = (0u32, 0u32, 0u32);
    let (mut practiced_days, mut review_total) = (0u32, 0u32);
    let mut overdue_sum = 0.0f32;
    let mut evidence_log: Vec<SkillEvidence> = Vec::new();
    for day in 0..cfg.days {
        now = day0 + Duration::days(i64::from(day));
        let mut skip = Rng::keyed(cfg.seed, &[STREAM_SKIP, u64::from(idx), u64::from(day)]);
        let skipped = skip.chance(cfg.skip_day_prob);
        if !skipped {
            let mut sid = Rng::keyed(
                cfg.seed,
                &[STREAM_ATTEMPT, u64::from(idx), u64::from(day), u64::MAX],
            );
            let mut plan = selector::plan_session(
                &state,
                SessionKind::Practice,
                sid.uuid(),
                now,
                ctx.skills,
                &ecfg,
            );
            plan.time_budget_s = cfg.minutes_per_day * 60;
            plan.target_items = u16::try_from(per_day).unwrap_or(u16::MAX);
            let mut reviews = 0u32;
            let mut did = 0u32;
            for k in 0..per_day {
                let Some(choice) = policy.next_item(&state, &plan, ctx.bank, ctx.skills) else {
                    break;
                };
                let Some(item) = ctx.bank.get(choice.item_id) else {
                    break;
                };
                selector::record_served(&mut plan, &choice, now);
                let day_f = day as f32 + (k as f32 * cfg.seconds_per_attempt as f32) / 86_400.0;
                let mut rng = Rng::keyed(
                    cfg.seed,
                    &[STREAM_ATTEMPT, u64::from(idx), u64::from(day), k as u64],
                );
                let a = produce(&rt, item, day_f, &mut rng);
                if let Some(p) = primary(item)
                    && rt.practiced_before_today(p, day)
                {
                    reviews += 1;
                }
                attempts += 1;
                did += 1;
                successes += u32::from(a.success);
                in_band +=
                    u32::from(a.p_primary >= cfg.success_low && a.p_primary <= cfg.success_high);

                let attempt_id = rng.uuid();
                let result = model::synthetic_result(item, &a.ok, ctx.noise, attempt_id, &mut rng);
                rt.practice(item, day_f, day);
                let evidence = learner::extract_evidence(
                    item,
                    &result,
                    EvidenceSource::Practice,
                    now,
                    &ecfg.learner,
                );
                learner::observe(&mut state, &evidence, ctx.skills, &ecfg);
                evidence_log.extend(evidence);
                // Harness bookkeeping the baselines rely on: true practice counts.
                for skill in &item.skills {
                    ensure_entry(&mut state, skill, ctx.skills, &ecfg.learner);
                    if let Some(m) = state.skills.get_mut(skill) {
                        m.attempts = m.attempts.max(rt.attempts(skill));
                        m.last_practiced_at.get_or_insert(now);
                    }
                }
                state.as_of = now;
                selector::record_result(&mut plan, item.id, attempt_id, result.overall_0_100);
                now += Duration::seconds(i64::from(cfg.seconds_per_attempt));
            }
            if did > 0 {
                practiced_days += 1;
            }
            review_total += reviews;
            out.max_daily_reviews = out.max_daily_reviews.max(reviews);
            if reviews > cfg.review_budget {
                out.over_budget_days += 1;
            }
        }
        overdue_sum += rt.overdue_count(day as f32 + 1.0) as f32;
    }

    let end = cfg.days as f32;
    if !focus.is_empty() {
        out.true_gain = focus
            .iter()
            .map(|s| rt.ability(s, end) - rt.initial(s))
            .sum::<f32>()
            / focus.len() as f32;
        out.est_gain = focus
            .iter()
            .map(|s| {
                let prior = ctx.skills.prior(s, Some(&l.l1));
                state.skills.get(s).map_or(0.0, |m| m.p_mastery - prior)
            })
            .sum::<f32>()
            / focus.len() as f32;
    }
    if !focus.is_empty() {
        let (mut old, mut new, mut psum) = (0u32, 0u32, 0.0f32);
        for s in &focus {
            let p = state
                .skills
                .get(s)
                .map_or_else(|| ctx.skills.prior(s, Some(&l.l1)), |m| m.p_mastery);
            psum += p;
            old += u32::from(p >= GRADUATE_P);
            new += u32::from(learner::is_mastered(
                p,
                learner::native_items(&evidence_log, s),
                GRADUATE_P,
            ));
        }
        let n = focus.len() as f32;
        out.focus_graduated_old_rule = old as f32 / n;
        out.focus_graduated_native_rule = new as f32 / n;
        out.focus_mean_p = psum / n;
    }
    out.attempts = attempts;
    if attempts > 0 {
        out.success_rate = successes as f32 / attempts as f32;
        out.band_adherence = in_band as f32 / attempts as f32;
    }
    if practiced_days > 0 {
        out.reviews_per_day = review_total as f32 / practiced_days as f32;
    }
    out.overdue_skills = overdue_sum / cfg.days.max(1) as f32;
    out.decay_loss = rt.decay_loss(end);
    out
}

fn avg(xs: impl Iterator<Item = f32>) -> f32 {
    let v: Vec<f64> = xs.map(f64::from).collect();
    mean(&v) as f32
}

fn aggregate(config: &SimConfig, policy: &str, per: Vec<LearnerOutcome>) -> ArmReport {
    let gains: Vec<f64> = per.iter().map(|o| f64::from(o.true_gain)).collect();
    let (lo, hi) = bootstrap_ci(
        &gains,
        config.bootstrap_resamples as usize,
        config.seed ^ STREAM_CI,
    );
    let total_attempts: u32 = per.iter().map(|o| o.attempts).sum();
    let placed: Vec<&LearnerOutcome> = per.iter().filter(|o| o.placement_items.is_some()).collect();
    let share = |f: &dyn Fn(&LearnerOutcome) -> bool| {
        (!placed.is_empty())
            .then(|| placed.iter().filter(|o| f(o)).count() as f32 / placed.len() as f32)
    };
    let hits: Vec<f32> = placed
        .iter()
        .filter_map(|o| o.placement_focus_hit)
        .collect();
    ArmReport {
        policy: policy.to_owned(),
        learners: u32::try_from(per.len()).unwrap_or(u32::MAX),
        mean_focus_graduated_old_rule: avg(per.iter().map(|o| o.focus_graduated_old_rule)),
        mean_focus_graduated_native_rule: avg(per.iter().map(|o| o.focus_graduated_native_rule)),
        mean_focus_p: avg(per.iter().map(|o| o.focus_mean_p)),
        mean_mastery_gain: avg(per.iter().map(|o| o.est_gain)),
        mean_true_ability_gain: avg(per.iter().map(|o| o.true_gain)),
        success_rate: if total_attempts == 0 {
            0.0
        } else {
            per.iter()
                .map(|o| o.success_rate * o.attempts as f32)
                .sum::<f32>()
                / total_attempts as f32
        },
        mean_daily_reviews: avg(per.iter().map(|o| o.reviews_per_day)),
        max_daily_reviews: per.iter().map(|o| o.max_daily_reviews).max().unwrap_or(0),
        reviews_over_budget_days: per.iter().map(|o| o.over_budget_days).sum(),
        placement_items_to_converge: (!placed.is_empty()).then(|| {
            avg(placed
                .iter()
                .filter_map(|o| o.placement_items)
                .map(|n| n as f32))
        }),
        true_gain_ci95: [lo as f32, hi as f32],
        success_band_adherence: if total_attempts == 0 {
            0.0
        } else {
            per.iter()
                .map(|o| o.band_adherence * o.attempts as f32)
                .sum::<f32>()
                / total_attempts as f32
        },
        mean_overdue_skills: avg(per.iter().map(|o| o.overdue_skills)),
        mean_decay_loss: avg(per.iter().map(|o| o.decay_loss)),
        placement_converged_share: share(&|o| o.placement_converged == Some(true)),
        placement_focus_hit_rate: (!hits.is_empty()).then(|| avg(hits.iter().copied())),
        per_learner: per,
    }
}

/// Run every policy on the same synthetic learners.
pub fn run(
    config: &SimConfig,
    policies: &[&dyn Policy],
    bank: &ItemBank,
    skills: &SkillTable,
) -> SimReport {
    let learners = generate_learners(config, skills);
    let ctx = Ctx {
        config,
        bank,
        skills,
        noise: ScorerNoise {
            flip: config.scorer_flip,
            low_confidence: config.scorer_low_confidence,
            accent_share: config.accent_share,
            levels: config.phone_levels,
        },
    };
    let arms = policies
        .iter()
        .map(|p| {
            let per = learners
                .iter()
                .enumerate()
                .map(|(i, l)| simulate_learner(&ctx, u32::try_from(i).unwrap_or(u32::MAX), l, *p))
                .collect();
            aggregate(config, p.name(), per)
        })
        .collect();
    SimReport {
        config: config.clone(),
        arms,
    }
}
