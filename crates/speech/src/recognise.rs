//! Free phone recognition beside the forced alignment (Phase 5A, cause C5).
//!
//! The forced alignment in [`crate::gop`] only ever looks for the expected
//! phones, so a different word, a different sentence or an added vowel still
//! produces a plausible path. This module decodes the same emission with no
//! target: a CTC phone loop over the 39 phones, using the same espeak tokens as
//! [`crate::tokens`] (AH and ER keep both of their tokens, so there are 41
//! units). Two decoders:
//!
//! - [`greedy`]: per-frame argmax over blank and the 41 units, runs collapsed.
//! - [`recognise`]: exact Viterbi over the phone loop with a phone bigram prior
//!   estimated from CMUdict ([`PhoneBigram`]). The loop has only `2 * 41 + 1`
//!   states, so the full search costs less than a beam would and never prunes.
//!
//! [`forced_vs_free`] then compares, word by word, the forced path with the
//! free path: their log-likelihood ratio per speech frame, the free phones in
//! the word, and inserted phones (a confident free phone with no counterpart in
//! the expected phones, for example a vowel added after a final consonant).
//!
//! Path scores here are acoustic only (sums of emission log-probabilities along
//! the path); the prior steers the free decode but is not part of
//! [`FreeDecode::path_logprob`], so forced and free scores are comparable.

use clearspeak_domain::{PhoneToken, Phoneme, Stress};

use crate::align::Emission;
use crate::gop::{AlignedUtterance, phone_index};
use crate::lexicon::parse_phones;
use crate::tokens::{PhoneVocab, posterior_tokens};

/// One phone of the free decode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreePhone {
    /// The recognised phone. AH and ER carry the stress their token implies
    /// (`ə` is AH0, `ʌ` is AH1, `ɚ` is ER0, `ɜː` is ER1), so
    /// [`PhoneVocab::target_id`] gives back the decoded token; other vowels
    /// have no stress.
    pub token: PhoneToken,
    /// First frame (inclusive).
    pub start_frame: usize,
    /// Last frame (exclusive).
    pub end_frame: usize,
    /// Mean frame posterior (probability, 0..1) of the decoded token over the
    /// phone's frames.
    pub posterior: f32,
}

/// The unconstrained decode of one utterance.
#[derive(Debug, Clone, PartialEq)]
pub struct FreeDecode {
    /// Recognised phones in time order.
    pub phones: Vec<FreePhone>,
    /// Acoustic log-probability of the decoded CTC path (prior excluded).
    pub path_logprob: f32,
}

/// Index of the "start of utterance" row in [`PhoneBigram`].
const BOS: usize = 39;

/// Phone bigram log-probabilities `ln P(next | prev)`, rows in
/// `Phoneme::ALL` order plus a start-of-utterance row, columns in
/// `Phoneme::ALL` order.
#[derive(Debug, Clone, PartialEq)]
pub struct PhoneBigram {
    logp: [[f32; 39]; 40],
}

impl PhoneBigram {
    /// The prior estimated from CMUdict (`ml/data/cmudict.dict`, every
    /// pronunciation once) by [`PhoneBigram::from_pronunciations`], embedded
    /// so the scorer needs no extra file. A test checks it against the file.
    pub fn cmudict() -> Self {
        let mut logp = [[0f32; 39]; 40];
        for (r, row) in logp.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = f32::from(CMUDICT_BIGRAM_CENTI_NATS[r][c]) / -100.0;
            }
        }
        Self { logp }
    }

    /// Every transition equally likely (a prior of weight 0 in effect).
    pub fn uniform() -> Self {
        Self {
            logp: [[-(39f32.ln()); 39]; 40],
        }
    }

    /// Estimate from pronunciations, each counted once. Inside a word every
    /// phone pair is counted; across words, as the lexicon has no word order,
    /// a word-final phone `u` is followed by word-initial phone `v` in
    /// proportion to how many words start with `v`. The start row is the
    /// word-initial distribution. Add-one smoothing.
    pub fn from_pronunciations<'a>(prons: impl IntoIterator<Item = &'a [PhoneToken]>) -> Self {
        let mut c = [[0f64; 39]; 40];
        let mut initial = [0f64; 39];
        let mut fin = [0f64; 39];
        let mut n = 0f64;
        for p in prons {
            let Some(first) = p.first() else { continue };
            let idx: Vec<usize> = p.iter().map(|t| phone_index(t.phoneme)).collect();
            initial[phone_index(first.phoneme)] += 1.0;
            fin[*idx.last().expect("non-empty")] += 1.0;
            for w in idx.windows(2) {
                c[w[0]][w[1]] += 1.0;
            }
            n += 1.0;
        }
        let mut logp = [[0f32; 39]; 40];
        for r in 0..40 {
            let mut row = [0f64; 39];
            for v in 0..39 {
                row[v] = if r == BOS {
                    initial[v]
                } else if n > 0.0 {
                    c[r][v] + fin[r] * initial[v] / n
                } else {
                    0.0
                };
            }
            let total: f64 = row.iter().sum::<f64>() + 39.0;
            for v in 0..39 {
                logp[r][v] = ((row[v] + 1.0) / total).ln() as f32;
            }
        }
        Self { logp }
    }

    /// Estimate from CMUdict text (`word P1 P2 ...`); lines that do not parse
    /// are skipped.
    pub fn from_cmudict_text(text: &str) -> Self {
        let prons: Vec<Vec<PhoneToken>> = text
            .lines()
            .filter_map(|raw| {
                let line = raw.split('#').next().unwrap_or("").trim();
                if line.is_empty() || line.starts_with(";;;") {
                    return None;
                }
                let (_, phones) = line.split_once(char::is_whitespace)?;
                parse_phones(phones).ok()
            })
            .collect();
        Self::from_pronunciations(prons.iter().map(Vec::as_slice))
    }

    /// `ln P(next | prev)`; `prev = None` is the start of the utterance.
    pub fn logp(&self, prev: Option<Phoneme>, next: Phoneme) -> f32 {
        let r = prev.map_or(BOS, phone_index);
        self.logp[r][phone_index(next)]
    }

    /// The table in centi-nats (negated, rounded), as embedded in this file.
    pub fn to_centi_nats(&self) -> [[u16; 39]; 40] {
        let mut out = [[0u16; 39]; 40];
        for (o, r) in out.iter_mut().zip(&self.logp) {
            for (x, v) in o.iter_mut().zip(r) {
                *x = (-v * 100.0).round().clamp(0.0, f32::from(u16::MAX)) as u16;
            }
        }
        out
    }
}

