//! Strict free speech (PA-ML-6): Whisper's words against the free phone decode.
//!
//! Whisper's language model writes the word the speaker *meant*, so a learner
//! who says "sink" for "think" still gets "think" in the transcript, and the
//! read-speech scorer then aligns the audio to "think" and is lenient. The
//! free phone decode ([`clearspeak_speech::recognise`]) has no language model:
//! it writes what the acoustic model heard. A word whose expected phones and
//! whose free phones disagree strongly was not said the way the transcript
//! claims.
//!
//! [`check_probe`] decides per word from two measurements the acoustic model
//! gives ([`WordProbe`]): the *forced-vs-free likelihood ratio per frame* (how
//! much worse the expected phones explain the audio than the free decode does;
//! near 0 when the word was said as expected) and a weighted edit distance
//! between the expected phones and the free phones of the word's region, which
//! is lenient where the free decode itself is unreliable (vowel neighbours) and
//! strict where it is not (consonants). A word is
//! * `Wrong` when the ratio is at most [`StrictConfig::wrong_lr`] and the
//!   normalised distance at least [`StrictConfig::wrong_norm`];
//! * `Accented` when the ratio is at most [`StrictConfig::accent_lr`], the
//!   distance at least [`StrictConfig::accent_norm`] and the edit alignment
//!   found a clear substitution;
//! * otherwise unflagged.
//!
//! [`apply`] then writes phone-level verdicts into the word: `Wrong` for a
//! clearly substituted phone of a `Wrong` word, `Accented` for a near-class
//! substitution, any substitution of an `Accented` word and the host of an
//! inserted vowel. Nothing is set on an unflagged word, and nothing on a phone
//! the scorer already judged.
//!
//! The thresholds are chosen on the dev half of the PA-EVAL-1 synthetic accent
//! set, the native TTS clips and the speechocean762 mild-accent speakers, and
//! reported once on the test half (see `STRICT.md`).

use clearspeak_domain::{PhoneError, PhoneLevel, PhoneScore, Phoneme, WordScore};

/// One phone of the free decode with its span in the scored audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreeSpan {
    /// The decoded phone.
    pub phoneme: Phoneme,
    /// Start, milliseconds.
    pub start_ms: u32,
    /// End, milliseconds.
    pub end_ms: u32,
    /// Mean frame posterior of the phone, 0 to 1.
    pub posterior: f32,
}

/// An inserted phone the forced-vs-free comparison found (PA-ML-3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProbeInsertion {
    /// Index of the expected phone it follows; `None` before the first phone.
    pub after_phone_index: Option<usize>,
    /// The inserted phone.
    pub phoneme: Phoneme,
    /// Its mean posterior.
    pub posterior: f32,
}

/// What the acoustic model says about one word of a run.
#[derive(Debug, Clone, PartialEq)]
pub struct WordProbe {
    /// The pronunciation the word was aligned to (phones, no stress); the same
    /// phones, in order, as the scorer's `WordScore.phones[].expected` when the
    /// scorer chose the same variant.
    pub expected: Vec<Phoneme>,
    /// Free decode phones of the word's region, times relative to the run's audio.
    pub free: Vec<FreeSpan>,
    /// Forced minus free path log-likelihood per speech frame over the word's
    /// region ([`clearspeak_speech::recognise::WordEvidence::lr_per_frame`]):
    /// near 0 when the word was said as expected, strongly negative otherwise.
    pub lr_per_frame: f32,
    /// Inserted phones.
    pub insertions: Vec<ProbeInsertion>,
}

/// Where the free phone decode comes from. The scoring service implements it
/// over its acoustic model and lexicon: one forced alignment of the run's words,
/// one free decode ([`clearspeak_speech::recognise::recognise`]) and
/// `forced_vs_free`, all over the emission it already computed for the run.
pub trait FreePhoneSource: Send + Sync + 'static {
    /// Probe a run: `words` are the run's normalised words, `samples` its
    /// 16 kHz audio. One probe per word, in order; `None` when it cannot (audio
    /// too short, a word the lexicon lacks, model error).
    fn probe(&self, samples: &[f32], words: &[String]) -> Option<Vec<WordProbe>>;
}

