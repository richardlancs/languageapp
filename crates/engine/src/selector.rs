//! P2-ENG-3 exercise selector and session planning.
//!
//! Each candidate item (not yet served in the session) is scored by
//!
//! ```text
//! gain = Σ_skills priority(s) × (1 − p_mastery(s)) × learnability(s) × due_boost(s) × focus_boost(s)
//!        × band(expected_success) × ladder(kind) × l1_boost
//! ```
//!
//! * `learnability`: mean over the skill's prerequisites of `min(1, p / 0.6)`
//!   (floor 0.2), 1 without prerequisites.
//! * `due_boost` [`DUE_BOOST`] for review skills, `focus_boost` [`FOCUS_BOOST`]
//!   for focus skills.
//! * `band`: with `dist` the distance of [`predict_success`] on the target
//!   skill to a window as wide as `success_low..=success_high`,
//!   `exp(−BAND_PENALTY × (dist − best dist for the skill)) × exp(−BAND_PENALTY_ABS × dist)`:
//!   difficulty is chosen within a skill, and skills the learner can mostly
//!   succeed at are mildly preferred. The window is centred so that the
//!   session's mean expected success returns to the middle of the band (an
//!   easy pick after hard ones, and the reverse); on the first pick it is the
//!   band itself.
//! * `ladder`: the progression perception → word → minimal pair → phrase →
//!   sentence → free speech. Each `p_mastery` maps to a target rung; an item is
//!   penalised by the distance of its kind to that rung, beyond the closest kind
//!   the bank has for the skill.
//! * `l1_boost` [`L1_BOOST`] when the item is tagged with the learner's L1.
//!
//! Rules: never more than `max_same_skill_run` items in a row on one target
//! skill; in practice sessions, after `new_per_review` non-review items the next
//! slot goes to a due review skill not yet reviewed; never the same item twice,
//! except one [`ChoiceReason::Retry`] right after an attempt scored below
//! [`RETRY_BELOW`]. Ties break on content ID, so picks are deterministic.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use clearspeak_domain::{
    ChoiceReason, Item, ItemChoice, ItemKind, LearnerState, MasteryChange, MasteryState,
    SessionKind, SessionPlan, SessionStatus, SessionStep, SessionSummary, SkillId,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::EngineConfig;
use crate::bank::ItemBank;
use crate::learner::{self, predict_success};
use crate::skills::SkillTable;
use crate::{progress, scheduler};

/// A served item scored below this gets one retry.
pub const RETRY_BELOW: u8 = 40;
/// Multiplier for skills due for review.
pub const DUE_BOOST: f32 = 1.5;
/// Multiplier for the session's focus skills.
pub const FOCUS_BOOST: f32 = 1.5;
/// Multiplier for items tagged with the learner's L1.
pub const L1_BOOST: f32 = 1.1;
/// Steepness of the penalty for items further from the success window than
/// the best item of the same skill.
pub const BAND_PENALTY: f32 = 6.0;
/// Steepness of the penalty for any distance from the success window.
pub const BAND_PENALTY_ABS: f32 = 3.0;

/// Selector tunables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectorConfig {
    /// Lower bound of the target band, on the scale of
    /// [`predict_success`] (see the default for how it maps to real success).
    pub success_low: f32,
    /// Upper bound of the target band, on the scale of [`predict_success`].
    pub success_high: f32,
    /// Most items in a row on the same skill.
    pub max_same_skill_run: u8,
    /// New items per review item (interleaving).
    pub new_per_review: u8,
    /// Default session time budget, seconds.
    pub time_budget_s: u32,
    /// Default number of items per session.
    pub target_items: u16,
    /// Most focus skills per session.
    pub max_focus_skills: u8,
}

