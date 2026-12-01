//! The ground-truth learner model: latent ability, learning, forgetting, noisy
//! production and the synthetic scorer that turns production into a `ScoringResult`.

use std::collections::BTreeMap;

use clearspeak_domain::{
    AudioQuality, CefrLevel, Item, ItemKind, PhoneError, PhoneLevel, PhoneScore, Phoneme,
    ProsodyScore, ScoringResult, SkillId, WordScore,
};
use time::OffsetDateTime;

use crate::SyntheticLearner;
use crate::rng::Rng;

/// Logit of a probability.
pub fn logit(p: f32) -> f32 {
    let p = p.clamp(1e-3, 1.0 - 1e-3);
    (p / (1.0 - p)).ln()
}

/// Logistic function.
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Logit shift that makes an item of this level and kind harder than the skill's typical item.
pub fn item_difficulty(item: &Item) -> f32 {
    let level = match item.level {
        CefrLevel::A1 => -0.6,
        CefrLevel::A2 => -0.3,
        CefrLevel::B1 => 0.0,
        CefrLevel::B2 => 0.4,
        CefrLevel::C1 => 0.8,
        CefrLevel::C2 => 1.2,
    };
    let kind = match item.kind {
        ItemKind::Word | ItemKind::Perception => 0.0,
        ItemKind::MinimalPair => 0.15,
        ItemKind::Phrase => 0.25,
        ItemKind::Sentence => 0.4,
        ItemKind::Prompt => 0.6,
    };
    level + kind
}

/// Longest memory stability, in days.
const MAX_STABILITY: f32 = 365.0;
/// Retention below this makes a practiced skill "overdue" (matches the engine's desired retention).
pub const OVERDUE_RETENTION: f32 = 0.85;

#[derive(Debug, Clone)]
struct SkillMemory {
    /// Ability right after the last practice.
    stored: f32,
    /// Ability the learner falls back to (the starting level).
    floor: f32,
    /// Memory stability in days (grows with spaced practice).
    stability: f32,
    /// Time of the last practice, in days since the simulation start.
    last_day: f32,
    /// Day index (whole days) of the last practice.
    last_whole_day: u32,
    practiced: bool,
    attempts: u32,
    /// Ability right after the last practice (for decay measurement).
    peak: f32,
}

/// A synthetic learner in motion (ground truth, never shown to a policy).
#[derive(Debug, Clone)]
pub struct Runtime {
    learner: SyntheticLearner,
    mem: BTreeMap<SkillId, SkillMemory>,
    initial: BTreeMap<SkillId, f32>,
}

impl Runtime {
    /// Start a learner at day 0.
    pub fn new(learner: &SyntheticLearner) -> Self {
        let mem = learner
            .true_ability
            .iter()
            .map(|(s, a)| {
                (
                    s.clone(),
                    SkillMemory {
                        stored: *a,
                        floor: *a,
                        stability: 1.0,
                        last_day: 0.0,
                        last_whole_day: 0,
                        practiced: false,
                        attempts: 0,
                        peak: *a,
                    },
                )
            })
            .collect();
        Self {
            learner: learner.clone(),
            mem,
            initial: learner.true_ability.clone(),
        }
    }

    /// Starting ability of a skill.
    pub fn initial(&self, skill: &SkillId) -> f32 {
        self.initial.get(skill).copied().unwrap_or(0.8)
    }

    /// Fraction of the practiced gain still remembered at `day`.
    pub fn retention(&self, skill: &SkillId, day: f32) -> f32 {
        match self.mem.get(skill) {
            Some(m) => {
                (-self.learner.forgetting_rate * (day - m.last_day).max(0.0) / m.stability).exp()
            }
            None => 1.0,
        }
    }

    /// Ability of a skill at `day` (fractional days since the start), after forgetting.
    pub fn ability(&self, skill: &SkillId, day: f32) -> f32 {
        match self.mem.get(skill) {
            Some(m) => m.floor + (m.stored - m.floor) * self.retention(skill, day),
            None => 0.8,
        }
    }