/// Settings of the phone-loop decode.
#[derive(Debug, Clone, PartialEq)]
pub struct RecogniseConfig {
    /// Weight of the bigram log-prior per phone transition (0 turns the prior off).
    pub prior_weight: f32,
    /// Added to the path score for every phone started (negative = insertion
    /// penalty).
    pub phone_bonus: f32,
    /// The prior.
    pub bigram: PhoneBigram,
}

impl Default for RecogniseConfig {
    /// The defaults chosen on the speechocean762 train clips (`RECOGNISE.md`).
    fn default() -> Self {
        Self {
            prior_weight: DEFAULT_PRIOR_WEIGHT,
            phone_bonus: DEFAULT_PHONE_BONUS,
            bigram: PhoneBigram::cmudict(),
        }
    }
}

/// Default [`RecogniseConfig::prior_weight`].
pub const DEFAULT_PRIOR_WEIGHT: f32 = 0.2;
/// Default [`RecogniseConfig::phone_bonus`].
pub const DEFAULT_PHONE_BONUS: f32 = 0.0;

/// One decoding unit: a model token of one of the 39 phones.
#[derive(Debug, Clone, Copy)]
struct Unit {
    id: usize,
    phone: usize,
    token: PhoneToken,
}

fn units(vocab: &PhoneVocab) -> Vec<Unit> {
    let mut out = Vec::with_capacity(41);
    for (j, &p) in Phoneme::ALL.iter().enumerate() {
        for (&id, tok) in vocab.posterior_ids(j).iter().zip(posterior_tokens(p)) {
            let stress = match tok {
                "ə" | "ɚ" => Some(Stress::Unstressed),
                "ʌ" | "ɜː" => Some(Stress::Primary),
                _ => None,
            };
            out.push(Unit {
                id,
                phone: j,
                token: PhoneToken { phoneme: p, stress },
            });
        }
    }
    out
}

/// Turn a per-frame unit labelling (`None` = blank, and a new phone wherever
/// `starts[t]` is set) into phones.
fn collect(
    em: &Emission<'_>,
    units: &[Unit],
    blank: usize,
    lab: &[Option<usize>],
    starts: &[bool],
) -> FreeDecode {
    let mut phones: Vec<FreePhone> = Vec::new();
    let mut score = 0f32;
    let mut acc = 0f32;
    for (t, l) in lab.iter().enumerate() {
        let row = em.row(t);
        match *l {
            None => score += row[blank],
            Some(u) => {
                let lp = row[units[u].id];
                score += lp;
                if starts[t] {
                    if let Some(last) = phones.last_mut() {
                        last.posterior = acc / (last.end_frame - last.start_frame) as f32;
                    }
                    acc = 0.0;
                    phones.push(FreePhone {
                        token: units[u].token,
                        start_frame: t,
                        end_frame: t + 1,
                        posterior: 0.0,
                    });
                } else if let Some(last) = phones.last_mut() {
                    last.end_frame = t + 1;
                }
                acc += lp.exp();
            }
        }
    }
    if let Some(last) = phones.last_mut() {
        last.posterior = acc / (last.end_frame - last.start_frame) as f32;
    }
    FreeDecode {
        phones,
        path_logprob: score,
    }
}

/// Greedy CTC decode: per frame the best of blank and the 41 phone tokens,
/// repeats merged, blanks dropped.
pub fn greedy(em: &Emission<'_>, vocab: &PhoneVocab) -> FreeDecode {
    let units = units(vocab);
    let mut lab = Vec::with_capacity(em.frames);
    let mut starts = Vec::with_capacity(em.frames);
    let mut prev: Option<usize> = None;
    for t in 0..em.frames {
        let row = em.row(t);
        let mut best = (row[vocab.blank], None);
        for (k, u) in units.iter().enumerate() {
            if row[u.id] > best.0 {
                best = (row[u.id], Some(k));
            }
        }
        starts.push(best.1.is_some() && best.1 != prev);
        lab.push(best.1);
        prev = best.1;
    }
    collect(em, &units, vocab.blank, &lab, &starts)
}

/// Free decode with the default settings ([`RecogniseConfig::default`]).
pub fn recognise(em: &Emission<'_>, vocab: &PhoneVocab) -> FreeDecode {
    recognise_with(em, vocab, &RecogniseConfig::default())
}