/// Defaults tuned with the `crates/sim` harness (qa/sim/reports/selector-tuning-*.md).
/// The band is applied to the engine's *predicted* success, which is
/// conservative: the learner model averages phone scores (a correct phone
/// scores about 0.85, an error at most 0.4) and the kind/level offsets are
/// steeper than in the harness. A predicted band of 0.35..0.55 gave a true
/// success rate of 74-82% (inside the 70-85% target) and the largest true
/// gain; the old 0.70..0.85 picked items that were too easy (84-90% success).
impl Default for SelectorConfig {
    fn default() -> Self {
        Self {
            success_low: 0.35,
            success_high: 0.55,
            max_same_skill_run: 3,
            new_per_review: 4,
            time_budget_s: 600,
            target_items: 20,
            max_focus_skills: 3,
        }
    }
}

/// Plan a new session: focus skills from [`progress::focus_skills`] and the
/// review skills the scheduler says are due at `now`.
pub fn plan_session(
    state: &LearnerState,
    kind: SessionKind,
    session_id: Uuid,
    now: OffsetDateTime,
    skills: &SkillTable,
    config: &EngineConfig,
) -> SessionPlan {
    let review_skills = scheduler::due_skills(state, now, &config.scheduler);
    let focus_skills = if kind == SessionKind::Review {
        Vec::new()
    } else {
        progress::focus_skills(state, skills, usize::from(config.selector.max_focus_skills))
    };
    SessionPlan {
        session_id,
        user_id: state.user_id,
        kind,
        status: SessionStatus::Active,
        time_budget_s: config.selector.time_budget_s,
        target_items: config.selector.target_items,
        focus_skills,
        review_skills,
        steps: Vec::new(),
        started_at: now,
        ended_at: None,
        lesson: None,
    }
}

/// Rung of an item kind on the progression ladder.
pub fn rung(kind: ItemKind) -> u8 {
    match kind {
        ItemKind::Perception => 0,
        ItemKind::Word => 1,
        ItemKind::MinimalPair => 2,
        ItemKind::Phrase => 3,
        ItemKind::Sentence => 4,
        ItemKind::Prompt => 5,
    }
}

/// Target rung for a mastery estimate.
pub fn target_rung(p_mastery: f32) -> u8 {
    match p_mastery {
        p if p < 0.3 => 0,
        p if p < 0.45 => 1,
        p if p < 0.6 => 2,
        p if p < 0.7 => 3,
        p if p < 0.85 => 4,
        _ => 5,
    }
}

fn target_of(item: &Item) -> Option<&SkillId> {
    item.primary_skill.as_ref().or_else(|| item.skills.first())
}

struct Ctx<'a> {
    state: &'a LearnerState,
    session: &'a SessionPlan,
    skills: &'a SkillTable,
    config: &'a EngineConfig,
    /// Centre of the success window for the next pick (session balancing).
    desired: f32,
    ps: RefCell<HashMap<SkillId, f32>>,
}

impl Ctx<'_> {
    fn p(&self, s: &SkillId) -> f32 {
        if let Some(p) = self.ps.borrow().get(s) {
            return *p;
        }
        let p = progress::p_of(self.state, self.skills, s);
        self.ps.borrow_mut().insert(s.clone(), p);
        p
    }

    fn learnability(&self, s: &SkillId) -> f32 {
        let Some(info) = self.skills.get(s) else {
            return 1.0;
        };
        if info.prerequisites.is_empty() {
            return 1.0;
        }
        let sum: f32 = info
            .prerequisites
            .iter()
            .map(|pr| (self.p(pr) / 0.6).clamp(0.2, 1.0))
            .sum();
        sum / info.prerequisites.len() as f32
    }

    fn skill_gain(&self, s: &SkillId) -> f32 {
        let l1 = self.state.l1.as_deref();
        let due = if self.session.review_skills.contains(s) {
            DUE_BOOST
        } else {
            1.0
        };
        let focus = if self.session.focus_skills.contains(s) {
            FOCUS_BOOST
        } else {
            1.0
        };
        self.skills.priority(s, l1) * (1.0 - self.p(s)) * self.learnability(s) * due * focus
    }

    /// Distance of an expected success to the (session-centred) window.
    fn band_dist(&self, expected: f32) -> f32 {
        let half =
            (self.config.selector.success_high - self.config.selector.success_low).abs() / 2.0;
        let (lo, hi) = (self.desired - half, self.desired + half);
        if expected < lo {
            lo - expected
        } else if expected > hi {
            expected - hi
        } else {
            0.0
        }
    }

    fn mastery(&self, s: &SkillId) -> MasteryState {
        learner::mastery_or_prior(self.state, s, self.skills, &self.config.learner)
    }
}

