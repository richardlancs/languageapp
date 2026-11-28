//! Local variant re-alignment and segment features for the MDD classifier
//! (`clearspeak_mdd::SegmentFeatures`), matching `ml/mdd/segment.py`.
//!
//! For expected phone `i`, the window is the frames from just after phone
//! `i-2`'s span (0 if `i < 2`) up to the start of phone `i+2`'s span (the end
//! of the utterance if there is none). Inside it the sequence
//! `[prev, X, next]` (neighbours only where they exist) is CTC-aligned for the
//! expected token, for every token of every other phone, and with `X` removed.

use clearspeak_domain::{PhoneToken, Phoneme};
use clearspeak_mdd::{SegmentFeatures, VARIANT_DELTA_CLIP};

use crate::align::{Emission, ctc_align, min_frames};
use crate::gop::phone_index;
use crate::tokens::PhoneVocab;

/// `np.clip(v, -100, 100)`: NaN stays NaN.
fn clip(v: f32) -> f32 {
    if v.is_nan() {
        v
    } else {
        v.clamp(-VARIANT_DELTA_CLIP, VARIANT_DELTA_CLIP)
    }
}

/// Viterbi path score of `targets` over `em`, or `-inf` if it does not fit.
fn path_score(em: &Emission<'_>, targets: &[usize], blank: usize) -> f32 {
    if targets.is_empty() {
        return (0..em.frames).map(|t| em.row(t)[blank]).sum();
    }
    if em.frames < min_frames(targets) {
        return f32::NEG_INFINITY;
    }
    ctc_align(em, targets, blank).map_or(f32::NEG_INFINITY, |a| a.score)
}

/// Segment features for every expected phone. `spans` are the CTC spans from
/// the full-utterance alignment (`start..end`, end exclusive).
pub fn segment_features(
    em: &Emission<'_>,
    vocab: &PhoneVocab,
    tokens: &[PhoneToken],
    spans: &[(usize, usize)],
) -> Vec<SegmentFeatures> {
    let n = tokens.len();
    let ids: Vec<usize> = tokens.iter().map(|&t| vocab.target_id(t)).collect();
    let blank = vocab.blank;
    (0..n)
        .map(|i| {
            let w0 = if i >= 2 { spans[i - 2].1 } else { 0 };
            let w1 = if i + 2 < n { spans[i + 2].0 } else { em.frames };
            let win = Emission::new(&em.data[w0 * em.vocab..w1 * em.vocab], w1 - w0, em.vocab);
            let mut seq: Vec<usize> = Vec::with_capacity(3);
            let with = |x: Option<usize>, seq: &mut Vec<usize>| {
                seq.clear();
                if i >= 1 {
                    seq.push(ids[i - 1]);
                }
                if let Some(x) = x {
                    seq.push(x);
                }
                if i + 1 < n {
                    seq.push(ids[i + 1]);
                }
            };
            with(Some(ids[i]), &mut seq);
            let canon = path_score(&win, &seq, blank);
            with(None, &mut seq);
            let deletion_delta = path_score(&win, &seq, blank) - canon;
            let e = phone_index(tokens[i].phoneme);
            // Phones in `Phoneme::ALL` order, tokens in `posterior_ids` order; a
            // later candidate must be strictly better (as segment.py's loop).
            let (mut sub_delta, mut sub_best) = (f32::NEG_INFINITY, None);
            for (j, p) in Phoneme::ALL.iter().enumerate() {
                if j == e {
                    continue;
                }
                for &tok in vocab.posterior_ids(j) {
                    with(Some(tok), &mut seq);
                    let d = path_score(&win, &seq, blank) - canon;
                    if d > sub_delta {
                        sub_delta = d;
                        sub_best = Some(*p);
                    }
                }
            }
            let (s, t) = spans[i];
            let blank_mean = if t > s {
                (s..t).map(|f| em.row(f)[blank]).sum::<f32>() / (t - s) as f32
            } else {
                0.0
            };
            let exp_ids = vocab.posterior_ids(e);
            let window_expected_peak = (w0..w1)
                .map(|f| crate::gop::logsumexp(em.row(f), exp_ids))
                .fold(f32::NEG_INFINITY, f32::max);
            SegmentFeatures {
                deletion_delta: clip(deletion_delta),
                sub_delta: clip(sub_delta),
                sub_best,
                blank_mean,
                window_expected_peak,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gop::align_utterance;
    use crate::lexicon::parse_phones;

    fn labels() -> Vec<String> {
        let mut l = vec!["<pad>".to_owned()];
        for p in Phoneme::ALL {
            for t in crate::tokens::posterior_tokens(p) {
                l.push(t.to_owned());
            }
        }
        l
    }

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

    #[test]
    fn substituted_vowel_is_found_and_canonical_has_no_better_variant() {
        let labels = labels();
        let voc = PhoneVocab::new(0, &labels).unwrap();
        let words = vec![vec![parse_phones("K AE1 T").unwrap()]];
        // Spoken as k ɛ t.
        let seq = [None, Some("k"), None, Some("ɛ"), None, Some("t"), None];
        let d = emission(&labels, &seq);
        let em = Emission::new(&d, seq.len(), labels.len());
        let u = align_utterance(&em, &voc, &words).unwrap();
        let toks: Vec<_> = u.phones.iter().map(|p| p.token).collect();
        let spans: Vec<_> = u
            .phones
            .iter()
            .map(|p| (p.start_frame, p.end_frame))
            .collect();
        let s = segment_features(&em, &voc, &toks, &spans);
        assert_eq!(s[1].sub_best, Some(Phoneme::Eh));
        assert!(s[1].sub_delta > 1.0, "{:?}", s[1]);
        // The correctly spoken consonants: no variant beats them.
        assert!(s[0].sub_delta < 0.0 && s[2].sub_delta < 0.0);
        assert!(s[0].deletion_delta < 0.0);
    }
}
