//! P2-ENG-1 offline evaluation: next-attempt correctness AUC on speechocean762.
//!
//! There is no real Phase 1 learner data yet, so each speechocean762 speaker
//! (Mandarin L1, 20 utterances, human phone accuracy 0 to 2) is treated as a
//! learner whose utterances, ordered by utterance ID, are successive attempts.
//! For every phone of utterance `t`, the model predicts correctness from the
//! state after utterances `< t`; the label is "correct" when the phone accuracy
//! is at least 1.5. Learner-model settings are picked on the train speakers and
//! reported on the test speakers. The shipped `zh` priors
//! (`content/priors/zh.json`) were computed from the train split only
//! (`examples/engine_priors.rs`), so the test speakers stay held out.
//!
//! Data: `$SPEECHOCEAN762_DIR` (default: `$CLEARSPEAK_ML_DIR/data/speechocean762`). The test
//! is skipped (passes with a note) when the data is absent, as in CI.
//! Run: `cargo test -p clearspeak-engine --test auc_speechocean -- --nocapture`.

mod support;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use clearspeak_domain::{
    AudioQuality, CefrLevel, EvidenceSource, Item, ItemKind, LearnerState, PhoneError, PhoneScore,
    PhoneToken, Phoneme, ScoringResult, SkillId, WordScore,
};
use clearspeak_engine::learner::{self, LearnerModelConfig};
use clearspeak_engine::skills::SkillTable;
use serde::Deserialize;
use uuid::Uuid;

const DEFAULT_DIR: &str = "ml/data/speechocean762";

#[derive(Deserialize)]
struct Word {
    phones: Vec<String>,
    #[serde(rename = "phones-accuracy")]
    accuracy: Vec<f32>,
}

#[derive(Deserialize)]
struct Utt {
    words: Vec<Word>,
}

/// One utterance as (word -> [(phone, accuracy)]).
type Seq = Vec<Vec<Vec<(Phoneme, f32)>>>;

fn load(dir: &Path) -> Option<(BTreeMap<String, Seq>, BTreeMap<String, Seq>)> {
    let scores = std::fs::read_to_string(dir.join("resource/scores.json")).ok()?;
    let scores: HashMap<String, Utt> = serde_json::from_str(&scores).ok()?;
    let split = |name: &str| -> Option<BTreeMap<String, Seq>> {
        let text = std::fs::read_to_string(dir.join(format!("{name}/utt2spk"))).ok()?;
        let mut by_spk: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for line in text.lines() {
            let mut it = line.split_whitespace();
            if let (Some(u), Some(s)) = (it.next(), it.next()) {
                by_spk.entry(s.to_owned()).or_default().push(u.to_owned());
            }
        }
        let mut out = BTreeMap::new();
        for (spk, mut utts) in by_spk {
            utts.sort();
            let seq: Seq = utts
                .iter()
                .filter_map(|u| scores.get(u))
                .map(|u| {
                    u.words
                        .iter()
                        .map(|w| {
                            w.phones
                                .iter()
                                .zip(&w.accuracy)
                                .filter_map(|(p, a)| {
                                    p.parse::<PhoneToken>().ok().map(|t| (t.phoneme, *a))
                                })
                                .collect()
                        })
                        .collect()
                })
                .collect();
            out.insert(spk, seq);
        }
        Some(out)
    };
    Some((split("train")?, split("test")?))
}

fn skill(p: Phoneme) -> SkillId {
    SkillId::Phone {
        phone: p,
        context: None,
    }
}

fn to_attempt(utt: &[Vec<(Phoneme, f32)>], n: u128) -> (Item, ScoringResult) {
    let mut skills = BTreeSet::new();
    let words: Vec<WordScore> = utt
        .iter()
        .map(|w| WordScore {
            text: String::new(),
            start_ms: 0,
            end_ms: 0,
            score_0_100: 0,
            stress: None,
            phones: w
                .iter()
                .map(|&(p, a)| {
                    skills.insert(skill(p));
                    PhoneScore {
                        expected: p,
                        recognized: Some(p),
                        start_ms: 0,
                        end_ms: 0,
                        gop: 0.0,
                        score_0_100: (a * 50.0).round().clamp(0.0, 100.0) as u8,
                        error: (a < 1.5).then_some(PhoneError::Distortion),
                        confidence: 1.0,
                        level: None,
                        p_accented: None,
                        p_wrong: None,
                    }
                })
                .collect(),
        })
        .collect();
    let item = Item {
        id: Uuid::from_u128(n),
        content_id: format!("so-{n}"),
        kind: ItemKind::Sentence,
        text: String::new(),
        phones: String::new(),
        skills: skills.into_iter().collect(),
        primary_skill: None,
        level: CefrLevel::B1,
        l1_tags: vec![],
    };
    let result = ScoringResult {
        attempt_id: Uuid::from_u128(n),
        model_version: "speechocean762-human".into(),
        audio_quality: AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
        words,
        prosody: None,
        overall_0_100: 0,
        utterance_check: None,
        strictness: None,
    };
    (item, result)
}

/// How predictions are made.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// The learner model as shipped (priors from the skill table: population
    /// priors for zh plain phones, profile likelihoods elsewhere).
    Model,
    /// Skill-table prior only, never updated.
    PriorOnly,
    /// Per-phone correct rate of the train speakers (not personalised).
    Population,
    /// The learner model with priors set to the train per-phone rate.
    ModelPopulationPrior,
}

