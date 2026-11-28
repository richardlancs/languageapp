//! Variant selection, alignment of a whole utterance and per-phone GOP features.
//!
//! The feature definitions are the ones documented on
//! `clearspeak_mdd::PhoneFeatures`, which pin them to `ml/bakeoff/gop_eval.py`.

use clearspeak_domain::{PhoneToken, Phoneme};
use clearspeak_mdd::PhoneFeatures;

use crate::align::{Alignment, Emission, ctc_align};
use crate::tokens::PhoneVocab;
use crate::{FRAME_MS, SpeechError};

/// One expected phone after alignment.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignedPhone {
    /// The expected phone (with stress).
    pub token: PhoneToken,
    /// Index of the word it belongs to.
    pub word: usize,
    /// First frame (inclusive).
    pub start_frame: usize,
    /// Last frame (exclusive).
    pub end_frame: usize,
    /// Classifier features.
    pub features: PhoneFeatures,
}

impl AlignedPhone {
    /// Start time in milliseconds.
    pub fn start_ms(&self) -> u32 {
        self.start_frame as u32 * FRAME_MS
    }

    /// End time in milliseconds.
    pub fn end_ms(&self) -> u32 {
        self.end_frame as u32 * FRAME_MS
    }
}

/// The aligned utterance.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignedUtterance {
    /// For each word, the index of the pronunciation variant that was used.
    pub chosen: Vec<usize>,
    /// Every expected phone in order.
    pub phones: Vec<AlignedPhone>,
    /// Viterbi log-probability of the chosen sequence.
    pub score: f32,
}

fn concat(words: &[Vec<Vec<PhoneToken>>], choice: &[usize]) -> Vec<PhoneToken> {
    words
        .iter()
        .zip(choice)
        .flat_map(|(w, &c)| w[c].iter().copied())
        .collect()
}

fn try_align(
    em: &Emission<'_>,
    vocab: &PhoneVocab,
    words: &[Vec<Vec<PhoneToken>>],
    choice: &[usize],
) -> Result<Alignment, SpeechError> {
    let ids: Vec<usize> = concat(words, choice)
        .into_iter()
        .map(|p| vocab.target_id(p))
        .collect();
    ctc_align(em, &ids, vocab.blank)
}

/// Align an utterance whose words each have one or more pronunciation
/// variants, keeping for every word the variant with the best Viterbi path
/// score. The search is one coordinate-ascent pass: start from the first
/// variant of every word (or the shortest ones if that does not fit), then for
/// each word in turn try its other variants with the rest fixed.
pub fn align_utterance(
    em: &Emission<'_>,
    vocab: &PhoneVocab,
    words: &[Vec<Vec<PhoneToken>>],
) -> Result<AlignedUtterance, SpeechError> {
    if words.is_empty()
        || words
            .iter()
            .any(|w| w.is_empty() || w.iter().any(Vec::is_empty))
    {
        return Err(SpeechError::EmptyText);
    }
    let mut choice: Vec<usize> = vec![0; words.len()];
    let mut best = match try_align(em, vocab, words, &choice) {
        Ok(a) => a,
        Err(SpeechError::TooShort { .. }) => {
            choice = words
                .iter()
                .map(|w| (0..w.len()).min_by_key(|&i| w[i].len()).expect("non-empty"))
                .collect();
            try_align(em, vocab, words, &choice)?
        }
        Err(e) => return Err(e),
    };
    for i in 0..words.len() {
        if words[i].len() < 2 {
            continue;
        }
        let current = choice[i];
        for j in 0..words[i].len() {
            if j == current {
                continue;
            }
            let mut c = choice.clone();
            c[i] = j;
            if let Ok(a) = try_align(em, vocab, words, &c)
                && a.score > best.score
            {
                best = a;
                choice = c;
            }
        }
    }
    let tokens = concat(words, &choice);
    let word_of: Vec<(usize, u8, u8)> = words
        .iter()
        .zip(&choice)
        .enumerate()
        .flat_map(|(wi, (w, &c))| {
            let n = w[c].len();
            (0..n).map(move |k| (wi, k.min(255) as u8, n.min(255) as u8))
        })
        .collect();
    let phones = features(em, vocab, &tokens, &best.spans)
        .into_iter()
        .zip(word_of)
        .zip(best.spans.iter())
        .zip(tokens.iter())
        .map(|(((mut f, (wi, k, n)), &(s, e)), &token)| {
            f.index_in_word = k;
            f.word_len = n;
            AlignedPhone {
                token,
                word: wi,
                start_frame: s,
                end_frame: e,
                features: f,
            }
        })
        .collect();
    Ok(AlignedUtterance {
        chosen: choice,
        phones,
        score: best.score,
    })
}

