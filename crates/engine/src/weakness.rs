//! Word-level weakness (API 1.4 practice words) and the lesson planners.
//!
//! **Weakness** of an item the learner has attempted (all terms in 0..1):
//!
//! ```text
//! miss_j  = 0.6 · (1 − overall_j / 100) + 0.4 · (phone errors_j / judged phones_j)
//! w_j     = 0.5^(age_j / half_life_days)                       (recency, like learner.rs)
//! E       = (Σ w_j · miss_j + k₀ · m₀) / (Σ w_j + k₀)          (shrunk to the prior miss m₀)
//! P       = 0.7 · max_s (1 − p_s) + 0.3 · mean_s (1 − p_s)      (over the item's skills)
//! F       = 1 − min_s R_s(now) for FSRS-scheduled skills, else 1 − 0.5^(days since / forget_half_life)
//! W       = w_error · E + w_phone · P + w_forget · F
//! W      += l1_boost · (1 − W)    when the learner's L1 profile flags one of the item's skills
//! ```
//!
//! An item never attempted gets `W = unseen_discount · (P + L1 boost)`. Ranking is by `W`
//! descending, then seen before unseen, older practice first, then content ID and item ID,
//! so it is deterministic. `p_s` is the learner's estimate or the L1 prior.
//!
//! **Planners** build the queue of a lesson session (served in order by the session's
//! `next`): [`plan_authored_lesson`] (listed items + 2-3 interleaved practice words) and
//! [`plan_generated_lesson`] (For you: two weakest skills, weak words first, ladder,
//! closing on the easiest item: peak-end).

use std::collections::{BTreeMap, BTreeSet};

use clearspeak_domain::{
    ChoiceReason, Item, ItemChoice, ItemKind, LearnerState, Phoneme, PracticeReason, SkillId,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::EngineConfig;
use crate::bank::ItemBank;
use crate::learner::{days_between, finite01, predict_from_p};
use crate::progress::p_of;
use crate::scheduler::{self, SchedulerConfig};
use crate::selector::{rung, target_rung};
use crate::skills::{PRIOR_UNLISTED, SkillTable};

/// Word-weakness tunables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeaknessConfig {
    /// Half-life of an attempt's weight, days.
    pub half_life_days: f32,
    /// Prior miss rate the error term shrinks to.
    pub prior_miss: f32,
    /// Weight of that prior (pseudo-attempts).
    pub prior_weight: f32,
    /// Weight of the error term.
    pub w_error: f32,
    /// Weight of the phone-mastery term.
    pub w_phone: f32,
    /// Weight of the forgetting term.
    pub w_forget: f32,
    /// Half-life of the fallback forgetting term (no FSRS state), days.
    pub forget_half_life_days: f32,
    /// Share of the remaining distance to 1 added for L1-flagged items.
    pub l1_boost: f32,
    /// Factor for items never attempted.
    pub unseen_discount: f32,
    /// A miss at least this large is a miss for `recent_misses`.
    pub miss_threshold: f32,
    /// "Recent" for `recent_misses`, days.
    pub recent_days: f32,
}

impl Default for WeaknessConfig {
    fn default() -> Self {
        Self {
            half_life_days: 14.0,
            prior_miss: 0.3,
            prior_weight: 0.5,
            w_error: 0.5,
            w_phone: 0.3,
            w_forget: 0.2,
            forget_half_life_days: 14.0,
            l1_boost: 0.15,
            unseen_discount: 0.6,
            miss_threshold: 0.5,
            recent_days: 7.0,
        }
    }
}

/// One scored attempt on an item, as the weakness engine sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptObs {
    /// When it was scored.
    pub at: OffsetDateTime,
    /// Overall score.
    pub overall_0_100: u8,
    /// Phones with a confident verdict.
    pub judged_phones: u16,
    /// Expected phones of the confident error verdicts.
    pub error_phones: Vec<Phoneme>,
    /// Phase 5A: expected phones of the confident `accented` verdicts (empty for
    /// results stored before 5A).
    pub accented_phones: Vec<Phoneme>,
}

/// Phase 5A: how much an accented phone counts as a miss, against 1.0 for a wrong one.
pub const ACCENTED_MISS_WEIGHT: f32 = 0.4;
/// Phase 5A: weak-sound score added per accented phone of a recent attempt
/// (a wrong phone adds 0.2).
pub const ACCENTED_WEAK_WEIGHT: f32 = 0.08;

impl AttemptObs {
    /// Miss of this attempt, 0 (perfect) to 1.
    pub fn miss(&self) -> f32 {
        let overall = 1.0 - f32::from(self.overall_0_100.min(100)) / 100.0;
        let phones = if self.judged_phones == 0 {
            overall
        } else {
            ((self.error_phones.len() as f32
                + ACCENTED_MISS_WEIGHT * self.accented_phones.len() as f32)
                / f32::from(self.judged_phones))
            .min(1.0)
        };
        finite01(0.6 * overall + 0.4 * phones)
    }
}

