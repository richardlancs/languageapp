//! Syllables from aligned phones, and their acoustic measurements (P2-ML-1).
//!
//! # Syllabification
//! Every vowel is a nucleus; its lexicon stress digit is the syllable's stress
//! (a vowel without a digit counts as unstressed). Consonants before a word's
//! first vowel are its onset and those after the last vowel its coda. Between
//! two vowels of one word, one consonant goes to the next syllable's onset; of
//! two or more, the first closes the previous syllable and the rest open the
//! next (maximal onset without a phonotactic check, which is enough for
//! timing). A word with no vowel (a syllabic consonant only) has no syllable.
//!
//! # Timing
//! CTC spans are peaky: a phone owns a few frames and the blank frames between
//! phones belong to nobody. So a syllable runs from its first phone's start to
//! the next syllable's first phone (or its own last phone's end at the end of a
//! word), and the vocalic interval of a nucleus runs from the vowel's start to
//! the next phone's start, capped at [`MAX_NUCLEUS_FRAMES`] and cut at the
//! first 40 ms of silence or voicelessness after the vowel's own span (so a
//! pause after the word is not counted as vowel).

use clearspeak_domain::{Phoneme, Stress};

use crate::FRAME_MS;
use crate::gop::AlignedPhone;
use crate::pitch::{HOP_MS, PitchTrack, semitones};

/// Longest vocalic interval measured, in 20 ms acoustic frames (400 ms).
pub const MAX_NUCLEUS_FRAMES: usize = 20;

/// One syllable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Syllable {
    /// Word index.
    pub word: usize,
    /// Index within the word, from 0.
    pub index: u8,
    /// Lexicon stress of the nucleus.
    pub stress: Stress,
    /// The nucleus vowel.
    pub vowel: Phoneme,
    /// Index of the nucleus in the aligned phones.
    pub nucleus: usize,
    /// First phone (index into the aligned phones).
    pub first_phone: usize,
    /// One past the last phone.
    pub end_phone: usize,
    /// Start, 20 ms frames.
    pub start_frame: usize,
    /// End (exclusive), 20 ms frames.
    pub end_frame: usize,
    /// Vocalic interval start, 20 ms frames.
    pub nucleus_start: usize,
    /// Vocalic interval end (exclusive), 20 ms frames.
    pub nucleus_end: usize,
    /// True for the last syllable before a pause of 200 ms or more, or at the end.
    pub before_pause: bool,
}

impl Syllable {
    /// Start in milliseconds.
    pub fn start_ms(&self) -> u32 {
        self.start_frame as u32 * FRAME_MS
    }
    /// End in milliseconds.
    pub fn end_ms(&self) -> u32 {
        self.end_frame as u32 * FRAME_MS
    }
    /// Vocalic interval in milliseconds.
    pub fn nucleus_ms(&self) -> u32 {
        (self.nucleus_end - self.nucleus_start) as u32 * FRAME_MS
    }
}

/// Split aligned phones into syllables. `track` (if given) refines the end of
/// each vocalic interval at silence or voicelessness; `frames` is the number of
/// acoustic frames in the utterance.
pub fn syllabify(
    phones: &[AlignedPhone],
    track: Option<&PitchTrack>,
    frames: usize,
) -> Vec<Syllable> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < phones.len() {
        let w = phones[i].word;
        let mut j = i;
        while j < phones.len() && phones[j].word == w {
            j += 1;
        }
        let vowels: Vec<usize> = (i..j)
            .filter(|&k| phones[k].token.phoneme.is_vowel())
            .collect();
        let mut first = i;
        for (n, &v) in vowels.iter().enumerate() {
            let end = match vowels.get(n + 1) {
                None => j,
                Some(&next) => {
                    let cons = next - v - 1;
                    if cons <= 1 { v + 1 } else { v + 2 }
                }
            };
            let p = &phones[v];
            out.push(Syllable {
                word: w,
                index: n as u8,
                stress: p.token.stress.unwrap_or(Stress::Unstressed),
                vowel: p.token.phoneme,
                nucleus: v,
                first_phone: first,
                end_phone: end,
                start_frame: phones[first].start_frame,
                end_frame: 0,
                nucleus_start: p.start_frame,
                nucleus_end: 0,
                before_pause: false,
            });
            first = end;
        }
        i = j;
    }
    for k in 0..out.len() {
        let next_start = out.get(k + 1).map(|s| s.start_frame);
        let s = &mut out[k];
        let last = phones[s.end_phone - 1].end_frame;
        s.end_frame = match next_start {
            Some(n) if out_word_eq(phones, s.end_phone) => n.max(last),
            _ => last,
        };
        let v = &phones[s.nucleus];
        let next_phone_start = phones
            .get(s.nucleus + 1)
            .map_or(frames.max(v.end_frame), |p| p.start_frame);
        let mut end = next_phone_start
            .min(v.start_frame + MAX_NUCLEUS_FRAMES)
            .max(v.end_frame);
        if let Some(t) = track {
            end = cut_at_silence(t, v.end_frame, end);
        }
        s.nucleus_end = end.max(v.end_frame);
        let gap = next_start.map_or(usize::MAX, |n| n.saturating_sub(last));
        s.before_pause = gap >= 10;
    }
    out
}