/// Tunables of the strict check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrictConfig {
    /// A word is `Wrong` when its forced-vs-free ratio per frame is at most this
    /// (negative) and [`StrictConfig::wrong_norm`] holds.
    pub wrong_lr: f32,
    /// Minimum normalised edit distance of a `Wrong` word.
    pub wrong_norm: f32,
    /// A word is `Accented` when its ratio is at most this and
    /// [`StrictConfig::accent_norm`] holds and it has a clear substitution.
    pub accent_lr: f32,
    /// Minimum normalised edit distance of an `Accented` word.
    pub accent_norm: f32,
    /// Cost of an expected phone the free decode lacks.
    pub deletion_cost: f32,
    /// Cost of a free phone the word does not expect (posterior at least
    /// [`StrictConfig::insertion_min_posterior`]); cheaper ones cost half.
    pub insertion_cost: f32,
    /// Free phones under this posterior count half as insertions.
    pub insertion_min_posterior: f32,
    /// Multiplier on both ratio thresholds when Whisper itself was unsure of the
    /// word (its lowest token probability under
    /// [`StrictConfig::unsure_token_prob`]). 1.0 turns the signal off.
    pub unsure_factor: f32,
    /// See [`StrictConfig::unsure_factor`].
    pub unsure_token_prob: f32,
}

impl Default for StrictConfig {
    fn default() -> Self {
        Self {
            wrong_lr: -1.0,
            wrong_norm: 0.15,
            accent_lr: -0.3,
            accent_norm: 0.1,
            deletion_cost: 0.8,
            insertion_cost: 0.6,
            insertion_min_posterior: 0.6,
            unsure_factor: 1.0,
            unsure_token_prob: 0.5,
        }
    }
}

/// Substitution cost of saying `f` where `e` was expected: 0 equal, 0.3 for
/// neighbouring vowels, up to 1.0 for unrelated phones.
pub fn substitution_cost(e: Phoneme, f: Phoneme) -> f32 {
    use Phoneme::*;
    if e == f {
        return 0.0;
    }
    let pair = |a: Phoneme, b: Phoneme| (e == a && f == b) || (e == b && f == a);
    match (e.is_vowel(), f.is_vowel()) {
        (true, true) => {
            if pair(Iy, Ih)
                || pair(Eh, Ae)
                || pair(Aa, Ao)
                || pair(Uw, Uh)
                || pair(Ah, Er)
                || pair(Ah, Ih)
                || pair(Ah, Uh)
            {
                0.3
            } else {
                0.6
            }
        }
        (false, false) => {
            if pair(P, B)
                || pair(T, D)
                || pair(K, G)
                || pair(F, V)
                || pair(S, Z)
                || pair(Sh, Zh)
                || pair(Ch, Jh)
                || pair(Th, Dh)
                || pair(M, N)
                || pair(N, Ng)
                || pair(M, Ng)
            {
                0.8
            } else {
                1.0
            }
        }
        _ => {
            if pair(R, Er) || pair(Y, Iy) || pair(W, Uw) || pair(L, Ah) {
                0.5
            } else {
                1.0
            }
        }
    }
}

/// What the edit alignment found about one expected phone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Evidence {
    /// The free decode has `heard` where the word expects this phone; `cost` is
    /// [`substitution_cost`].
    Substituted {
        /// The free phone.
        heard: Phoneme,
        /// Substitution cost.
        cost: f32,
        /// Posterior of the free phone.
        posterior: f32,
    },
    /// No free phone matches this expected phone.
    Deleted,
    /// A free phone with no expected counterpart follows this phone.
    InsertedAfter {
        /// The extra phone.
        heard: Phoneme,
        /// Its posterior.
        posterior: f32,
    },
}

/// How strongly a word disagrees with its free phones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordVerdict {
    /// A phone was not the intended one.
    Wrong,
    /// Intended phones, audibly off.
    Accented,
}