/// An item's weakness for one learner.
#[derive(Debug, Clone, PartialEq)]
pub struct WordWeakness {
    /// Item.
    pub item_id: Uuid,
    /// Content ID.
    pub content_id: String,
    /// Kind.
    pub kind: ItemKind,
    /// Text.
    pub text: String,
    /// Weakness, 0..1.
    pub weakness: f32,
    /// Reasons, strongest first (never empty).
    pub reasons: Vec<PracticeReason>,
    /// Latest attempt.
    pub last_practiced_at: Option<OffsetDateTime>,
    /// Weakest phones first.
    pub weak_phones: Vec<Phoneme>,
    /// Scored attempts.
    pub attempts: u32,
}

impl WordWeakness {
    /// True when the learner has attempted it.
    pub fn seen(&self) -> bool {
        self.attempts > 0
    }
}

/// Recency-weighted miss rate `E` (see the module docs).
pub fn error_rate(history: &[AttemptObs], now: OffsetDateTime, cfg: &WeaknessConfig) -> f32 {
    let (mut num, mut den) = (cfg.prior_weight * cfg.prior_miss, cfg.prior_weight);
    for a in history {
        let age = days_between(a.at, now).max(0.0);
        let w = if cfg.half_life_days > 0.0 {
            0.5f32.powf(age / cfg.half_life_days)
        } else {
            1.0
        };
        num += w * a.miss();
        den += w;
    }
    if den > 0.0 { finite01(num / den) } else { 0.0 }
}

/// Phones a skill is about (contrasts name both).
fn phones_of(skill: &SkillId) -> Vec<Phoneme> {
    match skill {
        SkillId::Phone { phone, .. } => vec![*phone],
        SkillId::Contrast { a, b } => vec![*a, *b],
        _ => Vec::new(),
    }
}

/// True when the learner's L1 profile lists the skill as a likely error.
pub fn l1_flagged(skills: &SkillTable, skill: &SkillId, l1: Option<&str>) -> bool {
    let Some(l1) = l1 else { return false };
    skills
        .get(skill)
        .and_then(|s| s.l1_priors.get(l1))
        .is_some_and(|&p| p < PRIOR_UNLISTED - 0.05)
}

/// Weakness of one item. `history` is the learner's scored attempts on it (any order).
pub fn item_weakness(
    item: &Item,
    history: &[AttemptObs],
    state: &LearnerState,
    skills: &SkillTable,
    sched: &SchedulerConfig,
    now: OffsetDateTime,
    cfg: &WeaknessConfig,
) -> WordWeakness {
    let l1 = state.l1.as_deref();
    // Phone-mastery term.
    let gaps: Vec<(f32, &SkillId)> = item
        .skills
        .iter()
        .map(|s| (finite01(1.0 - p_of(state, skills, s)), s))
        .collect();
    let p_term = if gaps.is_empty() {
        0.0
    } else {
        let max = gaps.iter().map(|g| g.0).fold(0.0f32, f32::max);
        let mean = gaps.iter().map(|g| g.0).sum::<f32>() / gaps.len() as f32;
        0.7 * max + 0.3 * mean
    };
    let flagged = item.skills.iter().any(|s| l1_flagged(skills, s, l1));
    let last = history.iter().map(|a| a.at).max();
    let attempts = u32::try_from(history.len()).unwrap_or(u32::MAX);

    // Weak phones: mastery gap of the skills naming them, plus recent error verdicts.
    let mut phone_score: BTreeMap<Phoneme, f32> = BTreeMap::new();
    for (gap, s) in &gaps {
        for ph in phones_of(s) {
            let e = phone_score.entry(ph).or_insert(0.0);
            *e = e.max(*gap);
        }
    }
    let mut recent: Vec<&AttemptObs> = history.iter().collect();
    recent.sort_by_key(|a| std::cmp::Reverse(a.at));
    for a in recent.iter().take(3) {
        for ph in &a.error_phones {
            *phone_score.entry(*ph).or_insert(0.0) += 0.2;
        }
        for ph in &a.accented_phones {
            *phone_score.entry(*ph).or_insert(0.0) += ACCENTED_WEAK_WEIGHT;
        }
    }
    let mut weak: Vec<(f32, Phoneme)> = phone_score
        .into_iter()
        .filter(|(_, s)| *s >= 0.4)
        .map(|(p, s)| (s, p))
        .collect();
    weak.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let weak_phones: Vec<Phoneme> = weak.into_iter().take(3).map(|(_, p)| p).collect();

    let (weakness, mut scored_reasons) = if history.is_empty() {
        let mut w = p_term;
        if flagged {
            w += cfg.l1_boost * (1.0 - w);
        }
        (
            finite01(cfg.unseen_discount * w),
            vec![(2.0, PracticeReason::NewWord)],
        )
    } else {
        let e = error_rate(history, now, cfg);
        let scheduled: Vec<f32> = item
            .skills
            .iter()
            .filter_map(|s| state.skills.get(s))
            .filter(|m| m.stability > 0.0)
            .map(|m| scheduler::retrievability(m, now, sched))
            .collect();
        let days = last.map_or(0.0, |l| days_between(l, now).max(0.0));
        let f = if scheduled.is_empty() {
            if cfg.forget_half_life_days > 0.0 {
                1.0 - 0.5f32.powf(days / cfg.forget_half_life_days)
            } else {
                0.0
            }
        } else {
            1.0 - scheduled.iter().copied().fold(1.0f32, f32::min)
        };
        let f = finite01(f);
        let mut w = cfg.w_error * e + cfg.w_phone * p_term + cfg.w_forget * f;
        if flagged {
            w += cfg.l1_boost * (1.0 - w);
        }
        let recent_miss = history
            .iter()
            .any(|a| a.miss() >= cfg.miss_threshold && days_between(a.at, now) <= cfg.recent_days);
        let mut r = Vec::new();
        if recent_miss || e >= 0.45 {
            r.push((cfg.w_error * e + 0.01, PracticeReason::RecentMisses));
        }
        if f >= 0.3 {
            r.push((cfg.w_forget * f, PracticeReason::NotPracticedLately));
        }
        (finite01(w), r)
    };
    if p_term >= 0.45 && !weak_phones.is_empty() {
        scored_reasons.push((cfg.w_phone * p_term, PracticeReason::WeakPhones));
    }
    scored_reasons.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut reasons: Vec<PracticeReason> = scored_reasons.into_iter().map(|(_, r)| r).collect();
    if flagged {
        reasons.push(PracticeReason::L1Pattern);
    }
    if reasons.is_empty() {
        reasons.push(PracticeReason::WeakPhones);
    }
    WordWeakness {
        item_id: item.id,
        content_id: item.content_id.clone(),
        kind: item.kind,
        text: item.text.clone(),
        weakness,
        reasons,
        last_practiced_at: last,
        weak_phones,
        attempts,
    }
}

