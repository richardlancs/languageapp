//! Learning engine for Clearspeak.
//!
//! Owns: the learner model (per-skill mastery with uncertainty), the FSRS-style
//! scheduler over skills, the exercise selector, and the feedback composer.
//!
//! Phase 1 ships only the rule-based feedback composer ([`FeedbackComposer`]).
//! It turns a [`ScoringResult`] into a short, ranked list of [`FeedbackTip`]s:
//!
//! * one tip per skill (repeated errors are merged), at most [`MAX_ERROR_TIPS`]
//!   error tips, ranked by severity and intelligibility impact (functional load
//!   from `content/skills.yaml`);
//! * Phase 5A: a phone with `level = accented` (no error) gets a minor "close" tip,
//!   ranked after wrong sounds, and is never the skill of the positive tip; when every
//!   tip is a close one the positive tip says so (`positive.close`) instead of praising;
//! * phones whose verdict confidence is below [`MIN_CONFIDENCE`] get no error tip;
//! * when the learner's L1 profile lists the error, the tip uses its explanation
//!   and carries its skill ID; otherwise the skill is `phone:<P>`;
//! * one positive `info` tip when the attempt is good overall (overall score of
//!   at least [`GOOD_OVERALL`] and no major tip). Its skill is the best-scored
//!   phone of the attempt (`rhythm:sentence` if there are no phones);
//! * text comes from `content/feedback/<lang>.yaml`, keyed, with fallback to `en`.
//!
//! If the audio was too short to score (`audio_quality.too_short`), no tips are
//! produced: the API layer reports that condition itself.
//!
//! Phase 2 adds the adaptive engine as pure, deterministic functions:
//! [`learner`] (P2-ENG-1, Beta-Bernoulli per skill), [`scheduler`] (P2-ENG-2,
//! FSRS-6 over skills), [`selector`] (P2-ENG-3), [`placement`] (P2-ENG-4) and
//! [`progress`], configured by [`EngineConfig`] and fed by
//! [`skills::SkillTable`] and [`bank::ItemBank`]. The `attempt.scored` consumer
//! should call [`learner::extract_evidence`] then [`learner::observe`] (Beta
//! update plus FSRS review) once per attempt ID.

#![forbid(unsafe_code)]

pub mod bank;
mod config;
pub mod courses;
pub mod learner;
mod load;
pub mod placement;
pub mod progress;
pub mod scheduler;
pub mod selector;
pub mod skills;
mod text;
pub mod weakness;

pub use config::EngineConfig;

use std::collections::HashMap;
use std::path::Path;

use clearspeak_domain::{
    FeedbackTip, PhoneError, PhoneLevel, PhoneScore, Phoneme, ScoringResult, SkillId, TipSeverity,
};

use load::{Ctx, Entry, Likelihood, PhoneInfo, Profile};

/// Verdicts with confidence below this get no error tip (documented UI threshold).
pub const MIN_CONFIDENCE: f32 = 0.5;
/// Maximum number of error tips returned (a positive note is extra).
pub const MAX_ERROR_TIPS: usize = 3;
/// Overall score from which the attempt counts as good (positive note).
pub const GOOD_OVERALL: u8 = 80;

/// Errors from loading the content directory.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// A file or directory could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        /// Path that failed.
        path: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// A file did not parse.
    #[error("cannot parse {0}")]
    Parse(String),
    /// Content is inconsistent (unknown skill, missing template, ...).
    #[error("invalid content: {0}")]
    Invalid(String),
}

/// Rule-based feedback composer (P1-ENG-1). Immutable after `load`, so it can be shared.
#[derive(Debug)]
pub struct FeedbackComposer {
    skills: HashMap<SkillId, u8>,
    phones: HashMap<Phoneme, PhoneInfo>,
    profiles: HashMap<String, Profile>,
    templates: text::Catalog,
}

/// The kind of error after normalising inconsistent inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Substitution,
    Deletion,
    Insertion,
    Distortion,
    /// Phase 5A: the intended phoneme, but audibly accented (level `accented`).
    Accented,
}

/// Position of one phone inside its word.
#[derive(Debug, Clone, Copy)]
struct Place {
    word_initial: bool,
    word_final: bool,
    onset: bool,
    coda: bool,
    cluster: bool,
    intervocalic: bool,
    before_iy: bool,
    before_uw: bool,
    before_s_cluster: bool,
}

struct Candidate<'a> {
    word: usize,
    phone: usize,
    kind: Kind,
    expected: Phoneme,
    produced: Option<Phoneme>,
    ctx_coda: bool,
    ctx_cluster: bool,
    skill: SkillId,
    entry: Option<&'a Entry>,
    severity: TipSeverity,
    impact: f32,
}

