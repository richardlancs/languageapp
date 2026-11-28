//! CTC forced alignment (Viterbi), matching `torchaudio.functional.forced_align`.
//!
//! The trellis has `2L + 1` states (blank, t1, blank, t2, ..., blank). A state
//! may stay, advance one, or skip the blank between two *different* labels.
//! Ties are broken as torchaudio's CPU kernel breaks them: skip only if strictly
//! best, advance only if strictly best, otherwise stay; at the last frame the
//! final blank wins only if strictly better than the final label. Scores are
//! accumulated in `f32`, like the kernel does for `float` emissions, so the
//! same ties resolve the same way.

use crate::SpeechError;

/// Frame-level `log_softmax` output of the acoustic model, row-major
/// `[frames, vocab]`.
#[derive(Debug, Clone, Copy)]
pub struct Emission<'a> {
    /// `frames * vocab` log-probabilities.
    pub data: &'a [f32],
    /// Number of frames.
    pub frames: usize,
    /// Vocabulary size.
    pub vocab: usize,
}

impl<'a> Emission<'a> {
    /// Wrap a row-major buffer. Panics if the length does not match.
    pub fn new(data: &'a [f32], frames: usize, vocab: usize) -> Self {
        assert_eq!(data.len(), frames * vocab, "emission shape mismatch");
        Self {
            data,
            frames,
            vocab,
        }
    }

    /// The log-probabilities of frame `t`.
    pub fn row(&self, t: usize) -> &'a [f32] {
        &self.data[t * self.vocab..(t + 1) * self.vocab]
    }
}

/// Result of aligning one target sequence.
#[derive(Debug, Clone, PartialEq)]
pub struct Alignment {
    /// For each target, its frames as `start..end` (end exclusive). CTC gives
    /// every target at least one frame, so spans are never empty.
    pub spans: Vec<(usize, usize)>,
    /// Log-probability of the best path.
    pub score: f32,
}

/// Minimum number of frames needed to align `targets` (one per label plus one
/// blank between each pair of equal neighbours).
pub fn min_frames(targets: &[usize]) -> usize {
    targets.len() + targets.windows(2).filter(|w| w[0] == w[1]).count()
}