/// GOP value used when a phone has no frames (cannot happen with a valid CTC
/// alignment; kept so the output is always finite).
pub const NO_FRAMES_GOP: f32 = -30.0;

/// Compute [`PhoneFeatures`] for each expected phone from its aligned span.
/// `index_in_word` and `word_len` are left as 0 and 1; [`align_utterance`] fills them.
pub fn features(
    em: &Emission<'_>,
    vocab: &PhoneVocab,
    tokens: &[PhoneToken],
    spans: &[(usize, usize)],
) -> Vec<PhoneFeatures> {
    let best: Vec<f32> = (0..em.frames)
        .map(|t| em.row(t).iter().copied().fold(f32::NEG_INFINITY, f32::max))
        .collect();
    tokens
        .iter()
        .zip(spans)
        .enumerate()
        .map(|(i, (&tok, &(s, e)))| {
            let n = e.saturating_sub(s);
            let id = vocab.target_id(tok);
            let mut mlp = [0f32; 39];
            let gop = if n == 0 {
                mlp = [f32::NEG_INFINITY; 39];
                NO_FRAMES_GOP
            } else {
                let mut g = 0f32;
                for (t, b) in best.iter().enumerate().take(e).skip(s) {
                    g += em.row(t)[id] - b;
                }
                for (j, slot) in mlp.iter_mut().enumerate() {
                    let ids = vocab.posterior_ids(j);
                    let mut acc = 0f32;
                    for t in s..e {
                        acc += logsumexp(em.row(t), ids);
                    }
                    *slot = acc / n as f32;
                }
                g / n as f32
            };
            PhoneFeatures {
                expected: tok.phoneme,
                prev: i.checked_sub(1).map(|j| tokens[j].phoneme),
                next: tokens.get(i + 1).map(|p| p.phoneme),
                gop,
                mean_log_posteriors: mlp,
                duration_ms: n as u32 * FRAME_MS,
                frames: n as u32,
                index_in_word: 0,
                word_len: 1,
                stress: if tok.phoneme.is_vowel() {
                    tok.stress.map(|s| s.digit())
                } else {
                    None
                },
            }
        })
        .collect()
}

pub(crate) fn logsumexp(row: &[f32], ids: &[usize]) -> f32 {
    if let [one] = ids {
        return row[*one];
    }
    let m = ids
        .iter()
        .map(|&i| row[i])
        .fold(f32::NEG_INFINITY, f32::max);
    if m == f32::NEG_INFINITY {
        return m;
    }
    m + ids.iter().map(|&i| (row[i] - m).exp()).sum::<f32>().ln()
}