/// Expected success the next pick should have so that the session's mean
/// expected success returns to the middle of the band: `mid × (n + 1) − Σ`,
/// over the non-retry steps served so far (re-predicted from the current state).
fn desired_success(cx: &Ctx<'_>, bank: &ItemBank) -> f32 {
    let sel = &cx.config.selector;
    let mid = (sel.success_low + sel.success_high) / 2.0;
    let (mut n, mut sum) = (0.0f32, 0.0f32);
    for step in cx
        .session
        .steps
        .iter()
        .filter(|s| s.reason != ChoiceReason::Retry)
    {
        if let Some(item) = bank.get(step.item_id) {
            n += 1.0;
            sum += learner::predict_from_p(cx.p(&step.skill_id), item);
        }
    }
    (mid * (n + 1.0) - sum).clamp(0.05, 0.99)
}

struct Scored<'a> {
    item: &'a Item,
    target: &'a SkillId,
    tk: usize,
    ix: usize,
    gain: f32,
    expected: f32,
    rung_dist: u8,
}

/// Steps in a row (most recent first) on `skill`.
fn trailing_run(session: &SessionPlan, skill: &SkillId) -> usize {
    session
        .steps
        .iter()
        .rev()
        .take_while(|s| &s.skill_id == skill)
        .count()
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => String::new(),
    }
}

fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Perception => "listening exercise",
        ItemKind::Word => "word",
        ItemKind::MinimalPair => "word pair",
        ItemKind::Phrase => "phrase",
        ItemKind::Sentence => "sentence",
        ItemKind::Prompt => "free-speaking prompt",
    }
}

/// The learner-facing "why this" sentence. English only until Phase 3 (i18n).
pub fn why_text(
    reason: ChoiceReason,
    skill: &SkillId,
    kind: ItemKind,
    skills: &SkillTable,
    _ui_lang: &str,
) -> String {
    let name = lower_first(&skills.display_name(skill));
    match reason {
        ChoiceReason::Focus => format!("Focus: {name} is one of your top sounds to improve."),
        ChoiceReason::Review => format!("Review: {name} is due today."),
        ChoiceReason::Progression => {
            format!("Next step: {name} in a {}.", kind_name(kind))
        }
        ChoiceReason::Retry => "Let's try that one again.".to_owned(),
        ChoiceReason::Placement => "This helps us find your focus sounds.".to_owned(),
        ChoiceReason::Explore => format!("New: let's see how you do with {name}."),
    }
}

