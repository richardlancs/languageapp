//! Fluency measures from word timings.

use clearspeak_domain::{FluencyMetrics, FreeSpeechWord};

/// Silent pauses at least this long are counted, milliseconds.
pub const PAUSE_MS: u32 = 250;
/// Long pauses, milliseconds.
pub const LONG_PAUSE_MS: u32 = 1_000;

/// Syllables of a written word: vowel groups (y counts), a final silent `e`
/// dropped, at least one. Used for every word so the measure does not depend
/// on which words were scored.
pub fn syllables(word: &str) -> u32 {
    let w: Vec<char> = word
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect();
    if w.is_empty() {
        return 1;
    }
    let vowel = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
    let mut n = 0u32;
    let mut prev = false;
    for &c in &w {
        let v = vowel(c);
        if v && !prev {
            n += 1;
        }
        prev = v;
    }
    let len = w.len();
    if n > 1 && w[len - 1] == 'e' && !(len >= 2 && w[len - 2] == 'l') {
        n -= 1;
    }
    n.max(1)
}

/// Fluency over `words` (in time order) with `filled` filled pauses.
pub fn compute(words: &[FreeSpeechWord], filled: u32) -> FluencyMetrics {
    let (Some(first), Some(last)) = (words.first(), words.last()) else {
        return FluencyMetrics {
            filled_pause_count: filled,
            ..Default::default()
        };
    };
    let span_ms = last.end_ms.saturating_sub(first.start_ms).max(1);
    let mut pauses = Vec::new();
    for w in words.windows(2) {
        let gap = w[1].start_ms.saturating_sub(w[0].end_ms);
        if gap >= PAUSE_MS {
            pauses.push(gap);
        }
    }
    let paused: u32 = pauses.iter().sum();
    let speaking_ms = span_ms.saturating_sub(paused).max(1);
    let syl: u32 = words.iter().map(|w| syllables(&w.text)).sum();
    FluencyMetrics {
        speech_rate_wpm: words.len() as f32 * 60_000.0 / span_ms as f32,
        articulation_rate_sps: syl as f32 * 1000.0 / speaking_ms as f32,
        pause_count: pauses.len() as u32,
        long_pause_count: pauses.iter().filter(|&&p| p >= LONG_PAUSE_MS).count() as u32,
        mean_pause_ms: if pauses.is_empty() {
            0
        } else {
            paused / pauses.len() as u32
        },
        filled_pause_count: filled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllable_estimates() {
        for (w, n) in [
            ("cat", 1),
            ("table", 2),
            ("make", 1),
            ("beautiful", 3),
            ("I", 1),
            ("rhythm", 1),
            ("weather", 2),
        ] {
            assert_eq!(syllables(w), n, "{w}");
        }
    }

    #[test]
    fn pauses_and_rates() {
        let w = |t: &str, s, e| FreeSpeechWord {
            text: t.into(),
            start_ms: s,
            end_ms: e,
            asr_confidence: 0.9,
            score: None,
        };
        let words = [
            w("i", 0, 200),
            w("like", 200, 500),
            w("cats", 1_800, 2_200),
            w("a", 2_500, 2_600),
            w("lot", 2_600, 3_000),
        ];
        let f = compute(&words, 2);
        assert_eq!(f.pause_count, 2);
        assert_eq!(f.long_pause_count, 1);
        assert_eq!(f.mean_pause_ms, (1_300 + 300) / 2);
        assert_eq!(f.filled_pause_count, 2);
        assert!((f.speech_rate_wpm - 100.0).abs() < 0.01);
        // 5 syllables over 3.0 - 1.6 = 1.4 s.
        assert!((f.articulation_rate_sps - 5.0 / 1.4).abs() < 0.01);
        assert_eq!(compute(&[], 1).filled_pause_count, 1);
    }
}