/// Index of `p` in `Phoneme::ALL`.
pub fn phone_index(p: Phoneme) -> usize {
    Phoneme::ALL
        .iter()
        .position(|q| *q == p)
        .expect("every phoneme is in ALL")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexicon::parse_phones;

    /// A tiny vocabulary: blank, the expected tokens for the phones we use, and
    /// every other token the mapping needs (so `PhoneVocab::new` succeeds).
    fn vocab() -> (PhoneVocab, Vec<String>) {
        let mut labels = vec!["<pad>".to_owned()];
        for p in Phoneme::ALL {
            for t in crate::tokens::posterior_tokens(p) {
                labels.push(t.to_owned());
            }
        }
        (PhoneVocab::new(0, &labels).unwrap(), labels)
    }

    /// Emission where frame t puts probability `hi` on token `seq[t]` and
    /// spreads the rest evenly; `None` means blank.
    fn emission(labels: &[String], seq: &[Option<&str>], hi: f32) -> Vec<f32> {
        let v = labels.len();
        let lo = (1.0 - hi) / (v - 1) as f32;
        let mut d = Vec::new();
        for s in seq {
            let target = match s {
                None => 0,
                Some(t) => labels.iter().position(|l| l == t).unwrap(),
            };
            for i in 0..v {
                d.push(if i == target { hi.ln() } else { lo.ln() });
            }
        }
        d
    }

    #[test]
    fn gop_is_zero_when_expected_is_best_and_negative_otherwise() {
        let (voc, labels) = vocab();
        // "K AE1 T" spoken as k æ t, with blanks.
        let seq = [None, Some("k"), Some("æ"), Some("æ"), None, Some("t"), None];
        let d = emission(&labels, &seq, 0.9);
        let em = Emission::new(&d, seq.len(), labels.len());
        let words = vec![vec![parse_phones("K AE1 T").unwrap()]];
        let u = align_utterance(&em, &voc, &words).unwrap();
        let spans: Vec<_> = u
            .phones
            .iter()
            .map(|p| (p.start_frame, p.end_frame))
            .collect();
        assert_eq!(spans, vec![(1, 2), (2, 4), (5, 6)]);
        for p in &u.phones {
            assert!(p.features.gop.abs() < 1e-5, "{:?}", p.features.gop);
        }
        let ae = &u.phones[1].features;
        assert_eq!(ae.frames, 2);
        assert_eq!(ae.duration_ms, 40);
        assert_eq!(ae.stress, Some(1));
        assert_eq!((ae.index_in_word, ae.word_len), (1, 3));
        assert_eq!(ae.prev, Some(Phoneme::K));
        assert_eq!(ae.next, Some(Phoneme::T));
        assert!((ae.mean_log_posteriors[phone_index(Phoneme::Ae)] - 0.9f32.ln()).abs() < 1e-5);
        assert_eq!(u.phones[2].start_ms(), 100);

        // Spoken as k ɛ t: the vowel's GOP drops to log(lo) - log(hi).
        let seq = [None, Some("k"), Some("ɛ"), Some("ɛ"), None, Some("t"), None];
        let d = emission(&labels, &seq, 0.9);
        let em = Emission::new(&d, seq.len(), labels.len());
        let u = align_utterance(&em, &voc, &words).unwrap();
        let lo = 0.1f32 / (labels.len() - 1) as f32;
        let expect = lo.ln() - 0.9f32.ln();
        assert!((u.phones[1].features.gop - expect).abs() < 1e-4);
        assert!(u.phones[0].features.gop.abs() < 1e-5);
    }

    #[test]
    fn ah_posterior_sums_both_tokens() {
        let (voc, labels) = vocab();
        let v = labels.len();
        let mut row = vec![(0.1f32 / (v - 3) as f32).ln(); v];
        let schwa = labels.iter().position(|l| l == "ə").unwrap();
        let strut = labels.iter().position(|l| l == "ʌ").unwrap();
        row[schwa] = 0.45f32.ln();
        row[strut] = 0.45f32.ln();
        let em = Emission::new(&row, 1, v);
        let tok = parse_phones("AH0").unwrap();
        let f = features(&em, &voc, &tok, &[(0, 1)]);
        assert!((f[0].mean_log_posteriors[phone_index(Phoneme::Ah)] - 0.9f32.ln()).abs() < 1e-5);
        assert!(f[0].gop.abs() < 1e-6);
    }

    #[test]
    fn picks_the_variant_that_fits() {
        let (voc, labels) = vocab();
        // "car" spoken non-rhotic: k ɑː ɑː (no ɹ).
        let seq = [None, Some("k"), Some("ɑː"), Some("ɑː"), None];
        let d = emission(&labels, &seq, 0.9);
        let em = Emission::new(&d, seq.len(), labels.len());
        let words = vec![vec![
            parse_phones("K AA1 R").unwrap(),
            parse_phones("K AA1").unwrap(),
        ]];
        let u = align_utterance(&em, &voc, &words).unwrap();
        assert_eq!(u.chosen, vec![1]);
        assert_eq!(u.phones.len(), 2);

        // Spoken rhotic: the US form wins.
        let seq = [None, Some("k"), Some("ɑː"), Some("ɹ"), None];
        let d = emission(&labels, &seq, 0.9);
        let em = Emission::new(&d, seq.len(), labels.len());
        let u = align_utterance(&em, &voc, &words).unwrap();
        assert_eq!(u.chosen, vec![0]);
    }

    #[test]
    fn too_short_is_an_error() {
        let (voc, labels) = vocab();
        let seq = [Some("k")];
        let d = emission(&labels, &seq, 0.9);
        let em = Emission::new(&d, 1, labels.len());
        let words = vec![vec![parse_phones("K AE1 T").unwrap()]];
        assert!(matches!(
            align_utterance(&em, &voc, &words),
            Err(SpeechError::TooShort { .. })
        ));
    }
}