    /// Times the skill was practiced.
    pub fn attempts(&self, skill: &SkillId) -> u32 {
        self.mem.get(skill).map_or(0, |m| m.attempts)
    }

    /// True if the skill was practiced on an earlier calendar day than `whole_day`.
    pub fn practiced_before_today(&self, skill: &SkillId, whole_day: u32) -> bool {
        self.mem
            .get(skill)
            .is_some_and(|m| m.practiced && m.last_whole_day < whole_day)
    }

    /// Practiced skills that are overdue (retention below the desired level and something to lose).
    pub fn overdue_count(&self, day: f32) -> usize {
        self.mem
            .iter()
            .filter(|(s, m)| {
                m.practiced
                    && m.stored - m.floor > 0.03
                    && self.retention(s, day) < OVERDUE_RETENTION
            })
            .count()
    }

    /// Mean ability lost since the last practice, over practiced skills, at `day`.
    pub fn decay_loss(&self, day: f32) -> f32 {
        let lost: Vec<f32> = self
            .mem
            .iter()
            .filter(|(_, m)| m.practiced)
            .map(|(s, m)| (m.peak - self.ability(s, day)).max(0.0))
            .collect();
        if lost.is_empty() {
            0.0
        } else {
            lost.iter().sum::<f32>() / lost.len() as f32
        }
    }

    /// Probability of producing `skill` correctly in `item` at `day`.
    pub fn p_success(&self, skill: &SkillId, item: &Item, day: f32) -> f32 {
        sigmoid(logit(self.ability(skill, day)) - item_difficulty(item))
    }

    /// Probability the primary skill is produced correctly (the attempt's success).
    pub fn p_attempt(&self, item: &Item, day: f32) -> f32 {
        match primary(item) {
            Some(s) => self.p_success(s, item, day),
            None => 0.5,
        }
    }

    /// Practice an item: learning, forgetting bookkeeping. `outcomes` is the true per-skill result.
    pub fn practice(&mut self, item: &Item, day: f32, whole_day: u32) {
        let primary_id = primary(item).cloned();
        for skill in &item.skills {
            let p = self.p_success(skill, item, day);
            let r = self.retention(skill, day);
            let ability = self.ability(skill, day);
            let weight = if Some(skill) == primary_id.as_ref() {
                1.0
            } else {
                0.5
            };
            // Most learning happens when the task is challenging but doable.
            let zone = (1.0 - ((p - 0.7) / 0.7).powi(2)).clamp(0.15, 1.0);
            let gain = self.learner.learning_rate * weight * zone * (1.0 - ability);
            let lr = self.learner.learning_rate;
            if let Some(m) = self.mem.get_mut(skill) {
                m.stored = (ability + gain).min(0.98);
                m.peak = m.stored;
                // Spaced practice (low retention) builds more stability than massed practice.
                m.stability =
                    (m.stability * (1.0 + 0.8 * (1.0 - r) + 0.02 * lr * 10.0)).min(MAX_STABILITY);
                m.last_day = day;
                m.last_whole_day = whole_day;
                m.practiced = true;
                m.attempts += 1;
            }
        }
    }
}

/// The item's main skill (or the first listed).
pub fn primary(item: &Item) -> Option<&SkillId> {
    item.primary_skill.as_ref().or_else(|| item.skills.first())
}

/// Draw synthetic learners' initial abilities, rates and L1 from the L1 priors.
pub fn draw_learner(
    seed: u64,
    index: u32,
    l1: &str,
    skills: &clearspeak_engine::skills::SkillTable,
) -> SyntheticLearner {
    let mut rng = Rng::keyed(seed, &[0xA11CE, u64::from(index)]);
    let offset = 0.4 * rng.normal();
    let true_ability = skills
        .iter()
        .map(|s| {
            let prior = skills.prior(&s.id, Some(l1));
            let a = sigmoid(logit(prior) + offset + 0.9 * rng.normal());
            (s.id.clone(), a.clamp(0.05, 0.95))
        })
        .collect();
    let learning_rate = (0.10 * (0.3 * rng.normal()).exp()).clamp(0.03, 0.3);
    let forgetting_rate = (0.30 * (0.3 * rng.normal()).exp()).clamp(0.05, 1.0);
    SyntheticLearner {
        id: rng.uuid(),
        l1: l1.to_owned(),
        true_ability,
        learning_rate,
        forgetting_rate,
    }
}