/// Pick the next item, or `None` when the session should end. Does not record
/// the pick (call [`record_served`]). Never returns an item already served in
/// this session unless the reason is `Retry`.
pub fn next_item(
    state: &LearnerState,
    session: &SessionPlan,
    bank: &ItemBank,
    skills: &SkillTable,
    config: &EngineConfig,
    ui_lang: &str,
) -> Option<ItemChoice> {
    if session.status != SessionStatus::Active
        || session.steps.len() >= usize::from(session.target_items)
    {
        return None;
    }
    let mut cx = Ctx {
        state,
        session,
        skills,
        config,
        desired: 0.0,
        ps: RefCell::default(),
    };
    cx.desired = desired_success(&cx, bank);
    let max_run = usize::from(config.selector.max_same_skill_run.max(1));

    // Retry once after a poor attempt.
    if let Some(last) = session.steps.last()
        && last.reason != ChoiceReason::Retry
        && last.overall_0_100.is_some_and(|o| o < RETRY_BELOW)
        && trailing_run(session, &last.skill_id) < max_run
        && let Some(item) = bank.get(last.item_id)
    {
        let m = cx.mastery(&last.skill_id);
        return Some(ItemChoice {
            item_id: item.id,
            content_id: item.content_id.clone(),
            skill_id: last.skill_id.clone(),
            reason: ChoiceReason::Retry,
            why: why_text(
                ChoiceReason::Retry,
                &last.skill_id,
                item.kind,
                skills,
                ui_lang,
            ),
            expected_success: predict_success(&m, item),
            gain: 0.0,
        });
    }

    let served: BTreeSet<Uuid> = session.steps.iter().map(|s| s.item_id).collect();
    let blocked: Option<&SkillId> = session
        .steps
        .last()
        .map(|s| &s.skill_id)
        .filter(|s| trailing_run(session, s) >= max_run);
    let reviewed: BTreeSet<&SkillId> = session
        .steps
        .iter()
        .filter(|s| s.reason == ChoiceReason::Review)
        .map(|s| &s.skill_id)
        .collect();
    let pending_reviews: Vec<&SkillId> = session
        .review_skills
        .iter()
        .filter(|s| !reviewed.contains(s))
        .collect();
    let since_review = session
        .steps
        .iter()
        .rev()
        .take_while(|s| s.reason != ChoiceReason::Review)
        .filter(|s| s.reason != ChoiceReason::Retry)
        .count();
    let review_slot = !pending_reviews.is_empty()
        && match session.kind {
            SessionKind::Review => true,
            _ => since_review >= usize::from(config.selector.new_per_review.max(1)),
        };

    let l1 = state.l1.as_deref();
    // Per-skill quantities once per call, on the bank's dense skill index.
    let list = bank.skill_list();
    let p_k: Vec<f32> = list.iter().map(|s| cx.p(s)).collect();
    let gain_k: Vec<f32> = list.iter().map(|s| cx.skill_gain(s)).collect();
    let blocked_k: Option<usize> = blocked.and_then(|b| list.iter().position(|s| s == b));
    let mut scored: Vec<Scored<'_>> = Vec::new();
    for (i, item) in bank.items().iter().enumerate() {
        let Some(tk) = bank.item_target_ix(i) else {
            continue;
        };
        if Some(tk) == blocked_k || served.contains(&item.id) {
            continue;
        }
        let base: f32 = bank.item_skill_ix(i).iter().map(|&k| gain_k[k]).sum();
        let expected = learner::predict_from_p(p_k[tk], item);
        let l1_boost = if l1.is_some_and(|l| item.l1_tags.iter().any(|t| t == l)) {
            L1_BOOST
        } else {
            1.0
        };
        scored.push(Scored {
            item,
            target: &list[tk],
            tk,
            ix: i,
            gain: base * l1_boost,
            expected,
            rung_dist: rung(item.kind).abs_diff(target_rung(p_k[tk])),
        });
    }

    // Band and ladder: distance to the success window and to the target rung,
    // each beyond the best the bank offers for the skill (difficulty is chosen
    // within a skill); a milder absolute band term also prefers skills the
    // learner can mostly succeed at.
    let mut best: Vec<(u8, f32)> = vec![(u8::MAX, f32::INFINITY); list.len()];
    for c in &scored {
        let b = cx.band_dist(c.expected);
        let e = &mut best[c.tk];
        *e = (e.0.min(c.rung_dist), e.1.min(b));
    }
    for c in &mut scored {
        let (best_rung, best_band) = best[c.tk];
        let excess = f32::from(c.rung_dist - best_rung);
        let b = cx.band_dist(c.expected);
        c.gain *= (-BAND_PENALTY * (b - best_band)).exp() * (-BAND_PENALTY_ABS * b).exp()
            / (1.0 + 0.5 * excess);
        c.gain = c.gain.max(0.0);
    }

    let pick = |pool: &mut dyn Iterator<Item = &Scored<'_>>| -> Option<usize> {
        let mut best: Option<(usize, &Scored<'_>)> = None;
        for (i, c) in pool.enumerate() {
            let better = match best {
                None => true,
                Some((_, b)) => {
                    c.gain > b.gain
                        || (c.gain == b.gain
                            && (c.item.content_id.as_str(), c.item.id)
                                < (b.item.content_id.as_str(), b.item.id))
                }
            };
            if better {
                best = Some((i, c));
            }
        }
        best.map(|(i, _)| i)
    };

    // The pending review skill an item exercises (its target first), if any.
    let review_skill_of = |c: &Scored<'_>| -> Option<usize> {
        if pending_reviews.contains(&c.target) {
            return Some(c.tk);
        }
        bank.item_skill_ix(c.ix)
            .iter()
            .copied()
            .find(|&k| pending_reviews.contains(&&list[k]))
    };
    let mut chosen: Option<(&Scored<'_>, Option<&SkillId>)> = None;
    if review_slot {
        // Items targeting a due skill; else any item exercising one.
        let mut pool: Vec<&Scored<'_>> = scored
            .iter()
            .filter(|c| pending_reviews.contains(&c.target))
            .collect();
        if pool.is_empty() {
            pool = scored
                .iter()
                .filter(|c| review_skill_of(c).is_some())
                .collect();
        }
        if let Some(i) = pick(&mut pool.iter().copied()) {
            chosen = Some((pool[i], review_skill_of(pool[i]).map(|k| &list[k])));
        } else if session.kind == SessionKind::Review {
            return None;
        }
    } else if session.kind == SessionKind::Review && !session.review_skills.is_empty() {
        // All due skills reviewed: the review session is over.
        return None;
    }
    if chosen.is_none() {
        let pool: Vec<&Scored<'_>> = scored.iter().collect();
        chosen = pick(&mut pool.iter().copied()).map(|i| (pool[i], None));
    }
    let (c, review_skill) = chosen?;

    let m = cx.mastery(c.target);
    let skill_id = review_skill.unwrap_or(c.target);
    let reason = if review_skill.is_some() {
        ChoiceReason::Review
    } else if session.focus_skills.contains(c.target) {
        ChoiceReason::Focus
    } else if session.review_skills.contains(c.target) && !reviewed.contains(c.target) {
        ChoiceReason::Review
    } else if m.attempts == 0 {
        ChoiceReason::Explore
    } else {
        ChoiceReason::Progression
    };
    Some(ItemChoice {
        item_id: c.item.id,
        content_id: c.item.content_id.clone(),
        skill_id: skill_id.clone(),
        reason,
        why: why_text(reason, skill_id, c.item.kind, skills, ui_lang),
        expected_success: c.expected,
        gain: c.gain,
    })
}