/// True for the item kinds listed as practice words (words and word pairs).
pub fn is_word_kind(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Word | ItemKind::MinimalPair)
}

fn rank_cmp(a: &WordWeakness, b: &WordWeakness) -> std::cmp::Ordering {
    b.weakness
        .total_cmp(&a.weakness)
        .then_with(|| b.seen().cmp(&a.seen()))
        .then_with(|| a.last_practiced_at.cmp(&b.last_practiced_at))
        .then_with(|| a.content_id.cmp(&b.content_id))
        .then_with(|| a.item_id.cmp(&b.item_id))
}

/// Every word and word-pair item of the bank ranked by weakness (see the module docs).
/// `histories` holds the learner's scored attempts per item ID.
pub fn rank_words(
    bank: &ItemBank,
    histories: &BTreeMap<Uuid, Vec<AttemptObs>>,
    state: &LearnerState,
    skills: &SkillTable,
    config: &EngineConfig,
    now: OffsetDateTime,
) -> Vec<WordWeakness> {
    let empty = Vec::new();
    let mut out: Vec<WordWeakness> = bank
        .items()
        .iter()
        .filter(|i| is_word_kind(i.kind))
        .map(|i| {
            let h = histories.get(&i.id).unwrap_or(&empty);
            item_weakness(
                i,
                h,
                state,
                skills,
                &config.scheduler,
                now,
                &config.weakness,
            )
        })
        .collect();
    out.sort_by(rank_cmp);
    out
}

fn target(item: &Item) -> Option<&SkillId> {
    item.primary_skill.as_ref().or_else(|| item.skills.first())
}

fn pick(
    item: &Item,
    reason: ChoiceReason,
    why: String,
    state: &LearnerState,
    skills: &SkillTable,
) -> Option<ItemChoice> {
    let skill = target(item)?.clone();
    Some(pick_as(item, skill, reason, why, state, skills))
}

/// A pick reported under `skill` (the lesson's sound) rather than the item's own target.
fn pick_as(
    item: &Item,
    skill: SkillId,
    reason: ChoiceReason,
    why: String,
    state: &LearnerState,
    skills: &SkillTable,
) -> ItemChoice {
    let p = p_of(state, skills, target(item).unwrap_or(&skill));
    ItemChoice {
        item_id: item.id,
        content_id: item.content_id.clone(),
        why: clamp_why(why),
        skill_id: skill,
        reason,
        expected_success: predict_from_p(p, item),
        gain: 0.0,
    }
}

/// The first of the item's skills found in `scopes` (searched in order), if any.
fn skill_in<'a>(item: &'a Item, scopes: &[&[SkillId]]) -> Option<&'a SkillId> {
    scopes
        .iter()
        .find_map(|scope| item.skills.iter().find(|s| scope.contains(s)))
}

/// Inputs of [`plan_authored_lesson`] that describe the lesson.
pub struct LessonScope<'a> {
    /// Skills the lesson trains (named in every pick's `why`).
    pub lesson_skills: &'a [SkillId],
    /// Skills the course trains (practice words must exercise one).
    pub course_skills: &'a [SkillId],
    /// Items that may be served (for example: they have reference audio).
    pub playable: &'a dyn Fn(&Item) -> bool,
}

/// `ItemChoice.why` is at most 160 characters.
fn clamp_why(why: String) -> String {
    if why.chars().count() > 160 {
        why.chars().take(159).collect::<String>() + "…"
    } else {
        why
    }
}

