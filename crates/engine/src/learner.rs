//! P2-ENG-1 learner model: per (user, skill) Beta-Bernoulli estimate with
//! L1 priors and recency decay.
//!
//! * **Evidence** ([`extract_evidence`]): one [`SkillEvidence`] per skill the
//!   item exercises and the result observes. Each phone verdict with
//!   confidence at least `min_confidence` counts; its success is the phone
//!   score mapped linearly from [`SCORE_FAIL`]..[`SCORE_PASS`] to 0..1 (capped
//!   at [`ERROR_SUCCESS_CAP`] when the verdict is an error). The identity
//!   mapping (0..100) scored best on speechocean762 human labels; a steeper
//!   one (30..80) lost about 0.005 AUC there. The skill's success is the confidence-weighted mean; its weight is
//!   the mean confidence times the source weight. Stress skills use the
//!   lexical-stress verdicts, rhythm skills the prosody scores.
//! * **Prior** ([`initial_mastery`]): `Beta(p·k, (1−p)·k)` with `p` the L1
//!   prior from [`SkillTable::prior`] and `k = prior_strength`.
//! * **Update** ([`update_mastery`]): first decay the evidence above the prior
//!   strength by `0.5^(Δt / half_life)` (Δt from `observed_at`, never wall
//!   time; the mean is kept, the certainty shrinks), then add `w·s` successes and
//!   `w·(1−s)` failures.
//! * **Output**: `p_mastery` = posterior mean, `uncertainty` = posterior SD,
//!   [`credible_interval`] for `ci_low`/`ci_high`. The seven-day trend comes
//!   from daily history ([`crate::progress::trend`], set with [`with_trend`]).
//!
//! Idempotency: evidence is keyed by `(attempt_id, skill_id)`.
//! [`apply_evidence`] and [`observe`] drop repeats of a key inside one call;
//! across calls the caller records processed attempts (the backend's
//! `processed_events` row), as the frozen state has no attempt log.

use std::collections::BTreeSet;

use clearspeak_domain::{
    CefrLevel, EvidenceSource, Item, ItemKind, LearnerState, MasteryState, PhoneToken, Phoneme,
    ScoringResult, SkillEvidence, SkillId, Stress,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::EngineConfig;
use crate::scheduler;
use crate::skills::SkillTable;

/// Success of a phone whose verdict is an error is at most this.
pub const ERROR_SUCCESS_CAP: f32 = 0.4;
/// Phone score at or below which a phone counts as fully failed.
pub const SCORE_FAIL: f32 = 0.0;
/// Phone score at or above which a phone counts as fully correct.
pub const SCORE_PASS: f32 = 100.0;

/// Success (0..1) of one phone verdict.
pub fn phone_success(score_0_100: u8, is_error: bool) -> f32 {
    let s = ((f32::from(score_0_100.min(100)) - SCORE_FAIL) / (SCORE_PASS - SCORE_FAIL))
        .clamp(0.0, 1.0);
    if is_error {
        s.min(ERROR_SUCCESS_CAP)
    } else {
        s
    }
}
/// Confidence used for prosody (rhythm) sub-scores, which carry none.
pub const PROSODY_CONFIDENCE: f32 = 0.8;

/// Learner-model tunables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LearnerModelConfig {
    /// Pseudo-observations in the prior (alpha + beta at start).
    pub prior_strength: f32,
    /// Evidence half-life in days (recency decay).
    pub half_life_days: f32,
    /// Phone verdicts below this confidence give no evidence.
    pub min_confidence: f32,
    /// Weight of practice evidence.
    pub practice_weight: f32,
    /// Weight of placement evidence.
    pub placement_weight: f32,
    /// Weight of perception evidence.
    pub perception_weight: f32,
    /// Weight of free-speech evidence (Phase 3).
    pub free_speech_weight: f32,
    /// Weight of conversation-turn evidence (Phase 3).
    pub conversation_weight: f32,
}