/// Record that a choice was served.
pub fn record_served(session: &mut SessionPlan, choice: &ItemChoice, now: OffsetDateTime) {
    session.steps.push(SessionStep {
        item_id: choice.item_id,
        skill_id: choice.skill_id.clone(),
        reason: choice.reason,
        served_at: now,
        attempt_id: None,
        overall_0_100: None,
        skipped: false,
    });
}

/// Attach a scored attempt to the latest pending step for `item_id`.
/// Returns false if there is none (for example already recorded).
pub fn record_result(
    session: &mut SessionPlan,
    item_id: Uuid,
    attempt_id: Uuid,
    overall_0_100: u8,
) -> bool {
    if session
        .steps
        .iter()
        .any(|s| s.attempt_id == Some(attempt_id))
    {
        return false;
    }
    match session
        .steps
        .iter_mut()
        .rev()
        .find(|s| s.item_id == item_id && s.attempt_id.is_none() && !s.skipped)
    {
        Some(step) => {
            step.attempt_id = Some(attempt_id);
            step.overall_0_100 = Some(overall_0_100);
            true
        }
        None => false,
    }
}

/// Mark the latest pending step skipped. Returns false if there is none.
pub fn record_skip(session: &mut SessionPlan) -> bool {
    match session.steps.last_mut() {
        Some(step) if step.attempt_id.is_none() && !step.skipped => {
            step.skipped = true;
            true
        }
        _ => false,
    }
}

