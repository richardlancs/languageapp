//! Fluency measures from word timings.

use clearspeak_domain::{FluencyMetrics, FreeSpeechWord, PhoneToken};

/// Silent pauses at least this long are counted, milliseconds.
pub const PAUSE_MS: u32 = 250;
/// Long pauses, milliseconds.
pub const LONG_PAUSE_MS: u32 = 1_000;

/// Syllables of a written word: vowel groups (y counts), a final silent `e`
/// dropped, at least one. The fallback of [`compute_with`] for words the
/// lexicon does not know. Against the CMUdict vowel count it is exact for
/// about 94% of running words (LibriSpeech test-clean, content bank) and
/// over-counts the total by about 1.5% ("asked", "called", "while",
/// "something"; it under-counts "our", "going", "being", "fire").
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

/// Syllables of a pronunciation: its vowels (the phones carrying stress).
pub fn syllables_of_phones(phones: &[PhoneToken]) -> u32 {
    phones.iter().filter(|p| p.stress.is_some()).count() as u32
}

/// Fluency over `words` (in time order) with `filled` filled pauses, counting
/// syllables from spelling ([`syllables`]). Prefer [`compute_with`] when a
/// lexicon is at hand.
pub fn compute(words: &[FreeSpeechWord], filled: u32) -> FluencyMetrics {
    compute_with(words, filled, |_| None)
}

/// Fluency over `words` (in time order) with `filled` filled pauses.
/// `lexicon_syllables` gives a word's syllables from the lexicon (see
/// [`syllables_of_phones`]); words it returns `None` for (not in the lexicon)
/// fall back to the spelling estimate [`syllables`].
pub fn compute_with(
    words: &[FreeSpeechWord],
    filled: u32,
    lexicon_syllables: impl Fn(&str) -> Option<u32>,
) -> FluencyMetrics {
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
    let syl: u32 = words
        .iter()
        .map(|w| lexicon_syllables(&w.text).unwrap_or_else(|| syllables(&w.text)))
        .sum();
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

    #[test]
    fn lexicon_syllables_win_and_unknown_words_fall_back() {
        let w = |t: &str, s, e| FreeSpeechWord {
            text: t.into(),
            start_ms: s,
            end_ms: e,
            asr_confidence: 0.9,
            score: None,
        };
        // "asked" is one syllable (spelling says 2), "zorblat" is not in the lexicon.
        let words = [w("asked", 0, 400), w("zorblat", 400, 1_000)];
        let lex = |t: &str| (t == "asked").then_some(1);
        let f = compute_with(&words, 0, lex);
        assert!((f.articulation_rate_sps - (1.0 + 2.0) / 1.0).abs() < 1e-6);
        let g = compute(&words, 0);
        assert!((g.articulation_rate_sps - (2.0 + 2.0) / 1.0).abs() < 1e-6);
        // Without a lexicon, compute_with is compute.
        assert_eq!(compute_with(&words, 0, |_| None), g);
    }

    #[test]
    fn syllables_of_phones_counts_vowels() {
        let p = |s: &str| -> Vec<PhoneToken> { s.split(' ').map(|t| t.parse().unwrap()).collect() };
        assert_eq!(syllables_of_phones(&p("EH1 V ER0 IY0")), 3);
        assert_eq!(syllables_of_phones(&p("R IH1 DH AH0 M")), 2);
        assert_eq!(syllables_of_phones(&p("K Y UW1")), 1);
        assert_eq!(syllables_of_phones(&[]), 0);
    }
}