/// Force-align `targets` (vocabulary ids, none equal to `blank`) to `em`.
pub fn ctc_align(
    em: &Emission<'_>,
    targets: &[usize],
    blank: usize,
) -> Result<Alignment, SpeechError> {
    let t_len = em.frames;
    let needed = min_frames(targets);
    if targets.is_empty() || t_len < needed {
        return Err(SpeechError::TooShort {
            frames: t_len,
            needed,
        });
    }
    let s_len = 2 * targets.len() + 1;
    let lab = |s: usize| {
        if s.is_multiple_of(2) {
            blank
        } else {
            targets[s / 2]
        }
    };
    // Skip from s-2 to s is allowed for a label state whose label differs from
    // the previous label.
    let can_skip = |s: usize| s % 2 == 1 && s >= 3 && targets[s / 2] != targets[s / 2 - 1];
    let neg = f32::NEG_INFINITY;

    let mut prev = vec![neg; s_len];
    let mut cur = vec![neg; s_len];
    // Back-pointers: 0 = stay, 1 = from s-1, 2 = from s-2.
    let mut bp = vec![0u8; t_len * s_len];

    let row0 = em.row(0);
    prev[0] = row0[blank];
    prev[1] = row0[lab(1)];
    for t in 1..t_len {
        let row = em.row(t);
        for s in 0..s_len {
            let x0 = prev[s];
            let x1 = if s >= 1 { prev[s - 1] } else { neg };
            let x2 = if can_skip(s) { prev[s - 2] } else { neg };
            let (best, ptr) = if x2 > x1 && x2 > x0 {
                (x2, 2u8)
            } else if x1 > x0 && x1 > x2 {
                (x1, 1u8)
            } else {
                (x0, 0u8)
            };
            cur[s] = if best == neg { neg } else { best + row[lab(s)] };
            bp[t * s_len + s] = ptr;
        }
        std::mem::swap(&mut prev, &mut cur);
    }

    let mut s = if prev[s_len - 1] > prev[s_len - 2] {
        s_len - 1
    } else {
        s_len - 2
    };
    let score = prev[s];
    if score == neg {
        return Err(SpeechError::TooShort {
            frames: t_len,
            needed,
        });
    }
    let mut spans = vec![(usize::MAX, 0usize); targets.len()];
    for t in (0..t_len).rev() {
        if s % 2 == 1 {
            let k = s / 2;
            let span = &mut spans[k];
            if span.1 == 0 {
                span.1 = t + 1;
            }
            span.0 = t;
        }
        s -= bp[t * s_len + s] as usize;
    }
    debug_assert!(spans.iter().all(|(a, b)| a < b));
    Ok(Alignment { spans, score })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build an emission from per-frame probabilities (rows need not sum to 1).
    fn em(rows: &[&[f32]]) -> (Vec<f32>, usize, usize) {
        let v = rows[0].len();
        let data = rows.iter().flat_map(|r| r.iter().map(|p| p.ln())).collect();
        (data, rows.len(), v)
    }

    #[test]
    fn aligns_two_tokens() {
        // 0 = blank, 1 = A, 2 = B; frames: A A blank B B
        let (d, t, v) = em(&[
            &[0.1, 0.8, 0.1],
            &[0.1, 0.8, 0.1],
            &[0.8, 0.1, 0.1],
            &[0.1, 0.1, 0.8],
            &[0.1, 0.1, 0.8],
        ]);
        let a = ctc_align(&Emission::new(&d, t, v), &[1, 2], 0).unwrap();
        assert_eq!(a.spans, vec![(0, 2), (3, 5)]);
        let expect = 0.8f32.ln() * 5.0;
        assert!((a.score - expect).abs() < 1e-5);
    }

    #[test]
    fn repeated_label_needs_blank_between() {
        // A A with frames A blank A: both As get one frame.
        let (d, t, v) = em(&[&[0.1, 0.9], &[0.9, 0.1], &[0.1, 0.9]]);
        let a = ctc_align(&Emission::new(&d, t, v), &[1, 1], 0).unwrap();
        assert_eq!(a.spans, vec![(0, 1), (2, 3)]);
        // Two frames are not enough for A A.
        let (d, t, v) = em(&[&[0.1, 0.9], &[0.1, 0.9]]);
        assert!(matches!(
            ctc_align(&Emission::new(&d, t, v), &[1, 1], 0),
            Err(SpeechError::TooShort {
                frames: 2,
                needed: 3
            })
        ));
    }

    #[test]
    fn leading_and_trailing_blanks() {
        let (d, t, v) = em(&[
            &[0.9, 0.05, 0.05],
            &[0.1, 0.8, 0.1],
            &[0.1, 0.1, 0.8],
            &[0.9, 0.05, 0.05],
        ]);
        let a = ctc_align(&Emission::new(&d, t, v), &[1, 2], 0).unwrap();
        assert_eq!(a.spans, vec![(1, 2), (2, 3)]);
    }

    #[test]
    fn every_target_gets_a_frame_even_when_unlikely() {
        // B is never likely, but it must still be assigned one frame.
        let (d, t, v) = em(&[
            &[0.1, 0.8, 0.1],
            &[0.1, 0.8, 0.1],
            &[0.1, 0.8, 0.1],
            &[0.8, 0.1, 0.1],
        ]);
        let a = ctc_align(&Emission::new(&d, t, v), &[1, 2], 0).unwrap();
        assert_eq!(a.spans.len(), 2);
        assert!(a.spans.iter().all(|(s, e)| e > s));
    }

    #[test]
    fn ties_prefer_staying() {
        // Uniform emission: every path has the same score, so the kernel's
        // tie-breaking (stay first, final label over final blank) decides.
        let row: &[f32] = &[0.5, 0.5, 0.5];
        let (d, t, v) = em(&[row, row, row, row]);
        let a = ctc_align(&Emission::new(&d, t, v), &[1, 2], 0).unwrap();
        // Back-tracking from the final label (tie -> S-2) and staying wherever
        // possible gives A then B B B (B is reached at t=1 by skipping the blank).
        assert_eq!(a.spans, vec![(0, 1), (1, 4)]);
    }
}