fn word_why(w: &WordWeakness) -> String {
    match w.reasons.first() {
        Some(PracticeReason::RecentMisses) => {
            format!("Practice word: \"{}\" was hard last time.", w.text)
        }
        Some(PracticeReason::NotPracticedLately) => {
            format!("Practice word: \"{}\" is fading, let's refresh it.", w.text)
        }
        _ => format!(
            "Practice word: \"{}\" uses sounds you are working on.",
            w.text
        ),
    }
}

/// Queue of an authored lesson: its listed items that are `playable`, in order, with up
/// to [`crate::courses::review_slots`] practice words interleaved at even spacing, the
/// lesson never starting on one. Practice words are the weakest of `ranked` that are
/// playable, not in the lesson and exercise one of the course's skills; when fewer
/// qualify, fewer are used (never an off-topic word). None repeats; at most
/// `listed + 3` items. Every pick is reported under the lesson's (else the course's)
/// skill, and its `why` names that sound.
pub fn plan_authored_lesson(
    listed: &[&Item],
    ranked: &[WordWeakness],
    scope: &LessonScope<'_>,
    bank: &ItemBank,
    state: &LearnerState,
    skills: &SkillTable,
) -> Vec<ItemChoice> {
    let listed: Vec<&Item> = listed
        .iter()
        .copied()
        .filter(|i| (scope.playable)(i))
        .collect();
    let lesson_ids: BTreeSet<Uuid> = listed.iter().map(|i| i.id).collect();
    let k = crate::courses::review_slots(listed.len());
    let mut chosen: Vec<(&WordWeakness, &Item)> = Vec::with_capacity(k);
    for w in ranked {
        if chosen.len() >= k {
            break;
        }
        let Some(item) = bank.get(w.item_id) else {
            continue;
        };
        if lesson_ids.contains(&item.id)
            || chosen.iter().any(|(c, _)| c.item_id == item.id)
            || skill_in(item, &[scope.course_skills]).is_none()
            || !(scope.playable)(item)
        {
            continue;
        }
        chosen.push((w, item));
    }
    let fallback = scope
        .lesson_skills
        .first()
        .or_else(|| scope.course_skills.first());
    let label = |item: &Item| -> Option<SkillId> {
        skill_in(item, &[scope.lesson_skills, scope.course_skills])
            .or(fallback)
            .or_else(|| target(item))
            .cloned()
    };
    let n = listed.len();
    let k = chosen.len();
    // Review j goes after lesson item floor((j+1)·n/(k+1)) (1-based), never first.
    let slots: Vec<usize> = (0..k).map(|j| ((j + 1) * n / (k + 1)).max(1)).collect();
    let mut out = Vec::with_capacity(n + k);
    let mut next_review = 0;
    for (i, item) in listed.iter().enumerate() {
        if let Some(skill) = label(item) {
            let why = format!("Lesson focus: {}.", skills.display_name(&skill));
            out.push(pick_as(
                item,
                skill,
                ChoiceReason::Focus,
                why,
                state,
                skills,
            ));
        }
        while next_review < k && slots[next_review] == i + 1 {
            let (w, item) = chosen[next_review];
            if let Some(skill) = label(item) {
                let why = format!(
                    "Practice word: \"{}\" uses {}.",
                    w.text,
                    skills.display_name(&skill)
                );
                out.push(pick_as(
                    item,
                    skill,
                    ChoiceReason::Review,
                    why,
                    state,
                    skills,
                ));
            }
            next_review += 1;
        }
    }
    out
}