/// True if the phone at `idx` exists and belongs to the same word as `idx - 1`.
fn out_word_eq(phones: &[AlignedPhone], idx: usize) -> bool {
    idx < phones.len() && phones[idx].word == phones[idx - 1].word
}

/// First 20 ms frame at or after `from` (and before `to`) where two pitch
/// frames in a row are unvoiced and quiet; else `to`.
fn cut_at_silence(t: &PitchTrack, from: usize, to: usize) -> usize {
    let per = (FRAME_MS / HOP_MS) as usize;
    let loud = t.energy_db.iter().copied().fold(-100.0f32, f32::max);
    let quiet = |k: usize| k >= t.len() || (t.f0_hz[k].is_none() && t.energy_db[k] < loud - 25.0);
    for f in from..to {
        let k = f * per;
        if quiet(k) && quiet(k + 1) {
            return f;
        }
    }
    to
}

/// Acoustic measurements of one syllable.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SyllableAcoustics {
    /// Vocalic interval, ms.
    pub nucleus_ms: f32,
    /// Whole syllable, ms.
    pub syllable_ms: f32,
    /// Mean energy over the vocalic interval, dB.
    pub energy_mean_db: f32,
    /// Peak energy over the vocalic interval, dB.
    pub energy_max_db: f32,
    /// Mean F0 over the voiced frames of the vocalic interval, semitones re the utterance median.
    pub f0_mean_st: Option<f32>,
    /// Peak F0, semitones re the utterance median.
    pub f0_max_st: Option<f32>,
    /// F0 range (max - min), semitones.
    pub f0_range_st: Option<f32>,
    /// Share of the vocalic interval's pitch frames that are voiced.
    pub voiced_frac: f32,
}

/// Measure every syllable on `track`.
pub fn measure(syllables: &[Syllable], track: &PitchTrack) -> Vec<SyllableAcoustics> {
    let per = (FRAME_MS / HOP_MS) as usize;
    let median = track.median_f0().unwrap_or(150.0);
    syllables
        .iter()
        .map(|s| {
            let a = (s.nucleus_start * per).min(track.len());
            let b = (s.nucleus_end * per).min(track.len()).max(a);
            let e = &track.energy_db[a..b];
            let f: Vec<f32> = track.f0_hz[a..b]
                .iter()
                .flatten()
                .map(|&hz| semitones(hz, median))
                .collect();
            let (emean, emax) = if e.is_empty() {
                (-100.0, -100.0)
            } else {
                (
                    e.iter().sum::<f32>() / e.len() as f32,
                    e.iter().copied().fold(-100.0f32, f32::max),
                )
            };
            let (fmean, fmax, frange) = if f.is_empty() {
                (None, None, None)
            } else {
                let mx = f.iter().copied().fold(f32::MIN, f32::max);
                let mn = f.iter().copied().fold(f32::MAX, f32::min);
                (
                    Some(f.iter().sum::<f32>() / f.len() as f32),
                    Some(mx),
                    Some(mx - mn),
                )
            };
            SyllableAcoustics {
                nucleus_ms: s.nucleus_ms() as f32,
                syllable_ms: (s.end_frame.saturating_sub(s.start_frame)) as f32 * FRAME_MS as f32,
                energy_mean_db: emean,
                energy_max_db: emax,
                f0_mean_st: fmean,
                f0_max_st: fmax,
                f0_range_st: frange,
                voiced_frac: if b > a {
                    f.len() as f32 / (b - a) as f32
                } else {
                    0.0
                },
            }
        })
        .collect()
}

/// Normalised pairwise variability index (Grabe & Low 2002) of interval
/// durations: `100 / (m - 1) * sum |d_k - d_k+1| / ((d_k + d_k+1) / 2)`.
/// `None` for fewer than two intervals.
pub fn npvi(durations: &[f32]) -> Option<f32> {
    if durations.len() < 2 {
        return None;
    }
    let s: f32 = durations
        .windows(2)
        .map(|w| {
            let m = (w[0] + w[1]) / 2.0;
            if m > 0.0 {
                (w[0] - w[1]).abs() / m
            } else {
                0.0
            }
        })
        .sum();
    Some(100.0 * s / (durations.len() - 1) as f32)
}