fn evaluate(
    data: &BTreeMap<String, Seq>,
    skills: &SkillTable,
    cfg: &LearnerModelConfig,
    mode: Mode,
    pop: &BTreeMap<Phoneme, f32>,
) -> (f64, usize) {
    let t0 = support::day(0);
    let mut pairs: Vec<(f32, bool)> = Vec::new();
    let mut n = 0u128;
    for (si, (_, seq)) in data.iter().enumerate() {
        let mut state = LearnerState::new(Uuid::from_u128(si as u128), Some("zh".into()), None, t0);
        if mode == Mode::ModelPopulationPrior {
            for (&p, &rate) in pop {
                let k = cfg.prior_strength;
                let mut m =
                    learner::initial_mastery(state.user_id, &skill(p), Some("zh"), skills, cfg);
                m.alpha = rate * k;
                m.beta = (1.0 - rate) * k;
                m.p_mastery = rate;
                state.skills.insert(skill(p), m);
            }
        }
        for (ui, utt) in seq.iter().enumerate() {
            for w in utt {
                for &(p, a) in w {
                    let pred = match mode {
                        Mode::Population => pop.get(&p).copied().unwrap_or(0.9),
                        Mode::PriorOnly => skills.prior(&skill(p), Some("zh")),
                        _ => learner::mastery_or_prior(&state, &skill(p), skills, cfg).p_mastery,
                    };
                    pairs.push((pred, a >= 1.5));
                }
            }
            n += 1;
            let (item, result) = to_attempt(utt, n);
            // Utterances 10 minutes apart.
            let at = t0 + time::Duration::minutes(10 * ui as i64);
            let ev = learner::extract_evidence(&item, &result, EvidenceSource::Practice, at, cfg);
            learner::apply_evidence(&mut state, &ev, skills, cfg);
        }
    }
    let len = pairs.len();
    (support::auc(&mut pairs), len)
}

#[test]
fn next_attempt_auc_on_speechocean762() {
    let dir = std::env::var("SPEECHOCEAN762_DIR")
        .map(PathBuf::from)
        .or_else(|_| {
            std::env::var("CLEARSPEAK_ML_DIR")
                .map(|ml| PathBuf::from(ml).join("data").join("speechocean762"))
        })
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_DIR));
    let Some((train, test)) = load(&dir) else {
        eprintln!("speechocean762 not found at {}; skipping", dir.display());
        return;
    };
    let skills = support::skills();

    // Per-phone correct rate on train (for the population baselines).
    let mut counts: BTreeMap<Phoneme, (f32, f32)> = BTreeMap::new();
    for seq in train.values() {
        for utt in seq {
            for w in utt {
                for &(p, a) in w {
                    let e = counts.entry(p).or_default();
                    e.0 += f32::from(u8::from(a >= 1.5));
                    e.1 += 1.0;
                }
            }
        }
    }
    let pop: BTreeMap<Phoneme, f32> = counts
        .into_iter()
        .map(|(p, (c, n))| (p, (c + 1.0) / (n + 2.0)))
        .collect();

    // Pick prior strength on train.
    let mut best = (0.0f64, LearnerModelConfig::default());
    for k in [1.0f32, 2.0, 4.0, 8.0, 16.0] {
        let cfg = LearnerModelConfig {
            prior_strength: k,
            ..LearnerModelConfig::default()
        };
        let (a, _) = evaluate(&train, &skills, &cfg, Mode::Model, &pop);
        eprintln!("train  model k={k:>4}: AUC {a:.4}");
        if a > best.0 {
            best = (a, cfg);
        }
    }
    let cfg = best.1;
    let mut best_h = (0.0f64, LearnerModelConfig::default());
    for k in [1.0f32, 2.0, 4.0, 8.0, 16.0] {
        let c = LearnerModelConfig {
            prior_strength: k,
            ..LearnerModelConfig::default()
        };
        let (a, _) = evaluate(&train, &skills, &c, Mode::ModelPopulationPrior, &pop);
        eprintln!("train  model+pop-prior k={k:>4}: AUC {a:.4}");
        if a > best_h.0 {
            best_h = (a, c);
        }
    }
    let default = LearnerModelConfig::default();
    let (m_def, n) = evaluate(&test, &skills, &default, Mode::Model, &pop);
    let (m_best, _) = evaluate(&test, &skills, &cfg, Mode::Model, &pop);
    let (prior, _) = evaluate(&test, &skills, &default, Mode::PriorOnly, &pop);
    let (popu, _) = evaluate(&test, &skills, &default, Mode::Population, &pop);
    let (hyb, _) = evaluate(&test, &skills, &best_h.1, Mode::ModelPopulationPrior, &pop);
    eprintln!("test speakers {}, phone predictions {n}", test.len());
    eprintln!("test   model (default config)          AUC {m_def:.4}");
    eprintln!(
        "test   model (k={} picked on train)     AUC {m_best:.4}",
        cfg.prior_strength
    );
    eprintln!("test   skill-table prior only           AUC {prior:.4}");
    eprintln!("test   train per-phone rate (no user)   AUC {popu:.4}");
    eprintln!(
        "test   model + train per-phone prior (k={})  AUC {hyb:.4}",
        best_h.1.prior_strength
    );
    // P2-ENG-1 target (on this stand-in for Phase 1 data).
    assert!(m_def >= 0.75, "learner model AUC below target: {m_def}");
}
