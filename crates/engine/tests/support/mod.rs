//! Shared helpers for the engine tests: the real content (skills, bank) and a
//! lightweight deterministic synthetic learner. The full simulation harness is
//! `crates/sim`; this one only needs to be good enough to exercise the engine.

#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use clearspeak_domain::{
    AudioQuality, CefrLevel, Item, ItemKind, PhoneError, PhoneScore, PhoneToken, Phoneme,
    ProsodyScore, ScoringResult, SkillId, StressScore, WordScore,
};
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

pub const L1S: [&str; 6] = ["zh", "yue", "ja", "ko", "vi", "hi"];

pub fn content_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

pub fn skills() -> SkillTable {
    SkillTable::load(&content_dir()).expect("skills load")
}

#[derive(Deserialize)]
struct RawWord {
    us: String,
}

#[derive(Deserialize)]
struct RawPhones {
    us: String,
}

#[derive(Deserialize)]
struct RawItem {
    id: Uuid,
    content_id: String,
    kind: ItemKind,
    text: String,
    words: Vec<RawWord>,
    phones: RawPhones,
    skills: Vec<SkillId>,
    primary_skill: Option<SkillId>,
    level: CefrLevel,
    #[serde(default)]
    l1_tags: Vec<String>,
}

/// The content bank plus each item's words (for realistic word boundaries).
pub struct Content {
    pub bank: ItemBank,
    pub words: HashMap<Uuid, Vec<Vec<Phoneme>>>,
    pub skills: SkillTable,
}

/// The content, loaded once per test binary.
pub fn shared() -> &'static Content {
    static C: std::sync::OnceLock<Content> = std::sync::OnceLock::new();
    C.get_or_init(content)
}

pub fn content() -> Content {
    let mut items = Vec::new();
    let mut words = HashMap::new();
    for f in ["words", "minimal_pairs", "sentences"] {
        let path = content_dir().join(format!("bank/{f}.jsonl"));
        let text = std::fs::read_to_string(&path).expect("bank file");
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let raw: RawItem = serde_json::from_str(line).expect("bank line");
            let ws: Vec<Vec<Phoneme>> = raw
                .words
                .iter()
                .map(|w| {
                    w.us.split_whitespace()
                        .filter_map(|t| t.parse::<PhoneToken>().ok())
                        .map(|t| t.phoneme)
                        .collect()
                })
                .collect();
            words.insert(raw.id, ws);
            items.push(Item {
                id: raw.id,
                content_id: raw.content_id,
                kind: raw.kind,
                text: raw.text,
                phones: raw.phones.us,
                skills: raw.skills,
                primary_skill: raw.primary_skill,
                level: raw.level,
                l1_tags: raw.l1_tags,
            });
        }
    }
    Content {
        bank: ItemBank::new(items),
        words,
        skills: skills(),
    }
}

/// SplitMix64: tiny deterministic RNG.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// Hidden memory of one skill.
#[derive(Debug, Clone)]
pub struct Memory {
    /// Learned ability above the floor (decays with forgetting).
    pub ability: f32,
    /// Hidden stability in days.
    pub stability: f32,
    pub last: Option<OffsetDateTime>,
}

/// A synthetic learner: true per-skill ability with learning and forgetting.
#[derive(Debug, Clone)]
pub struct Learner {
    pub id: Uuid,
    pub l1: String,
    /// Ability that never decays (what the learner brings).
    pub floor: BTreeMap<SkillId, f32>,
    pub memory: BTreeMap<SkillId, Memory>,
    pub learning_rate: f32,
}

impl Learner {
    /// Draw a learner: true starting ability near the L1 prior, plus noise.
    pub fn draw(rng: &mut Rng, l1: &str, skills: &SkillTable, n: u128) -> Self {
        let mut floor = BTreeMap::new();
        let general = rng.range(-0.15, 0.15);
        for s in skills.iter() {
            let prior = skills.prior(&s.id, Some(l1));
            let p = (prior + general + rng.range(-0.2, 0.2)).clamp(0.03, 0.97);
            floor.insert(s.id.clone(), p);
        }
        Learner {
            id: Uuid::from_u128(n),
            l1: l1.to_owned(),
            floor,
            memory: BTreeMap::new(),
            learning_rate: rng.range(0.04, 0.10),
        }
    }

    /// True probability of producing the skill correctly at `now`.
    pub fn ability(&self, s: &SkillId, now: OffsetDateTime) -> f32 {
        let floor = self.floor.get(s).copied().unwrap_or(0.9);
        let Some(m) = self.memory.get(s) else {
            return floor;
        };
        let t = m.last.map_or(0.0, |l| {
            ((now - l).as_seconds_f64() / 86_400.0).max(0.0) as f32
        });
        // Exponential forgetting with R(S) = 0.9.
        let r = (-(t / m.stability) * (1.0f32 / 0.9).ln()).exp();
        (floor + (1.0 - floor) * m.ability * r).clamp(0.0, 1.0)
    }