/// Result of [`check_probe`].
#[derive(Debug, Clone, PartialEq)]
pub struct WordCheck {
    /// Weighted edit distance of the expected phones to the free phones.
    pub distance: f32,
    /// `distance / max(expected phones, 2)`.
    pub normalised: f32,
    /// The probe's forced-vs-free ratio per frame.
    pub lr_per_frame: f32,
    /// `None` when the word agrees with its free phones.
    pub verdict: Option<WordVerdict>,
    /// Per expected phone, what the edit alignment found, plus inserted phones
    /// of the probe (as [`Evidence::InsertedAfter`] on their host phone).
    pub evidence: Vec<(usize, Evidence)>,
}

impl WordCheck {
    /// True when the word got a verdict.
    pub fn flagged(&self) -> bool {
        self.verdict.is_some()
    }
}

#[derive(Clone, Copy)]
enum Step {
    Match,
    Sub,
    Del,
    Ins,
}

fn align(e: &[Phoneme], f: &[FreeSpan], cfg: &StrictConfig) -> (f32, Vec<(usize, Evidence)>) {
    let (m, n) = (e.len(), f.len());
    let ins = |s: &FreeSpan| {
        if s.posterior >= cfg.insertion_min_posterior {
            cfg.insertion_cost
        } else {
            cfg.insertion_cost * 0.5
        }
    };
    let mut cost = vec![vec![0.0f32; n + 1]; m + 1];
    let mut step = vec![vec![Step::Match; n + 1]; m + 1];
    for i in 1..=m {
        cost[i][0] = cost[i - 1][0] + cfg.deletion_cost;
        step[i][0] = Step::Del;
    }
    for j in 1..=n {
        cost[0][j] = cost[0][j - 1] + ins(&f[j - 1]);
        step[0][j] = Step::Ins;
    }
    for i in 1..=m {
        for j in 1..=n {
            let sc = substitution_cost(e[i - 1], f[j - 1].phoneme);
            let diag = cost[i - 1][j - 1] + sc;
            let del = cost[i - 1][j] + cfg.deletion_cost;
            let insc = cost[i][j - 1] + ins(&f[j - 1]);
            let (c, s) = if diag <= del && diag <= insc {
                (diag, if sc == 0.0 { Step::Match } else { Step::Sub })
            } else if del <= insc {
                (del, Step::Del)
            } else {
                (insc, Step::Ins)
            };
            cost[i][j] = c;
            step[i][j] = s;
        }
    }
    let (mut i, mut j) = (m, n);
    let mut ev = Vec::new();
    while i > 0 || j > 0 {
        match step[i][j] {
            Step::Match => {
                i -= 1;
                j -= 1;
            }
            Step::Sub => {
                ev.push((
                    i - 1,
                    Evidence::Substituted {
                        heard: f[j - 1].phoneme,
                        cost: substitution_cost(e[i - 1], f[j - 1].phoneme),
                        posterior: f[j - 1].posterior,
                    },
                ));
                i -= 1;
                j -= 1;
            }
            Step::Del => {
                ev.push((i - 1, Evidence::Deleted));
                i -= 1;
            }
            Step::Ins => {
                // Host: the expected phone before the insertion (the first
                // phone hosts an insertion before the word).
                let host = i.saturating_sub(1);
                if f[j - 1].posterior >= cfg.insertion_min_posterior && m > 0 {
                    ev.push((
                        host,
                        Evidence::InsertedAfter {
                            heard: f[j - 1].phoneme,
                            posterior: f[j - 1].posterior,
                        },
                    ));
                }
                j -= 1;
            }
        }
    }
    ev.reverse();
    (cost[m][n], ev)
}