/// Noise of the synthetic scorer.
#[derive(Debug, Clone, Copy)]
pub struct ScorerNoise {
    /// Probability a phone verdict is flipped.
    pub flip: f32,
    /// Probability a verdict has low confidence.
    pub low_confidence: f32,
    /// Phase 5A: chance a correctly produced phone is accented rather than native
    /// (a strong-accent learner has a high value). `0.0` draws nothing.
    pub accent_share: f32,
    /// Phase 5A: report `PhoneLevel`s. When false the scorer is the pre-5A one: an
    /// accented phone looks correct (no level, high score).
    pub levels: bool,
}

fn phones_of(skill: &SkillId) -> Vec<Phoneme> {
    match skill {
        SkillId::Phone { phone, .. } => vec![*phone],
        SkillId::Contrast { a, b } => vec![*a, *b],
        _ => Vec::new(),
    }
}

/// Build a noisy `ScoringResult` for an attempt. `ok` is the true per-skill outcome.
pub fn synthetic_result(
    item: &Item,
    ok: &BTreeMap<SkillId, bool>,
    noise: ScorerNoise,
    attempt_id: uuid::Uuid,
    rng: &mut Rng,
) -> ScoringResult {
    // A phone is wrong if any skill that uses it failed.
    let mut bad: Vec<Phoneme> = Vec::new();
    let mut prosody_ok: Vec<bool> = Vec::new();
    for (skill, good) in ok {
        match skill {
            SkillId::Stress(_) | SkillId::Rhythm(_) => prosody_ok.push(*good),
            _ if !*good => bad.extend(phones_of(skill)),
            _ => {}
        }
    }
    let texts: Vec<&str> = item.text.split('/').map(str::trim).collect();
    let mut words = Vec::new();
    let mut t = 0u32;
    let mut scores_sum = 0u32;
    let mut scores_n = 0u32;
    for (wi, seg) in item.phones.split('/').enumerate() {
        let mut phones = Vec::new();
        for tok in seg.split_whitespace() {
            let name = tok.trim_end_matches(|c: char| c.is_ascii_digit());
            let Ok(expected) = name.parse::<Phoneme>() else {
                continue;
            };
            let truly_bad = bad.contains(&expected);
            let observed_bad = truly_bad ^ rng.chance(noise.flip);
            let accented =
                !observed_bad && noise.accent_share > 0.0 && rng.chance(noise.accent_share);
            let confidence = if rng.chance(noise.low_confidence) {
                0.2 + 0.25 * rng.f32()
            } else {
                0.6 + 0.4 * rng.f32()
            };
            let score = if observed_bad {
                20.0 + 25.0 * rng.f32()
            } else if accented && noise.levels {
                50.0 + 30.0 * rng.f32()
            } else {
                75.0 + 25.0 * rng.f32()
            } as u8;
            scores_sum += u32::from(score);
            scores_n += 1;
            phones.push(PhoneScore {
                expected,
                recognized: if observed_bad { None } else { Some(expected) },
                start_ms: t,
                end_ms: t + 80,
                gop: if observed_bad { -2.0 } else { 1.0 },
                score_0_100: score,
                error: observed_bad.then_some(PhoneError::Deletion),
                confidence,
                level: noise.levels.then_some(if observed_bad {
                    PhoneLevel::Wrong
                } else if accented {
                    PhoneLevel::Accented
                } else {
                    PhoneLevel::Native
                }),
                p_accented: None,
                p_wrong: None,
            });
            t += 80;
        }
        let word_score = if phones.is_empty() {
            80
        } else {
            (phones.iter().map(|p| u32::from(p.score_0_100)).sum::<u32>() / phones.len() as u32)
                as u8
        };
        words.push(WordScore {
            text: texts
                .get(wi)
                .copied()
                .unwrap_or(item.text.as_str())
                .to_owned(),
            start_ms: t.saturating_sub(80 * phones.len() as u32),
            end_ms: t,
            score_0_100: word_score,
            stress: None,
            phones,
        });
    }
    let prosody = if prosody_ok.is_empty() {
        None
    } else {
        let good = prosody_ok.iter().filter(|g| **g).count() as f32 / prosody_ok.len() as f32;
        let flipped = if rng.chance(noise.flip) {
            1.0 - good
        } else {
            good
        };
        let score = (30.0 + 60.0 * flipped) as u8;
        Some(ProsodyScore {
            score_0_100: score,
            rhythm_npvi: None,
            intonation_0_100: None,
            lexical_stress_0_100: Some(score),
            sentence_stress_0_100: None,
            rhythm_0_100: Some(score),
            reference_npvi: None,
        })
    };
    let overall = scores_sum
        .checked_div(scores_n)
        .map_or_else(|| prosody.map_or(70, |p| p.score_0_100), |v| v as u8);

    ScoringResult {
        attempt_id,
        model_version: "sim-synthetic".to_owned(),
        audio_quality: AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
        words,
        prosody,
        overall_0_100: overall,
        utterance_check: None,
        strictness: None,
    }
}