/// Free decode: exact Viterbi over a CTC phone loop. States are "in unit `u`",
/// "blank after unit `u`" and "leading blank". Entering a unit from another
/// unit, from the blank after any unit (the same one included, which is how a
/// doubled phone is spelled in CTC) or from the leading blank scores
/// `prior_weight * ln P(phone | previous phone) + phone_bonus`.
pub fn recognise_with(em: &Emission<'_>, vocab: &PhoneVocab, cfg: &RecogniseConfig) -> FreeDecode {
    let units = units(vocab);
    let n = units.len();
    let blank = vocab.blank;
    if em.frames == 0 {
        return FreeDecode {
            phones: Vec::new(),
            path_logprob: 0.0,
        };
    }
    let ph = |u: usize| Phoneme::ALL[units[u].phone];
    let mut tr = vec![0f32; n * n];
    for u in 0..n {
        for v in 0..n {
            tr[u * n + v] =
                cfg.prior_weight * cfg.bigram.logp(Some(ph(u)), ph(v)) + cfg.phone_bonus;
        }
    }
    let start_tr: Vec<f32> = (0..n)
        .map(|v| cfg.prior_weight * cfg.bigram.logp(None, ph(v)) + cfg.phone_bonus)
        .collect();

    let s_len = 2 * n + 1;
    let lead = 2 * n;
    let neg = f32::NEG_INFINITY;
    let mut prev = vec![neg; s_len];
    let mut cur = vec![neg; s_len];
    // Back-pointer: the previous state (s_len <= 255 for 41 units; u16 to be safe).
    let mut bp = vec![0u16; em.frames * s_len];
    let row0 = em.row(0);
    for v in 0..n {
        prev[v] = start_tr[v] + row0[units[v].id];
        bp[v] = lead as u16;
    }
    prev[lead] = row0[blank];
    bp[lead] = lead as u16;
    for t in 1..em.frames {
        let row = em.row(t);
        // Best way to leave each unit (from its label or its trailing blank).
        let leave: Vec<(f32, usize)> = (0..n)
            .map(|u| {
                if prev[u] >= prev[n + u] {
                    (prev[u], u)
                } else {
                    (prev[n + u], n + u)
                }
            })
            .collect();
        for v in 0..n {
            let mut best = (prev[v], v);
            let from_lead = prev[lead] + start_tr[v];
            if from_lead > best.0 {
                best = (from_lead, lead);
            }
            for (u, &(score, state)) in leave.iter().enumerate() {
                // From unit v's own label, staying is the only move.
                let (score, state) = if u == v {
                    (prev[n + v], n + v)
                } else {
                    (score, state)
                };
                let x = score + tr[u * n + v];
                if x > best.0 {
                    best = (x, state);
                }
            }
            cur[v] = best.0 + row[units[v].id];
            bp[t * s_len + v] = best.1 as u16;
        }
        for u in 0..n {
            let (score, state) = leave[u];
            cur[n + u] = score + row[blank];
            bp[t * s_len + n + u] = state as u16;
        }
        cur[lead] = prev[lead] + row[blank];
        bp[t * s_len + lead] = lead as u16;
        std::mem::swap(&mut prev, &mut cur);
    }
    let mut s = (0..s_len)
        .max_by(|&a, &b| prev[a].total_cmp(&prev[b]))
        .expect("states");
    let mut states = vec![0usize; em.frames];
    for t in (0..em.frames).rev() {
        states[t] = s;
        s = bp[t * s_len + s] as usize;
    }
    let lab: Vec<Option<usize>> = states.iter().map(|&s| (s < n).then_some(s)).collect();
    let starts: Vec<bool> = (0..em.frames)
        .map(|t| states[t] < n && (t == 0 || states[t - 1] != states[t]))
        .collect();
    collect(em, &units, blank, &lab, &starts)
}

/// A phone the learner added: present in the free decode, absent from the
/// expected phones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Insertion {
    /// Index, within the word, of the expected phone it follows; `None` if it
    /// comes before the word's first phone.
    pub after_phone_index: Option<usize>,
    /// The inserted phone.
    pub token: PhoneToken,
    /// First frame (inclusive).
    pub start_frame: usize,
    /// Last frame (exclusive).
    pub end_frame: usize,
    /// Mean frame posterior of the inserted phone (0..1).
    pub posterior: f32,
}

/// Forced-vs-free evidence for one word.
#[derive(Debug, Clone, PartialEq)]
pub struct WordEvidence {
    /// Forced path log-likelihood minus free path log-likelihood over the
    /// word's region, divided by its speech frames (frames where either path
    /// is in a phone). Near 0 when the learner said the expected phones;
    /// strongly negative when they said something else.
    pub lr_per_frame: f32,
    /// Free phones whose midpoint falls in the word's region.
    pub free_phones: Vec<PhoneToken>,
    /// Inserted phones.
    pub insertions: Vec<Insertion>,
    /// The word's region, `start_frame..end_frame`: from the middle of the gap
    /// before the word to the middle of the gap after it (the first word starts
    /// at frame 0, the last ends at the last frame).
    pub start_frame: usize,
    /// End of the region (exclusive).
    pub end_frame: usize,
    /// Frames of the region where either path is in a phone.
    pub speech_frames: usize,
}

/// Thresholds for reporting an insertion.
#[derive(Debug, Clone, PartialEq)]
pub struct EvidenceConfig {
    /// Minimum mean posterior of the free phone.
    pub min_posterior: f32,
    /// Minimum free-minus-forced log-likelihood over the free phone's frames,
    /// in nats: the forced path must explain those frames clearly worse.
    pub min_gain: f32,
}

impl Default for EvidenceConfig {
    /// Chosen for at most one false insertion per 50 words on native speech
    /// (`RECOGNISE.md`).
    fn default() -> Self {
        Self {
            min_posterior: DEFAULT_INSERTION_MIN_POSTERIOR,
            min_gain: DEFAULT_INSERTION_MIN_GAIN,
        }
    }
}

/// Default [`EvidenceConfig::min_posterior`].
pub const DEFAULT_INSERTION_MIN_POSTERIOR: f32 = 0.5;
/// Default [`EvidenceConfig::min_gain`].
pub const DEFAULT_INSERTION_MIN_GAIN: f32 = 3.0;

/// Per-word forced-vs-free evidence with the default thresholds.
pub fn forced_vs_free(
    aligned: &AlignedUtterance,
    free: &FreeDecode,
    em: &Emission<'_>,
    vocab: &PhoneVocab,
) -> Vec<WordEvidence> {
    forced_vs_free_with(aligned, free, em, vocab, &EvidenceConfig::default())
}