/// Decide whether one probed word disagrees with its free phones.
/// `whisper_min_token_prob` is the lowest token probability Whisper gave the
/// word (1.0 when unknown). `None` when the word has no expected phones.
pub fn check_probe(
    probe: &WordProbe,
    whisper_min_token_prob: f32,
    cfg: &StrictConfig,
) -> Option<WordCheck> {
    if probe.expected.is_empty() {
        return None;
    }
    let (distance, mut evidence) = align(&probe.expected, &probe.free, cfg);
    // Inserted phones come from the calibrated insertion detector, not from the
    // edit alignment.
    evidence.retain(|(_, e)| !matches!(e, Evidence::InsertedAfter { .. }));
    for i in &probe.insertions {
        let host = i
            .after_phone_index
            .unwrap_or(0)
            .min(probe.expected.len() - 1);
        evidence.push((
            host,
            Evidence::InsertedAfter {
                heard: i.phoneme,
                posterior: i.posterior,
            },
        ));
    }
    evidence.sort_by_key(|(i, _)| *i);
    let normalised = distance / probe.expected.len().max(2) as f32;
    let scale = if whisper_min_token_prob < cfg.unsure_token_prob {
        cfg.unsure_factor
    } else {
        1.0
    };
    let lr = probe.lr_per_frame;
    let clear_sub = evidence
        .iter()
        .any(|(_, e)| matches!(e, Evidence::Substituted { cost, .. } if *cost >= 0.8));
    let verdict = if lr <= cfg.wrong_lr * scale && normalised >= cfg.wrong_norm {
        Some(WordVerdict::Wrong)
    } else if (lr <= cfg.accent_lr * scale && normalised >= cfg.accent_norm && clear_sub)
        || probe.insertions.iter().any(|i| i.posterior >= 0.5)
    {
        Some(WordVerdict::Accented)
    } else {
        None
    };
    Some(WordCheck {
        distance,
        normalised,
        lr_per_frame: lr,
        verdict,
        evidence,
    })
}

/// Write a flagged word's evidence into its [`WordScore`]: the phones the
/// scorer called fine and the free decode contradicts get `level`, `p_wrong` /
/// `p_accented`, and for `Wrong` the matching `error`, `recognized`, a phone
/// score of at most 35 and a confidence the user interface will show (capped by
/// `confidence_cap`, normally the word's ASR confidence). The word score drops
/// to the plan's strict blend of its phones (`0.7 * min + 0.3 * mean`) when
/// that is lower. A flagged word with no phone-level evidence marks its
/// lowest-scored phone `Accented`. Returns the number of phones changed.
pub fn apply(ws: &mut WordScore, check: &WordCheck, confidence_cap: f32) -> usize {
    let Some(verdict) = check.verdict else {
        return 0;
    };
    let excess = ((check.lr_per_frame.abs() - 0.3) / 3.0).clamp(0.0, 1.0);
    let judged = |p: &PhoneScore| {
        p.error.is_some() || matches!(p.level, Some(PhoneLevel::Wrong | PhoneLevel::Accented))
    };
    let mut changed = 0;
    for &(idx, ev) in &check.evidence {
        let Some(p) = ws.phones.get_mut(idx) else {
            continue;
        };
        // Respect a verdict the scorer already gave.
        if judged(p) {
            continue;
        }
        let wrong_word = verdict == WordVerdict::Wrong;
        let (level, error, recognized) = match ev {
            Evidence::Substituted { heard, cost, .. } if wrong_word && cost >= 0.8 => (
                PhoneLevel::Wrong,
                Some(PhoneError::Substitution),
                Some(heard),
            ),
            Evidence::Substituted { .. } => (PhoneLevel::Accented, None, p.recognized),
            // A phone the free decode lacks is the weakest evidence there is (it
            // drops about one phone in ten of native speech): never a verdict
            // of its own, only the word-level one.
            Evidence::Deleted => continue,
            Evidence::InsertedAfter { .. } => (PhoneLevel::Accented, None, p.recognized),
        };
        mark(p, level, error, recognized, excess, confidence_cap);
        changed += 1;
    }
    if changed == 0 {
        // The word disagrees but the alignment cannot say where: the phone the
        // scorer liked least carries the doubt.
        if let Some(p) = ws
            .phones
            .iter_mut()
            .filter(|p| !judged(p))
            .min_by_key(|p| p.score_0_100)
        {
            let recognized = p.recognized;
            mark(
                p,
                PhoneLevel::Accented,
                None,
                recognized,
                0.0,
                confidence_cap,
            );
            changed += 1;
        }
    }
    if changed > 0 && !ws.phones.is_empty() {
        let scores: Vec<f32> = ws.phones.iter().map(|p| f32::from(p.score_0_100)).collect();
        let min = scores.iter().copied().fold(f32::INFINITY, f32::min);
        let mean = scores.iter().sum::<f32>() / scores.len() as f32;
        let blend = (0.7 * min + 0.3 * mean).round().clamp(0.0, 100.0) as u8;
        ws.score_0_100 = ws.score_0_100.min(blend);
    }
    changed
}