/// Simulation clock: a fixed start so runs never depend on wall time.
pub fn start_time() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_767_261_600).expect("valid timestamp")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::tiny_world;

    fn learner() -> (SyntheticLearner, crate::content::World) {
        let w = tiny_world();
        (draw_learner(1, 0, "ja", &w.skills), w)
    }

    #[test]
    fn practice_raises_ability_and_time_decays_it() {
        let (l, w) = learner();
        let mut rt = Runtime::new(&l);
        let item = &w.bank.items()[0];
        let skill = primary(item).unwrap().clone();
        let before = rt.ability(&skill, 0.0);
        for k in 0..10u8 {
            rt.practice(item, f32::from(k) * 0.01, 0);
        }
        let after = rt.ability(&skill, 0.1);
        assert!(after > before, "{before} -> {after}");
        let later = rt.ability(&skill, 30.0);
        assert!(later < after && later >= before - 1e-4, "{later}");
    }

    #[test]
    fn spaced_practice_builds_more_stability_than_massed() {
        let (l, w) = learner();
        let item = &w.bank.items()[0];
        let skill = primary(item).unwrap().clone();
        let mut massed = Runtime::new(&l);
        let mut spaced = Runtime::new(&l);
        for k in 0..6u8 {
            massed.practice(item, f32::from(k) * 0.01, 0);
            spaced.practice(item, f32::from(k) * 2.0, u32::from(k));
        }
        // After a 20 day gap, spaced retains more of its gain per unit gained.
        let r_massed = massed.retention(&skill, 25.0);
        let r_spaced = spaced.retention(&skill, 10.0 + 20.0);
        assert!(r_spaced > r_massed, "{r_spaced} vs {r_massed}");
    }

    #[test]
    fn synthetic_result_is_valid_and_flags_failed_phones() {
        let (l, w) = learner();
        let _ = l;
        let item = &w.bank.items()[0];
        let skill = primary(item).unwrap().clone();
        let mut rng = Rng::new(5);
        let noise = ScorerNoise {
            flip: 0.0,
            low_confidence: 0.0,
            accent_share: 0.0,
            levels: false,
        };
        let bad = synthetic_result(
            item,
            &BTreeMap::from([(skill.clone(), false)]),
            noise,
            uuid::Uuid::nil(),
            &mut rng,
        );
        let good = synthetic_result(
            item,
            &BTreeMap::from([(skill, true)]),
            noise,
            uuid::Uuid::nil(),
            &mut rng,
        );
        assert!(bad.overall_0_100 < good.overall_0_100);
        assert!(bad.validate().is_ok() && good.validate().is_ok());
    }
}