/// True when the session is over (ended, item target reached, or time budget used).
pub fn is_finished(session: &SessionPlan, now: OffsetDateTime) -> bool {
    let answered = session
        .steps
        .iter()
        .filter(|s| s.attempt_id.is_some() || s.skipped)
        .count();
    session.status != SessionStatus::Active
        || answered >= usize::from(session.target_items)
        || (now - session.started_at).whole_seconds() >= i64::from(session.time_budget_s)
}

/// End-of-session summary: counts, duration, mean overall score, distinct
/// skills practiced (first-served order) and the change in `p_mastery` of
/// every skill whose estimate moved, largest change first. Skills with no
/// state in `before` are left out (their L1 prior is not stored in the state;
/// the caller can seed `before` with [`learner::initial_mastery`]).
pub fn summarize(
    session: &SessionPlan,
    before: &LearnerState,
    after: &LearnerState,
    now: OffsetDateTime,
) -> SessionSummary {
    let end = session.ended_at.unwrap_or(now);
    let scored: Vec<u8> = session
        .steps
        .iter()
        .filter(|s| s.attempt_id.is_some())
        .filter_map(|s| s.overall_0_100)
        .collect();
    let completed = session
        .steps
        .iter()
        .filter(|s| s.attempt_id.is_some())
        .count();
    let average = (!scored.is_empty()).then(|| {
        let sum: u32 = scored.iter().map(|&o| u32::from(o)).sum();
        u8::try_from((sum + scored.len() as u32 / 2) / scored.len() as u32).unwrap_or(100)
    });
    let mut skills_practiced: Vec<SkillId> = Vec::new();
    for s in session.steps.iter().filter(|s| s.attempt_id.is_some()) {
        if !skills_practiced.contains(&s.skill_id) {
            skills_practiced.push(s.skill_id.clone());
        }
    }
    let mut mastery_changes: Vec<MasteryChange> = after
        .skills
        .iter()
        .filter_map(|(id, m)| {
            let b = before.skills.get(id)?;
            ((m.p_mastery - b.p_mastery).abs() > 1e-6).then(|| MasteryChange {
                skill_id: id.clone(),
                p_before: b.p_mastery,
                p_after: m.p_mastery,
            })
        })
        .collect();
    mastery_changes.sort_by(|a, b| {
        (b.p_after - b.p_before)
            .abs()
            .total_cmp(&(a.p_after - a.p_before).abs())
            .then_with(|| a.skill_id.cmp(&b.skill_id))
    });
    SessionSummary {
        session_id: session.session_id,
        kind: session.kind,
        items_completed: u32::try_from(completed).unwrap_or(u32::MAX),
        duration_s: u32::try_from((end - session.started_at).whole_seconds().max(0))
            .unwrap_or(u32::MAX),
        average_overall_0_100: average,
        skills_practiced,
        mastery_changes,
        lesson: None,
        streak: None,
    }
}

/// An `ItemChoice` for an item, targeting its primary (else first) skill.
pub(crate) fn choice_for(item: &Item, reason: ChoiceReason, why: &str) -> Option<ItemChoice> {
    let skill_id = target_of(item)?.clone();
    Some(ItemChoice {
        item_id: item.id,
        content_id: item.content_id.clone(),
        skill_id,
        reason,
        why: why.to_owned(),
        expected_success: 0.5,
        gain: 0.0,
    })
}