fn mark(
    p: &mut PhoneScore,
    level: PhoneLevel,
    error: Option<PhoneError>,
    recognized: Option<Phoneme>,
    excess: f32,
    confidence_cap: f32,
) {
    let strength = 0.55 + 0.4 * excess;
    p.level = Some(level);
    p.p_accented = Some(strength.max(p.p_accented.unwrap_or(0.0)));
    p.error = error;
    if level == PhoneLevel::Wrong {
        p.p_wrong = Some(strength.max(p.p_wrong.unwrap_or(0.0)));
        p.recognized = recognized;
        p.score_0_100 = p.score_0_100.min(35);
    } else {
        p.score_0_100 = p.score_0_100.min(75);
    }
    p.confidence = strength
        .min(confidence_cap)
        .max(p.confidence.min(confidence_cap));
}

#[cfg(test)]
mod tests {
    use super::*;
    use Phoneme::*;

    fn span(phoneme: Phoneme, i: u32) -> FreeSpan {
        FreeSpan {
            phoneme,
            start_ms: i * 60,
            end_ms: i * 60 + 60,
            posterior: 0.9,
        }
    }

    fn probe(e: &[Phoneme], f: &[Phoneme], lr: f32) -> WordProbe {
        WordProbe {
            expected: e.to_vec(),
            free: f
                .iter()
                .enumerate()
                .map(|(i, &p)| span(p, i as u32))
                .collect(),
            lr_per_frame: lr,
            insertions: Vec::new(),
        }
    }

    fn check(e: &[Phoneme], f: &[Phoneme], lr: f32) -> WordCheck {
        check_probe(&probe(e, f, lr), 1.0, &StrictConfig::default()).unwrap()
    }

    #[test]
    fn identical_phones_are_not_flagged() {
        let c = check(&[Th, Ih, Ng, K], &[Th, Ih, Ng, K], -0.05);
        assert_eq!(c.distance, 0.0);
        assert_eq!(c.verdict, None);
        assert!(c.evidence.is_empty());
    }

    #[test]
    fn a_clear_substitution_with_a_bad_ratio_is_wrong() {
        let c = check(&[Th, Ih, Ng, K], &[S, Ih, Ng, K], -2.0);
        assert_eq!(c.verdict, Some(WordVerdict::Wrong), "{c:?}");
        let mut ws = word(&[Th, Ih, Ng, K]);
        assert_eq!(apply(&mut ws, &c, 0.9), 1);
        let p = &ws.phones[0];
        assert_eq!(p.level, Some(PhoneLevel::Wrong));
        assert_eq!(p.error, Some(PhoneError::Substitution));
        assert_eq!(p.recognized, Some(S));
        assert!(p.p_wrong.unwrap() > 0.5 && p.confidence >= 0.5);
        assert!(p.score_0_100 <= 35 && ws.score_0_100 < 90);
        assert!(ws.phones[1..].iter().all(|p| p.level.is_none()));
    }

    #[test]
    fn a_mild_ratio_with_a_clear_substitution_is_only_accented() {
        let c = check(&[Th, Ih, Ng, K], &[S, Ih, Ng, K], -0.6);
        assert_eq!(c.verdict, Some(WordVerdict::Accented));
        let mut ws = word(&[Th, Ih, Ng, K]);
        apply(&mut ws, &c, 1.0);
        assert_eq!(ws.phones[0].level, Some(PhoneLevel::Accented));
        assert_eq!(ws.phones[0].error, None);
        assert_eq!(ws.phones[0].p_wrong, None);
    }

    #[test]
    fn a_good_ratio_is_never_flagged_whatever_the_edit_distance() {
        let c = check(&[Th, Ih, Ng, K], &[S, Ih, Ng, K], -0.1);
        assert_eq!(c.verdict, None);
        let mut ws = word(&[Th, Ih, Ng, K]);
        assert_eq!(apply(&mut ws, &c, 1.0), 0);
    }