/// The `n` weakest skills the bank has items for, by `priority × (1 − p)` (priority
/// floored at 0.05 so unknown skills still rank), ties by skill ID.
pub fn weakest_skills(
    state: &LearnerState,
    bank: &ItemBank,
    skills: &SkillTable,
    n: usize,
) -> Vec<SkillId> {
    let l1 = state.l1.as_deref();
    let targets: BTreeSet<&SkillId> = bank
        .items()
        .iter()
        .filter(|i| i.kind != ItemKind::Prompt)
        .filter_map(target)
        .filter(|s| skills.is_empty() || skills.get(s).is_some())
        .collect();
    let mut ranked: Vec<(f32, &SkillId)> = targets
        .into_iter()
        .map(|s| {
            let p = p_of(state, skills, s);
            (skills.priority(s, l1).max(0.05) * (1.0 - p), s)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    ranked.into_iter().take(n).map(|(_, s)| s.clone()).collect()
}

/// A For you lesson: the [`crate::courses::FOR_YOU_SKILLS`] weakest skills (more when
/// the bank has too few items on them), then `n` items:
///
/// 1. the closing item is reserved first: the pool item with the highest predicted
///    success (an easy win to end on);
/// 2. up to 2 weak words: the weakest ranked words on those skills;
/// 3. the rest climbs the ladder from the skills' target rung, alternating skills,
///    ordered by rung;
/// 4. the closing item last.
///
/// Returns the skills and the queue (no item twice; fewer than `n` only when the bank is small).
pub fn plan_generated_lesson(
    state: &LearnerState,
    bank: &ItemBank,
    ranked: &[WordWeakness],
    skills: &SkillTable,
    n: usize,
    playable: &dyn Fn(&Item) -> bool,
) -> (Vec<SkillId>, Vec<ItemChoice>) {
    let all_skills = weakest_skills(state, bank, skills, usize::MAX);
    let mut chosen: Vec<SkillId> = Vec::new();
    let mut pool: Vec<&Item> = Vec::new();
    for s in &all_skills {
        if chosen.len() >= crate::courses::FOR_YOU_SKILLS && pool.len() >= n {
            break;
        }
        chosen.push(s.clone());
        pool.extend(
            bank.items()
                .iter()
                .filter(|i| i.kind != ItemKind::Prompt && target(i) == Some(s) && playable(i)),
        );
    }
    if pool.is_empty() || n == 0 {
        return (chosen, Vec::new());
    }
    let p_for = |i: &Item| target(i).map_or(0.5, |s| p_of(state, skills, s));
    let expected = |i: &Item| predict_from_p(p_for(i), i);
    let key = |i: &Item| (i.content_id.clone(), i.id);

    // 1. Closing item: highest predicted success.
    let closing = pool
        .iter()
        .copied()
        .max_by(|a, b| {
            expected(a)
                .total_cmp(&expected(b))
                .then_with(|| key(b).cmp(&key(a)))
        })
        .expect("pool is not empty");
    let mut used: BTreeSet<Uuid> = BTreeSet::from([closing.id]);
    let mut out: Vec<ItemChoice> = Vec::with_capacity(n);
    let body = n.saturating_sub(1);

    // 2. Weak words first.
    for w in ranked {
        if out.len() >= body.min(2) {
            break;
        }
        let Some(item) = bank.get(w.item_id) else {
            continue;
        };
        if used.contains(&item.id)
            || !playable(item)
            || !target(item).is_some_and(|s| chosen.contains(s))
        {
            continue;
        }
        if let Some(c) = pick(item, ChoiceReason::Focus, word_why(w), state, skills) {
            used.insert(item.id);
            out.push(c);
        }
    }

    // 3. The ladder.
    let start = chosen
        .iter()
        .take(crate::courses::FOR_YOU_SKILLS)
        .map(|s| target_rung(p_of(state, skills, s)))
        .min()
        .unwrap_or(0)
        .min(4);
    let top = (start + 3).min(4);
    let m = body.saturating_sub(out.len());
    let mut ladder: Vec<&Item> = Vec::with_capacity(m);
    for j in 0..m {
        let want = if m <= 1 {
            start
        } else {
            start + u8::try_from(j * usize::from(top - start) / (m - 1)).unwrap_or(0)
        };
        let skill = &chosen[j % chosen.len().clamp(1, crate::courses::FOR_YOU_SKILLS)];
        let best = pool
            .iter()
            .copied()
            .filter(|i| !used.contains(&i.id))
            .min_by(|a, b| {
                let ka = (
                    rung(a.kind).abs_diff(want),
                    target(a) != Some(skill),
                    a.level,
                    key(a),
                );
                let kb = (
                    rung(b.kind).abs_diff(want),
                    target(b) != Some(skill),
                    b.level,
                    key(b),
                );
                ka.cmp(&kb)
            });
        let Some(item) = best else { break };
        used.insert(item.id);
        ladder.push(item);
    }
    ladder.sort_by_key(|a| (rung(a.kind), a.level, key(a)));
    for item in ladder {
        let name = target(item)
            .map(|s| skills.display_name(s))
            .unwrap_or_default();
        if let Some(c) = pick(
            item,
            ChoiceReason::Focus,
            format!("For you: {name}, one step up the ladder."),
            state,
            skills,
        ) {
            out.push(c);
        }
    }
    // 4. Close on the easy win.
    let closing_name = target(closing)
        .map(|s| skills.display_name(s))
        .unwrap_or_default();
    if let Some(c) = pick(
        closing,
        ChoiceReason::Progression,
        format!("For you: {closing_name}, one you can nail to finish strong."),
        state,
        skills,
    ) {
        out.push(c);
    }
    (chosen, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::{CefrLevel, MasteryState};
    use std::collections::BTreeMap as Map;

    fn at(day: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + time::Duration::days(20_000 + day)
    }

    fn item(n: u128, cid: &str, kind: ItemKind, skill: &str, level: CefrLevel) -> Item {
        Item {
            id: Uuid::from_u128(n),
            content_id: cid.to_owned(),
            kind,
            text: cid.trim_start_matches("w-").to_owned(),
            phones: "TH IH1 NG K".into(),
            skills: vec![skill.parse().unwrap()],
            primary_skill: Some(skill.parse().unwrap()),
            level,
            l1_tags: vec![],
        }
    }

    fn obs(day: i64, overall: u8, errors: usize) -> AttemptObs {
        AttemptObs {
            at: at(day),
            overall_0_100: overall,
            judged_phones: 4,
            error_phones: vec![Phoneme::Th; errors],
            accented_phones: vec![],
        }
    }

    fn state() -> LearnerState {
        LearnerState::new(Uuid::nil(), Some("ja".into()), None, at(0))
    }

    fn mastery(skill: &str, p: f32) -> MasteryState {
        MasteryState {
            user_id: Uuid::nil(),
            skill_id: skill.parse().unwrap(),
            p_mastery: p,
            uncertainty: 0.1,
            stability: 0.0,
            difficulty: 0.0,
            attempts: 5,
            last_practiced_at: Some(at(0)),
            due_at: None,
            alpha: 1.0,
            beta: 1.0,
            reps: 0,
            lapses: 0,
            trend: None,
        }
    }

    fn w(item: &Item, h: &[AttemptObs], st: &LearnerState, now: i64) -> WordWeakness {
        item_weakness(
            item,
            h,
            st,
            &SkillTable::default(),
            &SchedulerConfig::default(),
            at(now),
            &WeaknessConfig::default(),
        )
    }

    fn bank() -> ItemBank {
        use CefrLevel::*;
        use ItemKind::*;
        let mut v = Vec::new();
        let mut n = 1;
        for skill in ["phone:TH", "contrast:L-R", "phone:IH"] {
            let tag = skill.replace([':', '-'], "");
            for (kind, level) in [
                (Perception, A1),
                (Word, A1),
                (Word, A2),
                (Word, B1),
                (MinimalPair, A2),
                (MinimalPair, B1),
                (Phrase, A2),
                (Sentence, B1),
                (Sentence, B2),
            ] {
                v.push(item(n, &format!("{tag}-{n:02}"), kind, skill, level));
                n += 1;
            }
        }
        ItemBank::new(v)
    }

    #[test]
    fn accented_phones_count_as_smaller_miss_than_wrong() {
        let mut none = obs(0, 90, 0);
        let mut acc = obs(0, 90, 0);
        acc.accented_phones = vec![Phoneme::Th];
        let wrong = obs(0, 90, 1);
        none.accented_phones.clear();
        assert!(acc.miss() > none.miss());
        assert!(acc.miss() < wrong.miss());
        // No accented phones: identical to the pre-5A formula.
        assert!((none.miss() - (0.6 * 0.1 + 0.0)).abs() < 1e-6);
    }

    #[test]
    fn accented_phones_keep_a_sound_in_the_weak_list() {
        let (it, st) = (
            item(1, "w-think", ItemKind::Word, "phone:TH", CefrLevel::A1),
            {
                let mut st = state();
                st.skills
                    .insert("phone:TH".parse().unwrap(), mastery("phone:TH", 0.62));
                st
            },
        );
        let clean = vec![obs(0, 85, 0)];
        let mut accented = obs(0, 85, 0);
        accented.accented_phones = vec![Phoneme::Th; 3];
        let w0 = w(&it, &clean, &st, 1);
        let w1 = w(&it, &[accented], &st, 1);
        assert!(w1.weakness > w0.weakness);
        assert!(w1.weak_phones.contains(&Phoneme::Th));
    }

    #[test]
    fn more_misses_mean_more_weakness() {
        let it = item(1, "w-think", ItemKind::Word, "phone:TH", CefrLevel::A1);
        let st = state();
        let good = [obs(-3, 90, 0), obs(-2, 90, 0), obs(-1, 90, 0)];
        let one_bad = [obs(-3, 90, 0), obs(-2, 90, 0), obs(-1, 20, 3)];
        let two_bad = [obs(-3, 90, 0), obs(-2, 20, 3), obs(-1, 20, 3)];
        let a = w(&it, &good, &st, 0).weakness;
        let b = w(&it, &one_bad, &st, 0).weakness;
        let c = w(&it, &two_bad, &st, 0).weakness;
        assert!(a < b && b < c, "{a} {b} {c}");
        // Phone errors alone (same overall) also count.
        let e0 = error_rate(&[obs(-1, 60, 0)], at(0), &WeaknessConfig::default());
        let e2 = error_rate(&[obs(-1, 60, 2)], at(0), &WeaknessConfig::default());
        assert!(e2 > e0);
        assert!(w(&it, &two_bad, &st, 0).reasons[0] == PracticeReason::RecentMisses);
    }

    #[test]
    fn old_misses_decay() {
        let cfg = WeaknessConfig::default();
        // Same last-practice time, so only the error term differs.
        let old_miss = [obs(-60, 10, 4), obs(-1, 95, 0)];
        let new_miss = [obs(-60, 95, 0), obs(-1, 10, 4)];
        assert!(error_rate(&old_miss, at(0), &cfg) < error_rate(&new_miss, at(0), &cfg));
        let it = item(1, "w-think", ItemKind::Word, "phone:TH", CefrLevel::A1);
        assert!(w(&it, &old_miss, &state(), 0).weakness < w(&it, &new_miss, &state(), 0).weakness);
        // A miss weighs half after one half-life.
        let one = [obs(0, 0, 4)];
        let e_now = error_rate(&one, at(0), &cfg);
        let e_later = error_rate(&one, at(14), &cfg);
        assert!(e_later < e_now);
        let expect = (0.5 + cfg.prior_weight * cfg.prior_miss) / (0.5 + cfg.prior_weight);
        assert!((e_later - expect).abs() < 1e-4);
    }

    #[test]
    fn forgetting_grows_with_time_since_practice() {
        let it = item(1, "w-think", ItemKind::Word, "phone:TH", CefrLevel::A1);
        let h = [obs(0, 70, 1)];
        let soon = w(&it, &h, &state(), 1);
        let later = w(&it, &h, &state(), 40);
        assert!(later.weakness > soon.weakness);
        assert!(later.reasons.contains(&PracticeReason::NotPracticedLately));
        // With an FSRS state, retrievability drives it.
        let mut st = state();
        let mut m = mastery("phone:TH", 0.5);
        m.stability = 2.0;
        st.skills.insert(m.skill_id.clone(), m);
        assert!(w(&it, &h, &st, 30).weakness > w(&it, &h, &st, 1).weakness);
    }

    #[test]
    fn unseen_items_rank_by_phones_discounted() {
        let it = item(1, "w-think", ItemKind::Word, "phone:TH", CefrLevel::A1);
        let mut st = state();
        st.skills
            .insert("phone:TH".parse().unwrap(), mastery("phone:TH", 0.2));
        let unseen = w(&it, &[], &st, 0);
        assert_eq!(unseen.reasons[0], PracticeReason::NewWord);
        assert_eq!(unseen.attempts, 0);
        let p_term = 0.8; // 0.7·0.8 + 0.3·0.8
        assert!((unseen.weakness - 0.6 * p_term).abs() < 1e-4);
        assert_eq!(unseen.weak_phones, vec![Phoneme::Th]);
    }

    #[test]
    fn ranking_is_deterministic_and_puts_bad_words_first() {
        let b = bank();
        let st = state();
        let cfg = EngineConfig::default();
        let bad = b.items()[1].id; // a TH word
        let mut h = Map::new();
        h.insert(bad, vec![obs(-1, 10, 4), obs(-2, 15, 4)]);
        let r1 = rank_words(&b, &h, &st, &SkillTable::default(), &cfg, at(0));
        let r2 = rank_words(&b, &h, &st, &SkillTable::default(), &cfg, at(0));
        assert_eq!(r1, r2);
        assert_eq!(r1[0].item_id, bad);
        assert!(r1.iter().all(|w| is_word_kind(w.kind)));
        // Equal weakness among unseen items: content ID order.
        let unseen: Vec<&WordWeakness> = r1.iter().filter(|w| !w.seen()).collect();
        for pair in unseen.windows(2) {
            if pair[0].weakness == pair[1].weakness {
                assert!(pair[0].content_id < pair[1].content_id);
            }
        }
    }

    fn all(_: &Item) -> bool {
        true
    }

    #[test]
    fn authored_plan_interleaves_on_topic_reviews_without_duplicates() {
        let b = bank();
        let st = state();
        let it = b.items();
        // TH perception, pair, phrase, sentences + one IH item; TH words stay free as reviews.
        let listed: Vec<&Item> = [0, 5, 6, 7, 8, 18].iter().map(|&i| &it[i]).collect();
        let ranked = rank_words(
            &b,
            &Map::new(),
            &st,
            &SkillTable::default(),
            &EngineConfig::default(),
            at(0),
        );
        let th: SkillId = "phone:TH".parse().unwrap();
        let course = vec![th.clone()];
        let scope = LessonScope {
            lesson_skills: &course,
            course_skills: &course,
            playable: &all,
        };
        let q = plan_authored_lesson(&listed, &ranked, &scope, &b, &st, &SkillTable::default());
        assert_eq!(q.len(), 8, "6 listed + 2 reviews");
        let ids: BTreeSet<Uuid> = q.iter().map(|c| c.item_id).collect();
        assert_eq!(ids.len(), q.len(), "no duplicates");
        assert_ne!(q[0].reason, ChoiceReason::Review);
        // Listed items keep their order.
        let order: Vec<Uuid> = q
            .iter()
            .filter(|c| c.reason != ChoiceReason::Review)
            .map(|c| c.item_id)
            .collect();
        assert_eq!(order, listed.iter().map(|i| i.id).collect::<Vec<_>>());
        // Reviews are on the course's sound; every pick names the lesson's sound.
        for c in &q {
            assert_eq!(c.skill_id, th, "{c:?}");
            assert!(c.why.contains("phone:TH"), "{}", c.why);
            if c.reason == ChoiceReason::Review {
                assert!(b.get(c.item_id).unwrap().skills.contains(&th));
            }
        }
        let eight: Vec<&Item> = [0, 5, 6, 7, 8, 18, 19, 20]
            .iter()
            .map(|&i| &it[i])
            .collect();
        let q8 = plan_authored_lesson(&eight, &ranked, &scope, &b, &st, &SkillTable::default());
        assert_eq!(q8.len(), 11);
        assert_eq!(
            q8.iter()
                .filter(|c| c.reason == ChoiceReason::Review)
                .count(),
            3
        );
        // No candidates: just the lesson.
        let q0 = plan_authored_lesson(&listed, &[], &scope, &b, &st, &SkillTable::default());
        assert_eq!(q0.len(), 6);
    }

    #[test]
    fn authored_plan_never_goes_off_topic_or_serves_silent_items() {
        let b = bank();
        let st = state();
        let it = b.items();
        let ranked = rank_words(
            &b,
            &Map::new(),
            &st,
            &SkillTable::default(),
            &EngineConfig::default(),
            at(0),
        );
        // The six TH word-ish items are the lesson: no TH word is left for reviews, and
        // the L-R / IH words must not be used instead.
        let listed: Vec<&Item> = it[..6].iter().collect();
        let th: Vec<SkillId> = vec!["phone:TH".parse().unwrap()];
        let scope = LessonScope {
            lesson_skills: &th,
            course_skills: &th,
            playable: &all,
        };
        let q = plan_authored_lesson(&listed, &ranked, &scope, &b, &st, &SkillTable::default());
        assert_eq!(q.len(), 6, "fewer reviews rather than off-topic ones");
        // Items without reference audio are left out, lesson items and reviews alike.
        let silent = [it[0].id, it[1].id];
        let playable = |i: &Item| !silent.contains(&i.id);
        let listed: Vec<&Item> = [0, 5, 6, 7, 8, 18].iter().map(|&i| &it[i]).collect();
        let scope = LessonScope {
            lesson_skills: &th,
            course_skills: &th,
            playable: &playable,
        };
        let q = plan_authored_lesson(&listed, &ranked, &scope, &b, &st, &SkillTable::default());
        assert!(q.iter().all(|c| !silent.contains(&c.item_id)));
        assert_eq!(q.len(), 5 + 2);
        let (_, g) = plan_generated_lesson(&st, &b, &ranked, &SkillTable::default(), 8, &playable);
        assert!(g.iter().all(|c| !silent.contains(&c.item_id)));
    }

    #[test]
    fn generated_lesson_targets_weak_skills_and_ends_easier() {
        let b = bank();
        let mut st = state();
        st.skills
            .insert("phone:TH".parse().unwrap(), mastery("phone:TH", 0.15));
        st.skills.insert(
            "contrast:L-R".parse().unwrap(),
            mastery("contrast:L-R", 0.3),
        );
        st.skills
            .insert("phone:IH".parse().unwrap(), mastery("phone:IH", 0.9));
        let mut h = Map::new();
        let weak_word = b.items()[2].id; // TH word A2
        h.insert(weak_word, vec![obs(-1, 10, 4)]);
        let ranked = rank_words(
            &b,
            &h,
            &st,
            &SkillTable::default(),
            &EngineConfig::default(),
            at(0),
        );
        let (skills, q) = plan_generated_lesson(&st, &b, &ranked, &SkillTable::default(), 8, &all);
        assert_eq!(skills.len(), 2);
        assert!(skills.contains(&"phone:TH".parse().unwrap()));
        assert!(skills.contains(&"contrast:L-R".parse().unwrap()));
        assert_eq!(q.len(), 8);
        let ids: BTreeSet<Uuid> = q.iter().map(|c| c.item_id).collect();
        assert_eq!(ids.len(), 8, "no duplicates");
        assert_eq!(q[0].item_id, weak_word, "weak words first");
        let last = q.last().unwrap();
        for c in &q[..7] {
            assert!(
                last.expected_success >= c.expected_success,
                "ends on the easiest item"
            );
        }
        assert!(q.iter().all(|c| skills.contains(&c.skill_id)));
        // Deterministic.
        assert_eq!(
            plan_generated_lesson(&st, &b, &ranked, &SkillTable::default(), 8, &all).1,
            q
        );
    }

    #[test]
    fn edge_cases_no_history_all_mastered_tiny_bank() {
        let b = bank();
        // No history at all: still a full lesson and a ranked list.
        let st = state();
        let ranked = rank_words(
            &b,
            &Map::new(),
            &st,
            &SkillTable::default(),
            &EngineConfig::default(),
            at(0),
        );
        assert!(ranked.iter().all(|w| !w.seen()));
        let (_, q) = plan_generated_lesson(&st, &b, &ranked, &SkillTable::default(), 8, &all);
        assert_eq!(q.len(), 8);
        // Everything mastered: low weakness, still a lesson.
        let mut st2 = state();
        for s in ["phone:TH", "contrast:L-R", "phone:IH"] {
            st2.skills.insert(s.parse().unwrap(), mastery(s, 0.97));
        }
        let r2 = rank_words(
            &b,
            &Map::new(),
            &st2,
            &SkillTable::default(),
            &EngineConfig::default(),
            at(0),
        );
        assert!(r2.iter().all(|w| w.weakness < 0.1));
        assert_eq!(
            plan_generated_lesson(&st2, &b, &r2, &SkillTable::default(), 8, &all)
                .1
                .len(),
            8
        );
        // A bank smaller than the lesson: every item once.
        let small = ItemBank::new(b.items()[..3].to_vec());
        let (_, q3) = plan_generated_lesson(&st, &small, &[], &SkillTable::default(), 8, &all);
        assert_eq!(q3.len(), 3);
        // Empty bank: empty plan, no panic.
        assert!(
            plan_generated_lesson(
                &st,
                &ItemBank::default(),
                &[],
                &SkillTable::default(),
                8,
                &all
            )
            .1
            .is_empty()
        );
    }
}