/// Per-word forced-vs-free evidence. `aligned` and `free` must come from the
/// same emission `em`.
pub fn forced_vs_free_with(
    aligned: &AlignedUtterance,
    free: &FreeDecode,
    em: &Emission<'_>,
    vocab: &PhoneVocab,
    cfg: &EvidenceConfig,
) -> Vec<WordEvidence> {
    let frames = em.frames;
    let blank = vocab.blank;
    // Per-frame log-likelihood of each path, and whether it is in a phone.
    let blank_path: Vec<f32> = (0..frames).map(|t| em.row(t)[blank]).collect();
    let mut forced = blank_path.clone();
    let mut forced_in = vec![false; frames];
    for p in &aligned.phones {
        let id = vocab.target_id(p.token);
        for t in p.start_frame..p.end_frame.min(frames) {
            forced[t] = em.row(t)[id];
            forced_in[t] = true;
        }
    }
    let mut freel = blank_path;
    let mut free_in = vec![false; frames];
    for p in &free.phones {
        let id = vocab.target_id(p.token);
        for t in p.start_frame..p.end_frame.min(frames) {
            freel[t] = em.row(t)[id];
            free_in[t] = true;
        }
    }

    // Phone index ranges of each word.
    let n_words = aligned.phones.iter().map(|p| p.word + 1).max().unwrap_or(0);
    let mut ranges: Vec<(usize, usize)> = vec![(usize::MAX, 0); n_words];
    for (i, p) in aligned.phones.iter().enumerate() {
        let r = &mut ranges[p.word];
        r.0 = r.0.min(i);
        r.1 = r.1.max(i + 1);
    }
    let present: Vec<usize> = (0..n_words)
        .filter(|&w| ranges[w].0 < ranges[w].1)
        .collect();
    let mut bounds = vec![(0usize, frames); n_words];
    for (k, &w) in present.iter().enumerate() {
        let start = if k == 0 {
            0
        } else {
            let prev_end = aligned.phones[ranges[present[k - 1]].1 - 1].end_frame;
            let first = aligned.phones[ranges[w].0].start_frame;
            (prev_end + first).div_ceil(2)
        };
        let end = if k + 1 == present.len() {
            frames
        } else {
            let last = aligned.phones[ranges[w].1 - 1].end_frame;
            let next = aligned.phones[ranges[present[k + 1]].0].start_frame;
            (last + next).div_ceil(2)
        };
        bounds[w] = (start.min(frames), end.min(frames));
    }

    (0..n_words)
        .map(|w| {
            let (rs, re) = bounds[w];
            let (a, b) = ranges[w];
            if a >= b {
                return WordEvidence {
                    lr_per_frame: 0.0,
                    free_phones: Vec::new(),
                    insertions: Vec::new(),
                    start_frame: rs,
                    end_frame: rs,
                    speech_frames: 0,
                };
            }
            let mut diff = 0f32;
            let mut speech = 0usize;
            for t in rs..re {
                diff += forced[t] - freel[t];
                speech += usize::from(forced_in[t] || free_in[t]);
            }
            let in_idx: Vec<usize> = (0..free.phones.len())
                .filter(|&i| {
                    let p = &free.phones[i];
                    let mid = (p.start_frame + p.end_frame) / 2;
                    mid >= rs && mid < re
                })
                .collect();
            let in_word: Vec<&FreePhone> = in_idx.iter().map(|&i| &free.phones[i]).collect();
            let expected: Vec<Phoneme> = aligned.phones[a..b]
                .iter()
                .map(|p| p.token.phoneme)
                .collect();
            let got: Vec<Phoneme> = in_word.iter().map(|p| p.token.phoneme).collect();
            let insertions = edit_insertions(&expected, &got)
                .into_iter()
                .filter_map(|(k, after)| {
                    let p = in_word[k];
                    // R next to ER: the model's espeak targets spell ER before
                    // a vowel as ɚ ɹ ("entering" ɛ n t ɚ ɹ ɪ ŋ, linking R in
                    // "after all") and often R after a consonant as ɚ ɹ
                    // ("suffering"), which is not an added sound.
                    let other = match p.token.phoneme {
                        Phoneme::R => Some(Phoneme::Er),
                        Phoneme::Er => Some(Phoneme::R),
                        _ => None,
                    };
                    if let Some(other) = other {
                        let global = |j: Option<usize>| j.and_then(|j| aligned.phones.get(j));
                        // Expected phones before and after the gap (utterance-wide).
                        let before = after.map_or(a.checked_sub(1), |j| Some(a + j));
                        let next = before.map_or(0, |j| j + 1);
                        let near_expected = [global(before), global(Some(next))]
                            .into_iter()
                            .flatten()
                            .any(|q| q.token.phoneme == other);
                        let near_free = [in_idx[k].checked_sub(1), Some(in_idx[k] + 1)]
                            .into_iter()
                            .flatten()
                            .filter_map(|j| free.phones.get(j))
                            .any(|q| q.token.phoneme == other);
                        if near_expected || near_free {
                            return None;
                        }
                    }
                    let gain: f32 = (p.start_frame..p.end_frame.min(frames))
                        .map(|t| freel[t] - forced[t])
                        .sum();
                    (p.posterior >= cfg.min_posterior && gain >= cfg.min_gain).then_some(
                        Insertion {
                            after_phone_index: after,
                            token: p.token,
                            start_frame: p.start_frame,
                            end_frame: p.end_frame,
                            posterior: p.posterior,
                        },
                    )
                })
                .collect();
            WordEvidence {
                lr_per_frame: diff / speech.max(1) as f32,
                free_phones: in_word.iter().map(|p| p.token).collect(),
                insertions,
                start_frame: rs,
                end_frame: re,
                speech_frames: speech,
            }
        })
        .collect()
}

/// Levenshtein alignment of `expected` to `got` (unit costs; on ties a match
/// or substitution is preferred over an insertion, an insertion over a
/// deletion). Returns, for each `got` phone aligned as an insertion, its index
/// and the index of the expected phone before it.
fn edit_insertions(expected: &[Phoneme], got: &[Phoneme]) -> Vec<(usize, Option<usize>)> {
    let (n, m) = (expected.len(), got.len());
    let mut d = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in 0..=n {
        d[at(i, 0)] = i as u32;
    }
    for j in 0..=m {
        d[at(0, j)] = j as u32;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = d[at(i - 1, j - 1)] + u32::from(expected[i - 1] != got[j - 1]);
            d[at(i, j)] = sub.min(d[at(i, j - 1)] + 1).min(d[at(i - 1, j)] + 1);
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0
            && j > 0
            && d[at(i, j)] == d[at(i - 1, j - 1)] + u32::from(expected[i - 1] != got[j - 1])
        {
            i -= 1;
            j -= 1;
        } else if j > 0 && d[at(i, j)] == d[at(i, j - 1)] + 1 {
            out.push((j - 1, i.checked_sub(1)));
            j -= 1;
        } else {
            i -= 1;
        }
    }
    out.reverse();
    out
}