    #[test]
    fn neighbouring_vowels_alone_are_not_a_clear_substitution() {
        let c = check(&[S, T, R, Iy, T], &[S, T, R, Ih, T], -0.6);
        assert_eq!(c.verdict, None, "{c:?}");
    }

    #[test]
    fn a_deleted_phone_flags_the_word_but_is_not_marked_itself() {
        let c = check(&[S, T, Ow, N], &[S, Ow, N], -2.5);
        assert_eq!(c.verdict, Some(WordVerdict::Wrong));
        assert_eq!(c.evidence, vec![(1, Evidence::Deleted)]);
        let mut ws = word(&[S, T, Ow, N]);
        ws.phones[2].score_0_100 = 70;
        apply(&mut ws, &c, 1.0);
        // The doubt goes to the phone the scorer liked least, as "close".
        assert_eq!(ws.phones[1].level, None);
        assert_eq!(ws.phones[2].level, Some(PhoneLevel::Accented));
        assert_eq!(ws.phones[2].error, None);
    }

    #[test]
    fn an_inserted_vowel_marks_its_host_accented() {
        let mut p = probe(&[S, T, Ow, N], &[S, T, Ow, N], -0.1);
        p.insertions.push(ProbeInsertion {
            after_phone_index: Some(0),
            phoneme: Ih,
            posterior: 0.8,
        });
        let c = check_probe(&p, 1.0, &StrictConfig::default()).unwrap();
        assert_eq!(c.verdict, Some(WordVerdict::Accented));
        let mut ws = word(&[S, T, Ow, N]);
        apply(&mut ws, &c, 1.0);
        assert_eq!(ws.phones[0].level, Some(PhoneLevel::Accented));
    }

    #[test]
    fn without_phone_evidence_the_lowest_scored_phone_carries_the_doubt() {
        let c = WordCheck {
            distance: 0.0,
            normalised: 0.0,
            lr_per_frame: -1.0,
            verdict: Some(WordVerdict::Accented),
            evidence: Vec::new(),
        };
        let mut ws = word(&[K, Ae, T]);
        ws.phones[1].score_0_100 = 60;
        assert_eq!(apply(&mut ws, &c, 1.0), 1);
        assert_eq!(ws.phones[1].level, Some(PhoneLevel::Accented));
    }

    #[test]
    fn existing_scorer_verdicts_are_kept() {
        let c = check(&[Th, Ih, Ng, K], &[S, Ih, Ng, K], -2.0);
        let mut ws = word(&[Th, Ih, Ng, K]);
        ws.phones[0].error = Some(PhoneError::Distortion);
        // The evidence phone is already judged; the fallback does not fire
        // because the word changed nothing.
        let before = ws.phones[0];
        apply(&mut ws, &c, 1.0);
        assert_eq!(ws.phones[0], before);
    }

    #[test]
    fn unsure_whisper_relaxes_the_ratio_thresholds() {
        let p = probe(&[K, Ae, G], &[K, Ae, K], -0.8);
        let cfg = StrictConfig {
            unsure_factor: 0.5,
            ..Default::default()
        };
        assert_eq!(
            check_probe(&p, 0.9, &cfg).unwrap().verdict,
            Some(WordVerdict::Accented)
        );
        assert_eq!(
            check_probe(&p, 0.2, &cfg).unwrap().verdict,
            Some(WordVerdict::Wrong)
        );
    }

    fn word(ps: &[Phoneme]) -> WordScore {
        WordScore {
            text: "w".into(),
            start_ms: 0,
            end_ms: 100 * ps.len() as u32,
            score_0_100: 95,
            stress: None,
            phones: ps
                .iter()
                .enumerate()
                .map(|(i, &p)| PhoneScore {
                    expected: p,
                    recognized: Some(p),
                    start_ms: i as u32 * 100,
                    end_ms: i as u32 * 100 + 100,
                    gop: -0.1,
                    score_0_100: 95,
                    error: None,
                    confidence: 0.8,
                    level: None,
                    p_accented: None,
                    p_wrong: None,
                })
                .collect(),
        }
    }
}