/// nPVI over groups (inter-pause stretches): the pair terms of every group,
/// pooled. `None` if no group has two intervals.
pub fn npvi_grouped(groups: &[Vec<f32>]) -> Option<f32> {
    let mut sum = 0.0;
    let mut pairs = 0usize;
    for g in groups {
        if let Some(v) = npvi(g) {
            sum += v * (g.len() - 1) as f32;
            pairs += g.len() - 1;
        }
    }
    (pairs > 0).then(|| sum / pairs as f32)
}

/// Map `reference` onto the frames of `learner` with dynamic time warping on
/// per-frame features (energy re the loudest frame, voicing), within a
/// Sakoe-Chiba band of 25% of the longer track. Returns, for every learner
/// frame, the reference F0 at the matched frame. Both tracks are trimmed to
/// their speech (frames within 30 dB of the loudest); learner frames outside
/// the speech region get `None`.
pub fn warp_reference(learner: &PitchTrack, reference: &PitchTrack) -> Vec<Option<f32>> {
    let mut out = vec![None; learner.len()];
    let (Some((la, lb)), Some((ra, rb))) = (speech_region(learner), speech_region(reference))
    else {
        return out;
    };
    let feat = |t: &PitchTrack, a: usize, b: usize| -> Vec<[f32; 2]> {
        let loud = t.energy_db.iter().copied().fold(-100.0f32, f32::max);
        (a..b)
            .map(|k| {
                [
                    ((t.energy_db[k] - loud).max(-40.0) / 10.0),
                    if t.f0_hz[k].is_some() { 1.0 } else { 0.0 },
                ]
            })
            .collect()
    };
    let x = feat(learner, la, lb);
    let y = feat(reference, ra, rb);
    let (n, m) = (x.len(), y.len());
    let band = (n.max(m) / 4).max(n.abs_diff(m) + 2);
    let inf = f32::INFINITY;
    let mut cost = vec![inf; n * m];
    let dist = |i: usize, j: usize| {
        let a = x[i];
        let b = y[j];
        // The last term (distance from the linear path) breaks ties in flat
        // stretches toward an even stretch.
        (a[0] - b[0]).abs()
            + 1.5 * (a[1] - b[1]).abs()
            + 2.0 * (i as f32 / n as f32 - j as f32 / m as f32).abs()
    };
    for i in 0..n {
        let centre = i * m / n.max(1);
        let lo = centre.saturating_sub(band);
        let hi = (centre + band + 1).min(m);
        for j in lo..hi {
            let prev = if i == 0 && j == 0 {
                0.0
            } else {
                let a = if i > 0 { cost[(i - 1) * m + j] } else { inf };
                let b = if j > 0 { cost[i * m + j - 1] } else { inf };
                let c = if i > 0 && j > 0 {
                    cost[(i - 1) * m + j - 1]
                } else {
                    inf
                };
                a.min(b).min(c)
            };
            cost[i * m + j] = prev + dist(i, j);
        }
    }
    if !cost[n * m - 1].is_finite() {
        // Fall back to a linear map.
        for i in 0..n {
            out[la + i] = reference.f0_hz[ra + i * m / n];
        }
        return out;
    }
    // Backtrack; each learner frame takes the first matched reference frame.
    let (mut i, mut j) = (n - 1, m - 1);
    loop {
        out[la + i] = reference.f0_hz[ra + j];
        if i == 0 && j == 0 {
            break;
        }
        let a = if i > 0 { cost[(i - 1) * m + j] } else { inf };
        let b = if j > 0 { cost[i * m + j - 1] } else { inf };
        let c = if i > 0 && j > 0 {
            cost[(i - 1) * m + j - 1]
        } else {
            inf
        };
        if c <= a && c <= b {
            i -= 1;
            j -= 1;
        } else if a <= b {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    out
}

fn speech_region(t: &PitchTrack) -> Option<(usize, usize)> {
    let loud = t.energy_db.iter().copied().fold(-100.0f32, f32::max);
    let on = |k: &usize| t.energy_db[*k] > loud - 30.0;
    let a = (0..t.len()).find(on)?;
    let b = (0..t.len()).rev().find(on)? + 1;
    Some((a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::PhoneToken;
    use clearspeak_mdd::PhoneFeatures;

    fn ph(p: &str, word: usize, s: usize, e: usize) -> AlignedPhone {
        let token: PhoneToken = p.parse().unwrap();
        AlignedPhone {
            token,
            word,
            start_frame: s,
            end_frame: e,
            features: PhoneFeatures {
                expected: token.phoneme,
                prev: None,
                next: None,
                gop: 0.0,
                mean_log_posteriors: [0.0; 39],
                duration_ms: 0,
                frames: 0,
                index_in_word: 0,
                word_len: 0,
                stress: None,
            },
        }
    }

    #[test]
    fn syllabifies_with_onsets_and_codas() {
        // "about" AH0 B AW1 T; "extra" EH1 K S T R AH0
        let phones = vec![
            ph("AH0", 0, 2, 4),
            ph("B", 0, 6, 7),
            ph("AW1", 0, 8, 12),
            ph("T", 0, 14, 15),
            ph("EH1", 1, 30, 33),
            ph("K", 1, 35, 36),
            ph("S", 1, 37, 38),
            ph("T", 1, 39, 40),
            ph("R", 1, 41, 42),
            ph("AH0", 1, 43, 44),
        ];
        let s = syllabify(&phones, None, 60);
        assert_eq!(s.len(), 4);
        assert_eq!((s[0].first_phone, s[0].end_phone), (0, 1));
        assert_eq!((s[1].first_phone, s[1].end_phone), (1, 4));
        assert_eq!(s[1].stress, Stress::Primary);
        assert_eq!((s[2].first_phone, s[2].end_phone), (4, 6)); // EH K | S T R AH
        assert_eq!((s[3].first_phone, s[3].end_phone), (6, 10));
        assert_eq!(s[0].start_frame, 2);
        assert_eq!(s[0].end_frame, 6);
        assert_eq!(s[1].end_frame, 15);
        assert!(s[1].before_pause);
        assert!(!s[0].before_pause);
        assert!(s[3].before_pause);
        // Nucleus: vowel start to next phone start.
        assert_eq!((s[0].nucleus_start, s[0].nucleus_end), (2, 6));
        assert_eq!((s[2].nucleus_start, s[2].nucleus_end), (30, 35));
        // Last vowel of the utterance runs to the end, capped.
        assert_eq!(s[3].nucleus_end, 60);
        assert_eq!(s[1].index, 1);
        assert_eq!(s[3].word, 1);
    }

    #[test]
    fn npvi_values() {
        assert_eq!(npvi(&[100.0]), None);
        assert!(npvi(&[100.0, 100.0, 100.0]).unwrap().abs() < 1e-6);
        // |100-50| / 75 = 0.667 -> 66.7
        assert!((npvi(&[100.0, 50.0]).unwrap() - 66.666).abs() < 0.01);
        let g = npvi_grouped(&[vec![100.0, 50.0], vec![80.0], vec![60.0, 60.0]]).unwrap();
        assert!((g - 33.333).abs() < 0.01);
    }

    #[test]
    fn measures_energy_and_f0() {
        let phones = vec![ph("AH0", 0, 0, 2), ph("B", 0, 3, 4), ph("AW1", 0, 5, 9)];
        let s = syllabify(&phones, None, 10);
        let n = 20;
        let track = PitchTrack {
            f0_hz: (0..n)
                .map(|k| Some(if k >= 10 { 200.0 } else { 100.0 }))
                .collect(),
            energy_db: (0..n)
                .map(|k| if k >= 10 { -10.0 } else { -20.0 })
                .collect(),
        };
        let a = measure(&s, &track);
        assert_eq!(a.len(), 2);
        assert!(a[1].energy_mean_db > a[0].energy_mean_db);
        assert!(a[1].f0_mean_st.unwrap() > a[0].f0_mean_st.unwrap() + 11.0);
        assert_eq!(a[1].voiced_frac, 1.0);
    }

    #[test]
    fn warp_maps_a_stretched_reference() {
        // Reference: 20 silent, 40 voiced at 100->200 Hz, 20 silent.
        // Learner: 10 silent, 80 voiced (slower), 10 silent.
        let mk = |pre: usize, len: usize, post: usize| {
            let mut f0 = vec![None; pre];
            let mut e = vec![-60.0; pre];
            for k in 0..len {
                f0.push(Some(100.0 + 100.0 * k as f32 / len as f32));
                e.push(-10.0);
            }
            f0.extend(vec![None; post]);
            e.extend(vec![-60.0; post]);
            PitchTrack {
                f0_hz: f0,
                energy_db: e,
            }
        };
        let r = mk(20, 40, 20);
        let l = mk(10, 80, 10);
        let w = warp_reference(&l, &r);
        assert_eq!(w.len(), l.len());
        assert!(w[0].is_none());
        let mid = w[50].unwrap();
        assert!((mid - 150.0).abs() < 15.0, "{mid}");
    }
}