/// Phone error rate helper: Levenshtein distance between two phone strings.
pub fn edit_distance(a: &[Phoneme], b: &[Phoneme]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(x != y))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// `PhoneBigram::from_cmudict_text(cmudict.dict).to_centi_nats()`.
#[rustfmt::skip]
const CMUDICT_BIGRAM_CENTI_NATS: [[u16; 39]; 40] = [
    [805, 782, 716, 808, 941, 854, 362, 468, 336, 640, 724, 782, 885, 431, 375, 544, 671, 617, 466, 262, 230, 278, 177, 456, 677, 940, 330, 136, 300, 484, 293, 559, 1010, 699, 394, 542, 604, 417, 601],
    [993, 990, 886, 997, 999, 998, 352, 422, 315, 620, 990, 999, 998, 354, 343, 609, 986, 998, 492, 218, 238, 252, 139, 312, 996, 1000, 334, 385, 257, 383, 275, 451, 1000, 931, 406, 751, 995, 456, 701],
    [656, 618, 605, 727, 829, 773, 321, 533, 345, 658, 616, 813, 781, 377, 391, 474, 587, 765, 443, 281, 176, 267, 120, 509, 698, 1032, 362, 492, 254, 511, 283, 556, 1066, 952, 416, 497, 648, 356, 841],
    [781, 746, 644, 835, 885, 857, 476, 576, 382, 822, 709, 690, 866, 275, 414, 637, 600, 704, 583, 360, 220, 468, 310, 371, 811, 931, 477, 64, 309, 506, 332, 457, 933, 921, 538, 684, 655, 436, 858],
    [554, 616, 352, 685, 766, 701, 375, 412, 304, 632, 591, 270, 706, 484, 443, 531, 433, 467, 558, 401, 327, 338, 141, 675, 647, 809, 478, 345, 207, 469, 183, 387, 811, 671, 571, 520, 579, 318, 798],
    [505, 485, 293, 619, 755, 776, 362, 610, 241, 645, 529, 323, 682, 397, 418, 556, 435, 632, 514, 275, 289, 322, 198, 652, 452, 927, 371, 308, 294, 551, 222, 672, 931, 693, 366, 537, 663, 208, 909],
    [264, 286, 199, 341, 444, 381, 650, 757, 509, 977, 266, 213, 379, 672, 698, 633, 266, 287, 631, 533, 277, 560, 601, 998, 321, 495, 648, 216, 431, 720, 615, 835, 415, 423, 673, 584, 424, 441, 970],
    [316, 292, 219, 443, 520, 396, 418, 657, 463, 822, 234, 208, 371, 452, 516, 471, 206, 219, 601, 394, 431, 383, 487, 852, 397, 602, 478, 432, 434, 597, 354, 711, 515, 314, 599, 477, 571, 680, 813],
    [345, 380, 213, 402, 474, 394, 368, 579, 415, 866, 294, 284, 382, 419, 451, 406, 196, 273, 540, 349, 356, 356, 434, 1039, 353, 653, 407, 291, 339, 506, 449, 638, 616, 413, 464, 415, 530, 312, 839],
    [516, 437, 278, 525, 463, 422, 508, 612, 338, 642, 308, 67, 480, 514, 553, 534, 306, 245, 594, 486, 515, 426, 534, 644, 458, 574, 524, 461, 453, 589, 554, 626, 644, 573, 589, 529, 496, 365, 641],
    [981, 965, 845, 1001, 1014, 1008, 450, 522, 303, 561, 965, 1013, 1010, 402, 397, 619, 949, 946, 474, 224, 190, 296, 174, 467, 876, 1022, 373, 196, 240, 441, 264, 501, 1023, 1021, 373, 734, 876, 408, 662],
    [425, 426, 329, 536, 624, 480, 312, 467, 266, 651, 399, 537, 400, 370, 309, 381, 323, 358, 427, 279, 330, 290, 309, 1028, 451, 723, 351, 370, 267, 425, 289, 471, 917, 603, 393, 421, 551, 208, 658],
    [612, 626, 469, 619, 736, 747, 339, 524, 277, 656, 543, 465, 695, 460, 380, 482, 473, 637, 417, 285, 257, 323, 223, 587, 527, 933, 375, 459, 285, 222, 157, 579, 943, 855, 331, 550, 562, 300, 529],
    [319, 336, 245, 280, 511, 294, 502, 709, 509, 911, 269, 247, 398, 573, 543, 535, 229, 288, 669, 452, 260, 477, 516, 955, 367, 611, 531, 232, 302, 615, 328, 626, 460, 464, 653, 565, 411, 704, 899],
    [273, 315, 187, 380, 540, 458, 478, 711, 445, 907, 356, 259, 344, 532, 582, 516, 288, 389, 647, 482, 270, 414, 346, 953, 298, 638, 519, 181, 445, 613, 549, 755, 458, 433, 646, 395, 437, 345, 761],
    [199, 204, 249, 286, 317, 264, 812, 894, 826, 914, 215, 313, 333, 844, 850, 834, 267, 342, 881, 792, 707, 710, 818, 915, 256, 551, 825, 635, 795, 877, 850, 904, 462, 394, 878, 318, 381, 899, 913],
    [938, 960, 933, 969, 1078, 1075, 435, 447, 297, 677, 995, 1078, 1010, 394, 371, 587, 1037, 1075, 416, 220, 260, 327, 188, 189, 1005, 1013, 368, 342, 229, 376, 275, 530, 1083, 1082, 356, 703, 804, 299, 635],
    [391, 404, 245, 520, 664, 599, 322, 454, 293, 720, 401, 430, 436, 368, 359, 373, 391, 603, 451, 270, 291, 298, 249, 738, 360, 855, 331, 348, 273, 449, 298, 542, 899, 618, 362, 423, 524, 259, 666],
    [332, 314, 173, 410, 639, 450, 473, 674, 353, 845, 209, 257, 404, 518, 544, 499, 190, 224, 626, 433, 491, 411, 552, 877, 361, 439, 486, 488, 444, 600, 528, 729, 510, 316, 602, 494, 530, 669, 836],
    [252, 304, 197, 345, 466, 513, 442, 550, 464, 932, 382, 312, 372, 488, 531, 463, 312, 293, 608, 441, 290, 415, 460, 1067, 298, 651, 478, 271, 233, 444, 304, 696, 582, 449, 576, 340, 403, 669, 907],
    [335, 308, 215, 396, 507, 343, 380, 557, 298, 862, 316, 313, 345, 410, 466, 453, 221, 217, 549, 364, 506, 364, 500, 1082, 340, 573, 436, 455, 358, 550, 348, 615, 613, 388, 447, 482, 464, 315, 880],
    [258, 277, 144, 371, 553, 369, 314, 648, 444, 943, 275, 308, 356, 475, 544, 516, 234, 332, 641, 441, 462, 503, 523, 1030, 345, 628, 278, 482, 415, 594, 527, 706, 583, 475, 619, 546, 431, 354, 923],
    [368, 403, 247, 457, 591, 462, 352, 453, 228, 793, 372, 353, 432, 383, 445, 399, 285, 307, 417, 334, 414, 383, 500, 1102, 360, 679, 408, 398, 248, 449, 223, 540, 689, 467, 446, 452, 460, 261, 808],
    [472, 433, 387, 547, 631, 583, 307, 510, 325, 779, 431, 330, 587, 361, 225, 328, 385, 571, 453, 156, 325, 309, 415, 921, 508, 841, 334, 338, 279, 435, 324, 537, 873, 729, 450, 394, 498, 290, 754],
    [503, 493, 415, 590, 700, 645, 295, 483, 289, 674, 481, 513, 602, 377, 365, 380, 417, 563, 470, 264, 194, 274, 239, 654, 587, 913, 324, 407, 251, 400, 283, 553, 861, 818, 298, 460, 524, 267, 614],
    [484, 490, 289, 641, 682, 660, 370, 407, 223, 645, 463, 309, 667, 400, 439, 473, 375, 491, 561, 338, 218, 362, 183, 719, 457, 716, 447, 380, 238, 497, 269, 543, 717, 538, 487, 539, 527, 270, 644],
    [267, 303, 245, 357, 475, 420, 517, 585, 531, 943, 265, 242, 364, 490, 572, 547, 267, 290, 655, 452, 262, 495, 539, 991, 332, 507, 564, 196, 313, 483, 337, 723, 528, 474, 658, 559, 425, 740, 929],
    [309, 279, 202, 423, 476, 353, 431, 556, 341, 786, 275, 575, 320, 496, 461, 554, 221, 200, 521, 373, 437, 386, 398, 914, 276, 554, 473, 608, 399, 541, 318, 558, 580, 357, 537, 550, 674, 426, 841],
    [384, 386, 224, 456, 584, 401, 376, 523, 422, 874, 311, 371, 449, 426, 464, 434, 252, 305, 551, 237, 346, 347, 417, 1083, 414, 732, 294, 423, 383, 542, 160, 627, 753, 442, 525, 402, 577, 640, 809],
    [324, 347, 91, 390, 546, 434, 442, 681, 522, 877, 312, 336, 393, 518, 571, 541, 245, 290, 649, 427, 390, 371, 386, 909, 384, 651, 527, 369, 488, 644, 402, 760, 467, 376, 596, 408, 550, 728, 867],
    [349, 360, 214, 413, 559, 398, 409, 607, 443, 850, 310, 247, 378, 446, 480, 442, 214, 278, 564, 377, 374, 384, 446, 1080, 351, 666, 436, 236, 214, 557, 490, 684, 620, 445, 548, 437, 559, 523, 874],
    [353, 357, 205, 306, 502, 421, 367, 566, 402, 769, 316, 262, 461, 413, 451, 423, 271, 232, 537, 344, 352, 364, 428, 800, 432, 787, 403, 244, 269, 508, 440, 655, 688, 494, 505, 362, 479, 624, 760],
    [770, 767, 765, 774, 776, 775, 526, 537, 165, 667, 767, 776, 775, 555, 468, 579, 701, 775, 665, 190, 208, 410, 408, 598, 773, 777, 579, 103, 429, 324, 323, 667, 777, 777, 665, 764, 772, 557, 777],
    [490, 540, 336, 625, 742, 646, 307, 401, 276, 615, 441, 447, 462, 411, 371, 464, 377, 441, 431, 298, 244, 257, 249, 622, 564, 906, 287, 373, 263, 405, 235, 441, 759, 829, 390, 518, 552, 267, 506],
    [298, 267, 208, 456, 585, 343, 502, 649, 414, 838, 257, 188, 332, 557, 562, 537, 190, 255, 643, 466, 369, 486, 485, 929, 354, 490, 528, 398, 440, 637, 549, 706, 672, 632, 645, 547, 456, 353, 879],
    [236, 413, 286, 235, 622, 245, 822, 905, 881, 910, 200, 256, 256, 888, 891, 885, 152, 271, 902, 865, 889, 875, 796, 911, 412, 581, 881, 826, 759, 900, 891, 908, 316, 486, 900, 895, 905, 907, 910],
    [278, 370, 152, 394, 568, 696, 817, 851, 770, 857, 337, 291, 486, 832, 835, 828, 431, 455, 847, 806, 833, 817, 693, 858, 336, 748, 823, 825, 760, 845, 776, 854, 312, 77, 846, 779, 851, 746, 857],
    [385, 372, 260, 480, 614, 476, 279, 496, 283, 776, 357, 373, 446, 347, 358, 329, 273, 361, 442, 262, 330, 279, 376, 1025, 417, 792, 313, 317, 268, 429, 357, 563, 725, 520, 424, 370, 483, 524, 746],
    [297, 515, 90, 445, 446, 500, 539, 621, 375, 641, 367, 191, 411, 570, 576, 561, 255, 312, 608, 456, 572, 486, 469, 642, 444, 641, 552, 555, 522, 604, 577, 630, 481, 385, 605, 330, 458, 625, 640],
    [424, 382, 367, 499, 596, 538, 263, 466, 285, 752, 381, 584, 554, 318, 330, 300, 349, 542, 413, 234, 320, 265, 367, 1181, 464, 845, 284, 289, 237, 399, 331, 533, 911, 734, 401, 355, 458, 494, 721],
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gop::align_utterance;
    use crate::lexicon::parse_phones;

    fn labels() -> Vec<String> {
        let mut l = vec!["<pad>".to_owned()];
        for p in Phoneme::ALL {
            for t in posterior_tokens(p) {
                l.push(t.to_owned());
            }
        }
        l
    }

    /// One frame per entry: probability 0.9 on that token (`None` = blank).
    fn emission(labels: &[String], seq: &[Option<&str>]) -> Vec<f32> {
        let v = labels.len();
        let lo = (0.1f32 / (v - 1) as f32).ln();
        let mut d = Vec::new();
        for s in seq {
            let id = s.map_or(0, |t| labels.iter().position(|l| l == t).unwrap());
            d.extend((0..v).map(|i| if i == id { 0.9f32.ln() } else { lo }));
        }
        d
    }

    fn phonemes(d: &FreeDecode) -> Vec<Phoneme> {
        d.phones.iter().map(|p| p.token.phoneme).collect()
    }

    fn ph(s: &str) -> Vec<Phoneme> {
        parse_phones(s).unwrap().iter().map(|t| t.phoneme).collect()
    }

    #[test]
    fn greedy_and_viterbi_read_a_clean_emission() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        let seq = [
            None,
            Some("k"),
            Some("k"),
            None,
            Some("æ"),
            None,
            Some("t"),
            Some("t"),
            None,
        ];
        let d = emission(&l, &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let g = greedy(&em, &voc);
        assert_eq!(phonemes(&g), ph("K AE T"));
        assert_eq!((g.phones[0].start_frame, g.phones[0].end_frame), (1, 3));
        assert!((g.phones[0].posterior - 0.9).abs() < 1e-4);
        let r = recognise(&em, &voc);
        assert_eq!(phonemes(&r), ph("K AE T"));
        assert!((r.path_logprob - 0.9f32.ln() * 9.0).abs() < 1e-3);
    }

    #[test]
    fn viterbi_without_prior_equals_greedy() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        // Pseudo-random emission.
        let v = l.len();
        let mut seed = 7u32;
        let d: Vec<f32> = (0..60 * v)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                -(seed as f32 / u32::MAX as f32) * 8.0
            })
            .collect();
        let em = Emission::new(&d, 60, v);
        let cfg = RecogniseConfig {
            prior_weight: 0.0,
            phone_bonus: 0.0,
            bigram: PhoneBigram::uniform(),
        };
        let r = recognise_with(&em, &voc, &cfg);
        let g = greedy(&em, &voc);
        assert_eq!(r.phones, g.phones);
        assert!((r.path_logprob - g.path_logprob).abs() < 1e-3);
    }

    #[test]
    fn doubled_phone_needs_a_blank() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        let seq = [Some("s"), None, Some("s"), Some("s")];
        let d = emission(&l, &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        assert_eq!(phonemes(&recognise(&em, &voc)), ph("S S"));
        assert_eq!(phonemes(&greedy(&em, &voc)), ph("S S"));
    }

    #[test]
    fn ah_and_er_tokens_round_trip() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        let seq = [
            Some("ə"),
            None,
            Some("ʌ"),
            None,
            Some("ɚ"),
            None,
            Some("ɜː"),
        ];
        let d = emission(&l, &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let r = recognise(&em, &voc);
        let ids: Vec<usize> = r.phones.iter().map(|p| voc.target_id(p.token)).collect();
        let want: Vec<usize> = ["ə", "ʌ", "ɚ", "ɜː"]
            .iter()
            .map(|t| l.iter().position(|x| x == t).unwrap())
            .collect();
        assert_eq!(ids, want);
    }

    #[test]
    fn prior_breaks_an_acoustic_tie() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        let v = l.len();
        // Frame 0: s; frame 1: t and ŋ equally likely. After S, T is far more
        // likely than NG in English words.
        let mut d = emission(&l, &[Some("s"), Some("t")]);
        let ng = l.iter().position(|x| x == "ŋ").unwrap();
        let t = l.iter().position(|x| x == "t").unwrap();
        d[v + ng] = d[v + t];
        let em = Emission::new(&d, 2, v);
        let bigram = PhoneBigram::from_cmudict_text("st S T AA1 P\nest EH1 S T\nsing S IH1 NG\n");
        assert!(
            bigram.logp(Some(Phoneme::S), Phoneme::T) > bigram.logp(Some(Phoneme::S), Phoneme::Ng)
        );
        let cfg = RecogniseConfig {
            prior_weight: 1.0,
            phone_bonus: 0.0,
            bigram,
        };
        assert_eq!(phonemes(&recognise_with(&em, &voc, &cfg)), ph("S T"));
    }

    #[test]
    fn bigram_rows_are_distributions() {
        let b = PhoneBigram::from_cmudict_text("cat K AE1 T\ndog D AO1 G\n");
        for (r, row) in b.logp.iter().enumerate() {
            let s: f32 = row.iter().map(|x| x.exp()).sum();
            assert!((s - 1.0).abs() < 1e-4, "row {r}: {s}");
        }
        assert!(b.logp(None, Phoneme::K) > b.logp(None, Phoneme::T));
        assert!(b.logp(Some(Phoneme::K), Phoneme::Ae) > b.logp(Some(Phoneme::K), Phoneme::T));
    }

    #[test]
    fn embedded_bigram_is_a_distribution() {
        let b = PhoneBigram::cmudict();
        for (r, row) in b.logp.iter().enumerate() {
            let s: f32 = row.iter().map(|x| x.exp()).sum();
            assert!((s - 1.0).abs() < 0.02, "row {r}: {s}");
        }
    }

    fn align(
        l: &[String],
        voc: &PhoneVocab,
        words: &[&str],
        seq: &[Option<&str>],
    ) -> (Vec<f32>, AlignedUtterance) {
        let d = emission(l, seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let w: Vec<Vec<Vec<PhoneToken>>> = words
            .iter()
            .map(|w| vec![parse_phones(w).unwrap()])
            .collect();
        let a = align_utterance(&em, voc, &w).unwrap();
        (d, a)
    }

    #[test]
    fn matched_word_has_lr_near_zero_and_no_insertions() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        let seq = [
            None,
            Some("k"),
            None,
            Some("æ"),
            Some("æ"),
            None,
            Some("t"),
            None,
            None,
            Some("d"),
            Some("ɑː"),
            Some("ɡ"),
            None,
        ];
        let (d, a) = align(&l, &voc, &["K AE1 T", "D AA1 G"], &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let free = recognise(&em, &voc);
        let ev = forced_vs_free(&a, &free, &em, &voc);
        assert_eq!(ev.len(), 2);
        for e in &ev {
            assert!(e.lr_per_frame.abs() < 1e-3, "{e:?}");
            assert!(e.insertions.is_empty());
        }
        assert_eq!(
            ev[0]
                .free_phones
                .iter()
                .map(|p| p.phoneme)
                .collect::<Vec<_>>(),
            ph("K AE T")
        );
        assert_eq!(
            ev[1]
                .free_phones
                .iter()
                .map(|p| p.phoneme)
                .collect::<Vec<_>>(),
            ph("D AA G")
        );
        assert_eq!(ev[0].start_frame, 0);
        assert_eq!(ev[1].end_frame, seq.len());
        assert_eq!(ev[0].end_frame, ev[1].start_frame);
    }

    #[test]
    fn epenthetic_vowel_after_final_consonant_is_an_insertion() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        // "KATE" said as k eɪ t ə.
        let seq = [
            None,
            Some("k"),
            Some("eɪ"),
            Some("eɪ"),
            Some("t"),
            None,
            Some("ə"),
            Some("ə"),
            Some("ə"),
            None,
        ];
        let (d, a) = align(&l, &voc, &["K EY1 T"], &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let free = recognise(&em, &voc);
        let ev = forced_vs_free(&a, &free, &em, &voc);
        assert_eq!(ev[0].insertions.len(), 1, "{ev:?}");
        let ins = ev[0].insertions[0];
        assert_eq!(ins.after_phone_index, Some(2));
        assert_eq!(ins.token.phoneme, Phoneme::Ah);
        assert_eq!((ins.start_frame, ins.end_frame), (6, 9));
        assert!(ev[0].lr_per_frame < -1.0);
    }

    #[test]
    fn a_different_word_gives_a_low_lr() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        // Expected "CAT", said "DOG".
        let seq = [None, Some("d"), Some("ɑː"), Some("ɑː"), Some("ɡ"), None];
        let (d, a) = align(&l, &voc, &["K AE1 T"], &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let free = recognise(&em, &voc);
        let ev = forced_vs_free(&a, &free, &em, &voc);
        assert!(ev[0].lr_per_frame < -3.0, "{ev:?}");
        assert!(
            ev[0].insertions.is_empty(),
            "substitutions are not insertions: {ev:?}"
        );
    }

    #[test]
    fn linking_r_after_er_is_not_an_insertion() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        // "AFTER" said as æ f t ɚ ɹ (linking R before a vowel).
        let seq = [
            None,
            Some("æ"),
            Some("f"),
            Some("t"),
            Some("ɚ"),
            Some("ɚ"),
            Some("ɹ"),
            Some("ɹ"),
            None,
        ];
        let (d, a) = align(&l, &voc, &["AE1 F T ER0"], &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let free = recognise(&em, &voc);
        assert_eq!(phonemes(&free), ph("AE F T ER R"));
        let ev = forced_vs_free(&a, &free, &em, &voc);
        assert!(ev[0].insertions.is_empty(), "{ev:?}");
    }

    #[test]
    fn er_before_r_is_not_an_insertion() {
        let l = labels();
        let voc = PhoneVocab::new(0, &l).unwrap();
        // "SUFFERING" S AH1 F R IH0 NG said as s ʌ f ɚ ɹ ɪ ŋ.
        let seq = [
            Some("s"),
            Some("ʌ"),
            Some("f"),
            Some("ɚ"),
            Some("ɚ"),
            Some("ɹ"),
            Some("ɪ"),
            Some("ŋ"),
        ];
        let (d, a) = align(&l, &voc, &["S AH1 F R IH0 NG"], &seq);
        let em = Emission::new(&d, seq.len(), l.len());
        let free = recognise(&em, &voc);
        assert_eq!(phonemes(&free), ph("S AH F ER R IH NG"));
        assert!(
            forced_vs_free(&a, &free, &em, &voc)[0]
                .insertions
                .is_empty()
        );
    }

    #[test]
    fn edit_insertions_positions() {
        assert_eq!(
            edit_insertions(&ph("K EY T"), &ph("K EY T AH")),
            vec![(3, Some(2))]
        );
        assert_eq!(
            edit_insertions(&ph("B L UW"), &ph("B AH L UW")),
            vec![(1, Some(0))]
        );
        assert_eq!(edit_insertions(&ph("S T"), &ph("AH S T")), vec![(0, None)]);
        assert!(edit_insertions(&ph("K AE T"), &ph("K EH T")).is_empty());
        assert_eq!(edit_distance(&ph("K AE T"), &ph("K EH T AH")), 2);
    }
}