fn places(phones: &[PhoneScore]) -> Vec<Place> {
    let n = phones.len();
    let vowel = |i: usize| phones[i].expected.is_vowel();
    let first_v = (0..n).find(|&i| vowel(i));
    let last_v = (0..n).rev().find(|&i| vowel(i));
    (0..n)
        .map(|i| {
            let cons = !vowel(i);
            let mut lo = i;
            while lo > 0 && !vowel(lo - 1) {
                lo -= 1;
            }
            let mut hi = i;
            while hi + 1 < n && !vowel(hi + 1) {
                hi += 1;
            }
            let run = hi - lo + 1;
            let onset = cons && first_v.is_some_and(|f| i < f);
            let coda = cons && last_v.is_some_and(|l| i > l);
            let cluster = cons && run >= 2;
            let next = phones.get(i + 1).map(|p| p.expected);
            Place {
                word_initial: i == 0,
                word_final: i + 1 == n,
                onset,
                coda,
                cluster,
                intervocalic: cons && !onset && !coda && run == 1,
                before_iy: next == Some(Phoneme::Iy),
                before_uw: next == Some(Phoneme::Uw),
                before_s_cluster: phones[i].expected == Phoneme::S && onset && cluster,
            }
        })
        .collect()
}

fn ctx_matches(ctx: Ctx, p: &Place) -> bool {
    match ctx {
        Ctx::Any => true,
        Ctx::Onset => p.onset || p.word_initial,
        Ctx::Coda => p.coda,
        Ctx::Cluster => p.cluster,
        Ctx::OnsetCluster => p.cluster && p.onset,
        Ctx::CodaCluster => p.cluster && p.coda,
        Ctx::Intervocalic => p.intervocalic,
        Ctx::WordInitial => p.word_initial,
        Ctx::WordFinal => p.word_final,
        Ctx::BeforeIy => p.before_iy,
        Ctx::BeforeUw => p.before_uw,
        Ctx::BeforeSCluster => p.before_s_cluster,
        Ctx::Unknown => false,
    }
}

/// Best matching entry: highest likelihood, then most specific context.
fn best<'a>(entries: &'a [Entry], p: &Place, keep: impl Fn(&Entry) -> bool) -> Option<&'a Entry> {
    entries
        .iter()
        .filter(|e| ctx_matches(e.ctx, p) && keep(e))
        .max_by_key(|e| (e.likelihood, e.ctx != Ctx::Any))
}

fn likelihood_weight(l: Option<Likelihood>) -> f32 {
    match l {
        Some(Likelihood::High) => 1.2,
        Some(Likelihood::Low) => 0.9,
        _ => 1.0,
    }
}

impl FeedbackComposer {
    /// Load the composer from a content directory (normally `content/`), reading
    /// `l1_profiles/*.yaml`, `skills.yaml`, `phonemes.json` and `feedback/*.yaml`.
    ///
    /// Fails if a file is missing or malformed, a profile names a skill that is
    /// not in `skills.yaml`, or the English templates lack any required key
    /// (including one `how`/`example` pair for each of the 39 phones).
    pub fn load(content_dir: &Path) -> Result<Self, EngineError> {
        let skills = load::load_skills(content_dir)?;
        let phones = load::load_phones(content_dir)?;
        let profiles = load::load_profiles(content_dir, &skills)?;
        let templates = text::Catalog::new(load::load_templates(content_dir)?);
        templates.validate(&phones)?;
        Ok(Self {
            skills,
            phones,
            profiles,
            templates,
        })
    }

    /// Language codes (lowercase) of the loaded L1 profiles, sorted.
    pub fn l1_codes(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.profiles.keys().map(String::as_str).collect();
        v.sort_unstable();
        v
    }