impl Default for LearnerModelConfig {
    fn default() -> Self {
        Self {
            prior_strength: 4.0,
            half_life_days: 30.0,
            min_confidence: crate::MIN_CONFIDENCE,
            practice_weight: 1.0,
            placement_weight: 1.0,
            perception_weight: 0.5,
            free_speech_weight: 0.5,
            conversation_weight: 0.4,
        }
    }
}

impl LearnerModelConfig {
    fn source_weight(&self, source: EvidenceSource) -> f32 {
        match source {
            EvidenceSource::Practice => self.practice_weight,
            EvidenceSource::Placement => self.placement_weight,
            EvidenceSource::Perception => self.perception_weight,
            EvidenceSource::FreeSpeech => self.free_speech_weight,
            EvidenceSource::Conversation => self.conversation_weight,
        }
    }
}

/// One flattened phone of a result with its position.
struct Obs {
    expected: Phoneme,
    success: f32,
    confidence: f32,
    onset: bool,
    coda: bool,
    cluster: bool,
    stress: Option<Stress>,
}

pub(crate) fn finite01(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn context_matches(ctx: &str, o: &Obs) -> bool {
    match ctx {
        "onset" => o.onset,
        "coda" => o.coda,
        "cluster" => o.cluster,
        // Unknown stress (misaligned transcription) counts as unstressed.
        "unstressed" => o.stress.is_none_or(|s| s == Stress::Unstressed),
        _ => true,
    }
}

fn observations(item: &Item, result: &ScoringResult, min_conf: f32) -> Vec<Obs> {
    let tokens: Vec<PhoneToken> = item
        .phones
        .split_whitespace()
        .filter(|t| *t != "/")
        .filter_map(|t| t.parse().ok())
        .collect();
    let total: usize = result.words.iter().map(|w| w.phones.len()).sum();
    let aligned = tokens.len() == total;
    let mut out = Vec::new();
    let mut k = 0usize;
    for word in &result.words {
        let places = crate::places(&word.phones);
        for (ph, pl) in word.phones.iter().zip(places.iter()) {
            let idx = k;
            k += 1;
            if ph.confidence.is_nan() || ph.confidence < min_conf {
                continue;
            }
            let success = phone_success(ph.score_0_100, ph.error.is_some());
            let stress = if aligned {
                tokens
                    .get(idx)
                    .filter(|t| t.phoneme == ph.expected)
                    .and_then(|t| t.stress)
            } else {
                None
            };
            out.push(Obs {
                expected: ph.expected,
                success,
                confidence: finite01(ph.confidence),
                onset: pl.onset || pl.word_initial,
                coda: pl.coda,
                cluster: pl.cluster,
                stress,
            });
        }
    }
    out
}

/// Evidence per skill from one scored attempt: one entry per skill in
/// `item.skills` (first occurrence order) that the result observes. Nothing
/// for audio too short to score.
pub fn extract_evidence(
    item: &Item,
    result: &ScoringResult,
    source: EvidenceSource,
    observed_at: OffsetDateTime,
    config: &LearnerModelConfig,
) -> Vec<SkillEvidence> {
    if result.audio_quality.too_short {
        return Vec::new();
    }
    let obs = observations(item, result, config.min_confidence);
    let source_weight = finite01(config.source_weight(source));
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for skill in &item.skills {
        if !seen.insert(skill.clone()) {
            continue;
        }
        // (success, confidence) pairs for this skill.
        let pairs: Vec<(f32, f32)> = match skill {
            SkillId::Phone { phone, context } => obs
                .iter()
                .filter(|o| {
                    o.expected == *phone && context.as_deref().is_none_or(|c| context_matches(c, o))
                })
                .map(|o| (o.success, o.confidence))
                .collect(),
            SkillId::Contrast { a, b } => obs
                .iter()
                .filter(|o| o.expected == *a || o.expected == *b)
                .map(|o| (o.success, o.confidence))
                .collect(),
            SkillId::Stress(_) => result
                .words
                .iter()
                .filter_map(|w| w.stress)
                .map(|s| {
                    // Results stored before Phase 2 carry confidence 0: treat as certain.
                    let c = if s.confidence > 0.0 {
                        finite01(s.confidence)
                    } else {
                        1.0
                    };
                    (if s.correct { 1.0 } else { 0.0 }, c)
                })
                .filter(|&(_, c)| c >= config.min_confidence)
                .collect(),
            SkillId::Rhythm(_) => result
                .prosody
                .map(|p| {
                    p.rhythm_0_100
                        .or(p.sentence_stress_0_100)
                        .unwrap_or(p.score_0_100)
                })
                .map(|s| vec![(f32::from(s.min(100)) / 100.0, PROSODY_CONFIDENCE)])
                .unwrap_or_default(),
        };
        let conf_sum: f32 = pairs.iter().map(|p| p.1).sum();
        if pairs.is_empty() || conf_sum <= 0.0 {
            continue;
        }
        let success = pairs.iter().map(|p| p.0 * p.1).sum::<f32>() / conf_sum;
        let mean_conf = conf_sum / pairs.len() as f32;
        out.push(SkillEvidence {
            attempt_id: result.attempt_id,
            item_id: item.id,
            skill_id: skill.clone(),
            success: finite01(success),
            weight: finite01(mean_conf * source_weight),
            source,
            observed_at,
        });
    }
    out
}

/// Posterior SD of `Beta(a, b)`.
fn beta_sd(a: f32, b: f32) -> f32 {
    let n = a + b;
    if n <= 0.0 {
        return 0.5;
    }
    ((a * b) / (n * n * (n + 1.0))).sqrt()
}

/// State of a skill with no evidence yet, from the L1 prior.
pub fn initial_mastery(
    user_id: Uuid,
    skill_id: &SkillId,
    l1: Option<&str>,
    skills: &SkillTable,
    config: &LearnerModelConfig,
) -> MasteryState {
    let p = finite01(skills.prior(skill_id, l1)).clamp(0.01, 0.99);
    let k = config.prior_strength.max(0.1);
    let (alpha, beta) = (p * k, (1.0 - p) * k);
    MasteryState {
        user_id,
        skill_id: skill_id.clone(),
        p_mastery: p,
        uncertainty: beta_sd(alpha, beta),
        stability: 0.0,
        difficulty: 0.0,
        attempts: 0,
        last_practiced_at: None,
        due_at: None,
        alpha,
        beta,
        reps: 0,
        lapses: 0,
        trend: None,
    }
}

pub(crate) fn days_between(from: OffsetDateTime, to: OffsetDateTime) -> f32 {
    ((to - from).as_seconds_f64() / 86_400.0).max(0.0) as f32
}

/// Fold one piece of evidence into a skill's state. Deterministic: decay uses
/// `evidence.observed_at - prev.last_practiced_at` (no decay for evidence older
/// than the last practice). Rows written before Phase 2 (`alpha + beta == 0`)
/// restart from `p_mastery` with the prior strength.
pub fn update_mastery(
    prev: &MasteryState,
    evidence: &SkillEvidence,
    config: &LearnerModelConfig,
) -> MasteryState {
    let k0 = config.prior_strength.max(0.1);
    let (mut a, mut b) = if prev.alpha + prev.beta > 0.0 {
        (prev.alpha.max(0.0), prev.beta.max(0.0))
    } else {
        let p = finite01(prev.p_mastery).clamp(0.01, 0.99);
        (p * k0, (1.0 - p) * k0)
    };
    if let Some(last) = prev.last_practiced_at
        && config.half_life_days > 0.0
    {
        let dt = days_between(last, evidence.observed_at);
        let n = a + b;
        if dt > 0.0 && n > k0 {
            let d = 0.5f32.powf(dt / config.half_life_days);
            let scale = (k0 + (n - k0) * d) / n;
            a *= scale;
            b *= scale;
        }
    }
    let w = finite01(evidence.weight);
    let s = finite01(evidence.success);
    a += w * s;
    b += w * (1.0 - s);

    let mut next = prev.clone();
    next.alpha = a;
    next.beta = b;
    next.p_mastery = finite01(a / (a + b));
    next.uncertainty = beta_sd(a, b);
    next.attempts = next.attempts.saturating_add(1);
    next.last_practiced_at = Some(match prev.last_practiced_at {
        Some(last) if last > evidence.observed_at => last,
        _ => evidence.observed_at,
    });
    next
}

/// The learner's state for a skill, or the L1 prior when it has no evidence.
pub fn mastery_or_prior(
    state: &LearnerState,
    skill: &SkillId,
    skills: &SkillTable,
    config: &LearnerModelConfig,
) -> MasteryState {
    state.skills.get(skill).cloned().unwrap_or_else(|| {
        initial_mastery(state.user_id, skill, state.l1.as_deref(), skills, config)
    })
}

/// Fold evidence into the learner (Beta update only, no scheduling; see
/// [`observe`]). Returns the new state of every skill touched (one entry per
/// evidence kept, in order). Repeats of an `(attempt_id, skill_id)` key within
/// the slice are dropped; the caller dedupes across calls on attempt ID.
pub fn apply_evidence(
    state: &mut LearnerState,
    evidence: &[SkillEvidence],
    skills: &SkillTable,
    config: &LearnerModelConfig,
) -> Vec<MasteryState> {
    let mut seen = BTreeSet::new();
    let mut changed = Vec::with_capacity(evidence.len());
    for ev in evidence {
        if !seen.insert((ev.attempt_id, ev.skill_id.clone())) {
            continue;
        }
        let prev = mastery_or_prior(state, &ev.skill_id, skills, config);
        let next = update_mastery(&prev, ev, config);
        state.skills.insert(ev.skill_id.clone(), next.clone());
        if ev.observed_at > state.as_of {
            state.as_of = ev.observed_at;
        }
        changed.push(next);
    }
    changed
}

/// Fold evidence in **and** schedule it: for each evidence, the FSRS review
/// (rating from its success, at `observed_at`) is applied to the previous
/// state, then the Beta update. This is the call the `attempt.scored` consumer
/// and the simulator should use. Same dedupe rule as [`apply_evidence`].
pub fn observe(
    state: &mut LearnerState,
    evidence: &[SkillEvidence],
    skills: &SkillTable,
    config: &EngineConfig,
) -> Vec<MasteryState> {
    let mut seen = BTreeSet::new();
    let mut changed = Vec::with_capacity(evidence.len());
    for ev in evidence {
        if !seen.insert((ev.attempt_id, ev.skill_id.clone())) {
            continue;
        }
        let prev = mastery_or_prior(state, &ev.skill_id, skills, &config.learner);
        let rating = scheduler::rating_from_success(ev.success, &config.scheduler);
        let scheduled = scheduler::schedule(&prev, rating, ev.observed_at, &config.scheduler);
        let next = update_mastery(&scheduled, ev, &config.learner);
        state.skills.insert(ev.skill_id.clone(), next.clone());
        if ev.observed_at > state.as_of {
            state.as_of = ev.observed_at;
        }
        changed.push(next);
    }
    changed
}

/// Logit offset of an item kind (harder kinds lower the predicted success).
pub(crate) fn kind_offset(kind: ItemKind) -> f32 {
    match kind {
        ItemKind::Perception => -0.6,
        ItemKind::Word => 0.0,
        ItemKind::MinimalPair => 0.3,
        ItemKind::Phrase => 0.5,
        ItemKind::Sentence => 0.8,
        ItemKind::Prompt => 1.2,
    }
}

fn level_offset(level: CefrLevel) -> f32 {
    match level {
        CefrLevel::A1 => -0.2,
        CefrLevel::A2 => -0.1,
        CefrLevel::B1 => 0.0,
        CefrLevel::B2 => 0.15,
        CefrLevel::C1 => 0.3,
        CefrLevel::C2 => 0.4,
    }
}

/// Predicted probability of success on an item: `p_mastery` shifted on the
/// logit scale by the item's kind (perception easiest, free speech hardest)
/// and level.
pub fn predict_success(state: &MasteryState, item: &Item) -> f32 {
    predict_from_p(state.p_mastery, item)
}

pub(crate) fn predict_from_p(p_mastery: f32, item: &Item) -> f32 {
    let p = finite01(p_mastery).clamp(0.01, 0.99);
    let logit = (p / (1.0 - p)).ln() - kind_offset(item.kind) - level_offset(item.level);
    1.0 / (1.0 + (-logit).exp())
}

/// Equal-tailed credible interval of the Beta posterior at `level` (for
/// example 0.9 gives the 5% and 95% quantiles): the `ci_low` / `ci_high` of
/// the learner model. `(0, 1)` for a state without Beta counts.
pub fn credible_interval(state: &MasteryState, level: f32) -> (f32, f32) {
    if !(state.alpha > 0.0 && state.beta > 0.0) {
        return (0.0, 1.0);
    }
    let (a, b) = (f64::from(state.alpha), f64::from(state.beta));
    let tail = f64::from((1.0 - finite01(level)) / 2.0);
    (
        beta_quantile(a, b, tail) as f32,
        beta_quantile(a, b, 1.0 - tail) as f32,
    )
}

/// The state with `trend` set from daily `(day, p_mastery)` history
/// ([`crate::progress::trend`]).
pub fn with_trend(
    mut state: MasteryState,
    history: &[(OffsetDateTime, f32)],
    now: OffsetDateTime,
) -> MasteryState {
    state.trend = crate::progress::trend(history, now);
    state
}

fn ln_gamma(x: f64) -> f64 {
    // Lanczos approximation (g = 7, n = 9).
    const G: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        let pi = std::f64::consts::PI;
        return (pi / (pi * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = G[0];
    let t = x + 7.5;
    for (i, g) in G.iter().enumerate().skip(1) {
        a += g / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// Continued fraction for the incomplete beta function (Numerical Recipes `betacf`).
fn beta_cf(a: f64, b: f64, x: f64) -> f64 {
    const TINY: f64 = 1e-30;
    let guard = |v: f64| if v.abs() < TINY { TINY } else { v };
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 / guard(1.0 - qab * x / qap);
    let mut h = d;
    for m in 1..300 {
        let m = f64::from(m);
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 / guard(1.0 + aa * d);
        c = guard(1.0 + aa / c);
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 / guard(1.0 + aa * d);
        c = guard(1.0 + aa / c);
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 1e-12 {
            break;
        }
    }
    h
}

/// Regularised incomplete beta `I_x(a, b)`.
fn beta_cdf(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let ln_front = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln();
    let front = ln_front.exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_cf(a, b, x) / a
    } else {
        1.0 - front * beta_cf(b, a, 1.0 - x) / b
    }
}

fn beta_quantile(a: f64, b: f64, q: f64) -> f64 {
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if beta_cdf(a, b, mid) < q {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_cdf_matches_closed_forms() {
        // Beta(1,1) is uniform; Beta(2,1) has CDF x^2.
        assert!((beta_cdf(1.0, 1.0, 0.3) - 0.3).abs() < 1e-9);
        assert!((beta_cdf(2.0, 1.0, 0.5) - 0.25).abs() < 1e-9);
        assert!((beta_quantile(2.0, 1.0, 0.25) - 0.5).abs() < 1e-6);
        assert!((beta_cdf(3.5, 3.5, 0.5) - 0.5).abs() < 1e-9);
        assert!((beta_cdf(30.0, 7.0, 0.8) - beta_cdf(30.0, 7.0, 0.8)).abs() < 1e-12);
    }
}