    /// Practice a skill once (learning plus hidden-stability growth on spaced reviews).
    pub fn practice(&mut self, s: &SkillId, now: OffsetDateTime) {
        let current = self.ability(s, now);
        let floor = self.floor.get(s).copied().unwrap_or(0.9);
        let lr = self.learning_rate;
        let m = self.memory.entry(s.clone()).or_insert(Memory {
            ability: 0.0,
            stability: 1.0,
            last: None,
        });
        // Effective learned share right now, then learn towards 1.
        let learned = if floor < 1.0 {
            ((current - floor) / (1.0 - floor)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let elapsed = m.last.map_or(f32::INFINITY, |l| {
            ((now - l).as_seconds_f64() / 86_400.0) as f32
        });
        if elapsed >= 0.5 * m.stability {
            m.stability = (m.stability * 2.2).min(365.0);
        }
        m.ability = learned + lr * (1.0 - learned);
        m.last = Some(now);
    }

    /// Skills of `item` that a phone exercises.
    fn phone_skills(item: &Item, p: Phoneme) -> impl Iterator<Item = &SkillId> {
        item.skills.iter().filter(move |s| match s {
            SkillId::Phone { phone, .. } => *phone == p,
            SkillId::Contrast { a, b } => *a == p || *b == p,
            _ => false,
        })
    }

    /// True probability that phone `p` of `item` is produced correctly.
    pub fn phone_prob(&self, item: &Item, p: Phoneme, now: OffsetDateTime) -> f32 {
        let mut prob = 1.0f32;
        let mut any = false;
        for s in Self::phone_skills(item, p) {
            prob *= self.ability(s, now);
            any = true;
        }
        if any { prob } else { 0.95 }
    }

    /// Say an item: a scored result drawn from the true abilities. Each phone
    /// is correct with the product of the abilities of the item skills it
    /// exercises (0.95 if none). Confidence 0.9.
    pub fn respond(
        &self,
        item: &Item,
        words: &[Vec<Phoneme>],
        rng: &mut Rng,
        now: OffsetDateTime,
        attempt_id: Uuid,
    ) -> ScoringResult {
        let mut out_words = Vec::new();
        let mut total = 0u32;
        let mut n = 0u32;
        for w in words {
            let mut phones = Vec::new();
            for &p in w {
                let prob = self.phone_prob(item, p, now);
                let ok = rng.f32() < prob;
                let score = if ok {
                    rng.range(85.0, 100.0)
                } else {
                    rng.range(0.0, 25.0)
                } as u8;
                total += u32::from(score);
                n += 1;
                phones.push(PhoneScore {
                    expected: p,
                    recognized: Some(if ok { p } else { other(p) }),
                    start_ms: 0,
                    end_ms: 80,
                    gop: 0.0,
                    score_0_100: score,
                    error: (!ok).then_some(PhoneError::Substitution),
                    confidence: 0.9,
                    level: None,
                    p_accented: None,
                    p_wrong: None,
                });
            }
            let stress_skill = item.skills.iter().find(|s| matches!(s, SkillId::Stress(_)));
            let syllables = w.iter().filter(|p| p.is_vowel()).count();
            let stress = match stress_skill {
                Some(sk) if syllables >= 2 => {
                    let ok = rng.f32() < self.ability(sk, now);
                    Some(StressScore {
                        expected_syllable: 0,
                        detected_syllable: if ok { 0 } else { 1 },
                        correct: ok,
                        syllable_count: syllables as u8,
                        confidence: 0.9,
                    })
                }
                _ => None,
            };
            let ws = phones.iter().map(|p| u32::from(p.score_0_100)).sum::<u32>()
                / phones.len().max(1) as u32;
            out_words.push(WordScore {
                text: String::new(),
                start_ms: 0,
                end_ms: 0,
                score_0_100: ws as u8,
                stress,
                phones,
            });
        }
        ScoringResult {
            attempt_id,
            model_version: "synthetic".into(),
            audio_quality: AudioQuality {
                snr_db: 30.0,
                clipped: false,
                too_short: false,
            },
            words: out_words,
            prosody: item
                .skills
                .iter()
                .find(|s| matches!(s, SkillId::Rhythm(_)))
                .map(|sk| {
                    let ok = rng.f32() < self.ability(sk, now);
                    let score = if ok {
                        rng.range(75.0, 95.0)
                    } else {
                        rng.range(20.0, 50.0)
                    } as u8;
                    ProsodyScore {
                        score_0_100: score,
                        rhythm_npvi: None,
                        intonation_0_100: None,
                        lexical_stress_0_100: None,
                        sentence_stress_0_100: None,
                        rhythm_0_100: Some(score),
                        reference_npvi: None,
                    }
                }),
            overall_0_100: (total / n.max(1)) as u8,
            utterance_check: None,
            strictness: None,
        }
    }

    /// Mean true ability over some skills.
    pub fn mean_ability(&self, skills: &[SkillId], now: OffsetDateTime) -> f32 {
        if skills.is_empty() {
            return 0.0;
        }
        skills.iter().map(|s| self.ability(s, now)).sum::<f32>() / skills.len() as f32
    }
}

fn other(p: Phoneme) -> Phoneme {
    let i = Phoneme::ALL.iter().position(|x| *x == p).unwrap_or(0);
    Phoneme::ALL[(i + 1) % Phoneme::ALL.len()]
}

/// Area under the ROC curve (ties count half).
pub fn auc(pairs: &mut [(f32, bool)]) -> f64 {
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let pos = pairs.iter().filter(|p| p.1).count() as f64;
    let neg = pairs.len() as f64 - pos;
    if pos == 0.0 || neg == 0.0 {
        return 0.5;
    }
    // Rank-sum with average ranks for ties.
    let mut rank_sum = 0.0f64;
    let mut i = 0;
    while i < pairs.len() {
        let mut j = i;
        while j + 1 < pairs.len() && pairs[j + 1].0 == pairs[i].0 {
            j += 1;
        }
        let avg = (i + j) as f64 / 2.0 + 1.0;
        for p in &pairs[i..=j] {
            if p.1 {
                rank_sum += avg;
            }
        }
        i = j + 1;
    }
    (rank_sum - pos * (pos + 1.0) / 2.0) / (pos * neg)
}

pub fn day(n: i64) -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH + time::Duration::days(20_000 + n)
}