    /// Compose feedback for one scored attempt. Never panics; see the crate docs
    /// for the rules. `l1` is a profile code such as `"zh"` (unknown or `None`
    /// means no L1-specific advice); `ui_lang` selects the template language and
    /// falls back to `"en"`.
    pub fn compose(
        &self,
        result: &ScoringResult,
        l1: Option<&str>,
        ui_lang: &str,
    ) -> Vec<FeedbackTip> {
        if result.audio_quality.too_short {
            return Vec::new();
        }
        let profile = l1.and_then(|c| self.profiles.get(&text::primary_tag(c)));
        let lang = self.templates.pick(ui_lang);

        let mut cands: Vec<Candidate<'_>> = Vec::new();
        for (wi, word) in result.words.iter().enumerate() {
            let pl = places(&word.phones);
            for (pi, ph) in word.phones.iter().enumerate() {
                if let Some(c) = self.candidate(wi, pi, ph, &pl[pi], profile) {
                    cands.push(c);
                }
            }
        }

        // Merge repeated errors of the same skill, keeping the highest-impact instance.
        let mut merged: Vec<(Candidate<'_>, usize)> = Vec::new();
        for c in cands {
            match merged.iter_mut().find(|(m, _)| m.skill == c.skill) {
                Some((m, n)) => {
                    *n += 1;
                    // A wrong sound outranks an accented one of the same skill.
                    let better = match (m.kind == Kind::Accented, c.kind == Kind::Accented) {
                        (true, false) => true,
                        (false, true) => false,
                        _ => c.impact > m.impact,
                    };
                    if better {
                        *m = c;
                    }
                }
                None => merged.push((c, 1)),
            }
        }
        merged.sort_by(|(a, _), (b, _)| {
            b.severity
                .cmp(&a.severity)
                .then((a.kind == Kind::Accented).cmp(&(b.kind == Kind::Accented)))
                .then(b.impact.total_cmp(&a.impact))
                .then(a.word.cmp(&b.word))
                .then(a.phone.cmp(&b.phone))
        });
        merged.truncate(MAX_ERROR_TIPS);

        let has_major = merged.iter().any(|(c, _)| c.severity == TipSeverity::Major);
        let had_errors = !merged.is_empty();
        let only_accented = had_errors && merged.iter().all(|(c, _)| c.kind == Kind::Accented);
        let mut tips: Vec<FeedbackTip> = merged
            .iter()
            .map(|(c, n)| FeedbackTip {
                skill_id: c.skill.clone(),
                word_index: u32::try_from(c.word).ok(),
                phone_index: u32::try_from(c.phone).ok(),
                severity: c.severity,
                message: self.render(lang, c, result, profile, *n),
            })
            .collect();

        if !has_major {
            let good = result.overall_0_100 >= GOOD_OVERALL;
            let key = match (good, had_errors) {
                (true, false) => Some("positive.perfect"),
                (true, true) if only_accented => Some("positive.close"),
                (true, true) => Some("positive.good"),
                // Nothing was wrong but the score is below "good": only say "could not hear"
                // when the scorer really judged (almost) nothing (FIX-007).
                (false, false) if mostly_judged(result) => Some("positive.keep_going"),
                (false, false) => Some("positive.try_again"),
                (false, true) => None,
            };
            if let Some(key) = key {
                tips.push(FeedbackTip {
                    skill_id: positive_skill(result),
                    word_index: None,
                    phone_index: None,
                    severity: TipSeverity::Info,
                    message: self.templates.get(lang, key).to_owned(),
                });
            }
        }
        tips
    }

    fn load_of(&self, skill: &SkillId, expected: Phoneme) -> u8 {
        self.skills
            .get(skill)
            .or_else(|| {
                self.skills.get(&SkillId::Phone {
                    phone: expected,
                    context: None,
                })
            })
            .copied()
            .unwrap_or(3)
    }

    fn candidate<'a>(
        &self,
        word: usize,
        phone: usize,
        ph: &PhoneScore,
        place: &Place,
        profile: Option<&'a Profile>,
    ) -> Option<Candidate<'a>> {
        // Phase 5A: an accented phone has no error but still gets a "close" tip.
        let accented = ph.error.is_none() && ph.level == Some(PhoneLevel::Accented);
        let err = match ph.error {
            Some(e) => e,
            None if accented => PhoneError::Distortion,
            None => return None,
        };
        // Written so that NaN is suppressed too.
        if ph.confidence.is_nan() || ph.confidence < MIN_CONFIDENCE {
            return None;
        }
        let expected = ph.expected;
        let produced = ph.recognized.filter(|r| *r != expected);
        let kind = match err {
            _ if accented => Kind::Accented,
            PhoneError::Substitution if produced.is_some() => Kind::Substitution,
            PhoneError::Substitution if ph.recognized.is_some() => Kind::Distortion,
            PhoneError::Substitution | PhoneError::Deletion => Kind::Deletion,
            PhoneError::Insertion => Kind::Insertion,
            PhoneError::Distortion => Kind::Distortion,
        };
        let produced = match kind {
            Kind::Insertion => ph.recognized,
            Kind::Substitution => produced,
            _ => None,
        };

        let (entry, skill) = match (kind, profile) {
            (Kind::Substitution, Some(p)) => {
                let e = produced.and_then(|r| {
                    best(&p.substitutions, place, |e| {
                        e.targets.contains(&expected) && e.produced.contains(&r)
                    })
                });
                (e, e.map(|e| e.skill.clone()))
            }
            (Kind::Deletion, Some(p)) => {
                let e = best(&p.deletions, place, |e| e.targets.contains(&expected));
                (e, e.map(|e| e.skill.clone()))
            }
            (Kind::Distortion | Kind::Accented, Some(p)) => {
                let e = best(&p.distortions, place, |e| e.targets.contains(&expected));
                (e, e.map(|e| e.skill.clone()))
            }
            (Kind::Insertion, Some(p)) => {
                let e = best(&p.insertions, place, |e| {
                    produced.is_none_or(|r| e.produced.contains(&r))
                });
                // Prefer the skill of the phone that was expected at this slot.
                let skill = e.map(|e| {
                    std::iter::once(&e.skill)
                        .chain(e.also_skills.iter())
                        .find(|s| skill_phone(s) == Some(expected))
                        .unwrap_or(&e.skill)
                        .clone()
                });
                (e, skill)
            }
            _ => (None, None),
        };
        let skill = skill.unwrap_or(SkillId::Phone {
            phone: expected,
            context: None,
        });

        let mut load = self.load_of(&skill, expected);
        if kind == Kind::Deletion && !expected.is_vowel() {
            load = (load + 1).min(5);
        } else if matches!(kind, Kind::Distortion | Kind::Accented) {
            load = load.saturating_sub(1).max(1);
        }
        let severity = if kind == Kind::Accented {
            TipSeverity::Minor
        } else if load >= 4 {
            TipSeverity::Major
        } else {
            TipSeverity::Minor
        };
        let shortfall = f32::from(100u8.saturating_sub(ph.score_0_100)) / 100.0;
        // Accented phones rank below wrong ones of the same weight.
        let kind_weight = if kind == Kind::Accented { 0.5 } else { 1.0 };
        let impact = f32::from(load)
            * kind_weight
            * (1.0 + shortfall)
            * likelihood_weight(entry.map(|e| e.likelihood))
            * ph.confidence.clamp(0.0, 1.0);
        Some(Candidate {
            word,
            phone,
            kind,
            expected,
            produced,
            ctx_coda: place.coda || place.word_final,
            ctx_cluster: place.cluster,
            skill,
            entry,
            severity,
            impact,
        })
    }

    fn render(
        &self,
        lang: &str,
        c: &Candidate<'_>,
        result: &ScoringResult,
        profile: Option<&Profile>,
        count: usize,
    ) -> String {
        let t = &self.templates;
        let word = result
            .words
            .get(c.word)
            .map(|w| text::clip(&w.text, 40))
            .unwrap_or_default();
        let exp_info = self.phones.get(&c.expected);
        let ipa = |p: Option<&PhoneInfo>| p.map(|i| format!("/{}/", i.ipa)).unwrap_or_default();
        let expected = ipa(exp_info);
        let produced = ipa(c.produced.and_then(|p| self.phones.get(&p)));
        let mut parts: Vec<String> = Vec::new();

        let header = match (c.kind, c.produced.is_some()) {
            (Kind::Substitution, _) => "error.substitution",
            (Kind::Deletion, _) => "error.deletion",
            (Kind::Insertion, true) => "error.insertion",
            (Kind::Insertion, false) => "error.insertion_unknown",
            (Kind::Distortion, _) => "error.distortion",
            (Kind::Accented, _) => "error.accented",
        };
        parts.push(text::fill(
            t.get(lang, header),
            &[
                ("word", &word),
                ("expected", &expected),
                ("produced", &produced),
            ],
        ));

        if let Some(entry) = c.entry {
            let note = entry
                .note
                .as_deref()
                .map(text::clean_note)
                .filter(|n| !n.is_empty());
            let l1_name = profile.map(|p| p.name.as_str()).unwrap_or_default();
            parts.push(match note {
                Some(n) => text::fill(t.get(lang, "l1.lead"), &[("note", &n)]),
                None => text::fill(t.get(lang, "l1.generic"), &[("l1_name", l1_name)]),
            });
        }

        match c.kind {
            Kind::Deletion if c.ctx_cluster => {
                parts.push(t.get(lang, "context.deletion_cluster").to_owned());
            }
            Kind::Deletion if c.ctx_coda => {
                parts.push(t.get(lang, "context.deletion_coda").to_owned());
            }
            Kind::Insertion => parts.push(t.get(lang, "context.insertion").to_owned()),
            _ => {}
        }

        let key = |suffix: &str| format!("phone.{}.{suffix}", c.expected);
        parts.push(text::fill(
            t.get(lang, "tip.how"),
            &[
                ("expected", &expected),
                ("example", t.get(lang, &key("example"))),
                ("how", t.get(lang, &key("how"))),
            ],
        ));

        if c.kind == Kind::Substitution
            && let (Some(e), Some(p)) = (exp_info, c.produced.and_then(|p| self.phones.get(&p)))
        {
            let hints = self.hints(lang, e, p);
            if !hints.is_empty() {
                let joined = hints.join(t.get(lang, "hint.join"));
                parts.push(text::fill(
                    t.get(lang, "tip.compared"),
                    &[("produced", &produced), ("hints", &joined)],
                ));
            }
        }

        if count > 1 {
            parts.push(text::fill(
                t.get(lang, "merged.more"),
                &[("count", &count.to_string())],
            ));
        }
        parts
            .iter()
            .map(|p| text::sentence(p))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Up to two hints on how the expected phone differs from the produced one,
    /// derived from the articulatory features in `phonemes.json`.
    fn hints(&self, lang: &str, e: &PhoneInfo, p: &PhoneInfo) -> Vec<String> {
        let t = &self.templates;
        let mut out: Vec<String> = Vec::new();
        if !e.vowel && !p.vowel {
            if e.place != p.place
                && let Some(pl) = &e.place
            {
                let phrase = t.get(lang, &format!("place.{pl}"));
                out.push(text::fill(t.get(lang, "hint.place"), &[("place", phrase)]));
            }
            if e.manner != p.manner
                && let Some(m) = &e.manner
            {
                let phrase = t.get(lang, &format!("manner.{}", m.replace(' ', "_")));
                out.push(text::fill(
                    t.get(lang, "hint.manner"),
                    &[("manner", phrase)],
                ));
            }
            if e.voiced != p.voiced
                && let Some(v) = e.voiced
            {
                let phrase = t.get(
                    lang,
                    if v {
                        "voicing.voiced"
                    } else {
                        "voicing.voiceless"
                    },
                );
                out.push(text::fill(
                    t.get(lang, "hint.voicing"),
                    &[("voicing", phrase)],
                ));
            }
        } else if e.vowel && p.vowel {
            let mut push = |key: &str| out.push(t.get(lang, key).to_owned());
            match (e.height, p.height) {
                (Some(a), Some(b)) if a < b => push("hint.height_up"),
                (Some(a), Some(b)) if a > b => push("hint.height_down"),
                _ => {}
            }
            match (e.backness, p.backness) {
                (Some(a), Some(b)) if a < b => push("hint.backness_front"),
                (Some(a), Some(b)) if a > b => push("hint.backness_back"),
                _ => {}
            }
            match (e.rounded, p.rounded) {
                (Some(true), Some(false)) => push("hint.rounded"),
                (Some(false), Some(true)) => push("hint.unrounded"),
                _ => {}
            }
            match (e.diphthong, p.diphthong) {
                (true, false) => push("hint.glide"),
                (false, true) => push("hint.steady"),
                _ => {}
            }
            match (e.tense, p.tense) {
                (Some(true), Some(false)) => push("hint.tense"),
                (Some(false), Some(true)) => push("hint.lax"),
                _ => {}
            }
        }
        out.truncate(2);
        out
    }
}

/// At least half of the phones got a confident verdict. When true, "I could not hear any
/// single sound" would be false, so the composer must not say it.
fn mostly_judged(result: &ScoringResult) -> bool {
    let (mut total, mut judged) = (0usize, 0usize);
    for p in result.words.iter().flat_map(|w| w.phones.iter()) {
        total += 1;
        if p.level != Some(PhoneLevel::Unjudged) && p.confidence >= MIN_CONFIDENCE {
            judged += 1;
        }
    }
    total > 0 && judged * 2 >= total
}

fn skill_phone(s: &SkillId) -> Option<Phoneme> {
    match s {
        SkillId::Phone { phone, .. } => Some(*phone),
        _ => None,
    }
}

fn positive_skill(result: &ScoringResult) -> SkillId {
    result
        .words
        .iter()
        .flat_map(|w| w.phones.iter())
        .filter(|p| !matches!(p.level, Some(PhoneLevel::Accented | PhoneLevel::Wrong)))
        .max_by_key(|p| p.score_0_100)
        .map_or_else(
            || SkillId::Rhythm("sentence".to_owned()),
            |p| SkillId::Phone {
                phone: p.expected,
                context: None,
            },
        )
}
