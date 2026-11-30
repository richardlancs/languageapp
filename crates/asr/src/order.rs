//! Word-order second opinion for read speech (PA-ML-6).
//!
//! The sentence checker works on phones, which a speaker who says the right
//! words in the wrong order can still match piece by piece. Whisper's language
//! model has no such blind spot: it writes the words in the order they were
//! said. [`asr_word_order_check`] compares the target sentence with Whisper's
//! text and says whether the words Whisper heard come in the target's order.
//!
//! Two questions are kept apart, because a strong accent breaks the first and
//! only a shuffled read breaks the second:
//! * **coverage**: which share of the target's words did Whisper write at all
//!   (a one-to-one match, in any order). A strong accent, a mumbled word or a
//!   prompt Whisper "corrects" lowers it.
//! * **order**: of the words that matched, which share is in the target's
//!   order (longest common subsequence over matched words). A speaker who
//!   misses a word still keeps the rest in order; a shuffled read does not.
//!
//! [`OrderVerdict::matched_in_order`] is the order answer. It is `true` when
//! fewer than [`MIN_MATCHED_WORDS`] words matched, because the order of one or
//! two words says nothing; the caller should read `coverage` for "Whisper
//! heard almost nothing of the target".
//!
//! Matching is accent-tolerant: two words match when they are the same after
//! [`normalise_word`] and number spelling, or close in spelling (one edit in a
//! word of 4 to 7 letters, two in a longer one), because Whisper writes "sheep"
//! for a strong-accent "ship". Digits are spelled out ("2648" is "two six four
//! eight", "26" is "twenty six") on both sides.

use crate::normalise_word;

/// Default [`asr_word_order_check`] threshold: the share of matched words that
/// must keep the target's order.
pub const DEFAULT_MIN_ORDERED_SHARE: f32 = 0.9;
/// Fewer matched words than this and the order is not judged (reported as in order).
pub const MIN_MATCHED_WORDS: usize = 3;

/// Result of [`asr_word_order_check`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderVerdict {
    /// True when the words Whisper heard keep the target's order (or too few
    /// matched to tell, see [`MIN_MATCHED_WORDS`]).
    pub matched_in_order: bool,
    /// Share of the target's words Whisper wrote at all, 0 to 1.
    pub coverage: f32,
}

fn close(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let n = a.chars().count().min(b.chars().count());
    let allowed = match n {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    allowed > 0 && levenshtein(a, b) <= allowed
}

fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            cur.push(
                (prev[j] + usize::from(x != y))
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// A digit token as spoken words: one or two digits as a cardinal, longer
/// strings digit by digit.
fn spell(token: &str) -> Vec<String> {
    let digits: Vec<u32> = token.chars().filter_map(|c| c.to_digit(10)).collect();
    if token.chars().any(|c| !c.is_ascii_digit()) || digits.is_empty() {
        return vec![token.to_string()];
    }
    match digits.as_slice() {
        [d] => vec![ONES[*d as usize].into()],
        [a, b] => {
            let n = (a * 10 + b) as usize;
            if n < 20 {
                vec![ONES[n].into()]
            } else {
                let mut v = vec![TENS[n / 10 - 2].to_string()];
                if !n.is_multiple_of(10) {
                    v.push(ONES[n % 10].into());
                }
                v
            }
        }
        many => many.iter().map(|d| ONES[*d as usize].into()).collect(),
    }
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(normalise_word)
        .filter(|w| !w.is_empty())
        .flat_map(|w| spell(&w))
        .collect()
}

/// Maximum one-to-one matching of target words to heard words (Kuhn's
/// algorithm; sentences are short). Returns the heard index per target word.
fn bag_match(t: &[String], w: &[String]) -> Vec<Option<usize>> {
    fn try_assign(
        i: usize,
        t: &[String],
        w: &[String],
        taken: &mut [Option<usize>],
        seen: &mut [bool],
    ) -> bool {
        for j in 0..w.len() {
            if !seen[j] && close(&t[i], &w[j]) {
                seen[j] = true;
                if taken[j].is_none_or(|k| try_assign(k, t, w, taken, seen)) {
                    taken[j] = Some(i);
                    return true;
                }
            }
        }
        false
    }
    let mut taken: Vec<Option<usize>> = vec![None; w.len()];
    for i in 0..t.len() {
        let mut seen = vec![false; w.len()];
        try_assign(i, t, w, &mut taken, &mut seen);
    }
    let mut out = vec![None; t.len()];
    for (j, k) in taken.iter().enumerate() {
        if let Some(i) = k {
            out[*i] = Some(j);
        }
    }
    out
}

/// Whether Whisper heard the target's words in the target's order, with the
/// default threshold. `None` (no opinion) when either text has no words.
pub fn asr_word_order_check(target_text: &str, whisper_text: &str) -> Option<OrderVerdict> {
    asr_word_order_check_with(target_text, whisper_text, DEFAULT_MIN_ORDERED_SHARE)
}

/// [`asr_word_order_check`] with an explicit threshold on the share of matched
/// words that must keep the target's order.
pub fn asr_word_order_check_with(
    target_text: &str,
    whisper_text: &str,
    min_ordered_share: f32,
) -> Option<OrderVerdict> {
    let (t, w) = (words(target_text), words(whisper_text));
    if t.is_empty() || w.is_empty() {
        return None;
    }
    let matched = bag_match(&t, &w).iter().flatten().count();
    let coverage = matched as f32 / t.len() as f32;
    if matched < MIN_MATCHED_WORDS {
        return Some(OrderVerdict {
            matched_in_order: true,
            coverage,
        });
    }
    // Longest common subsequence of the two word lists under the tolerant
    // match: the words that keep their order (repeated words are paired
    // in order, never crossed).
    let mut table = vec![vec![0u16; w.len() + 1]; t.len() + 1];
    for i in (0..t.len()).rev() {
        for j in (0..w.len()).rev() {
            table[i][j] = if close(&t[i], &w[j]) {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let in_order = usize::from(table[0][0]).min(matched);
    let share = in_order as f32 / matched as f32;
    Some(OrderVerdict {
        matched_in_order: share >= min_ordered_share,
        coverage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_words_in_order_match() {
        let v = asr_word_order_check(
            "We're meeting on Tuesday, not Thursday.",
            "we are meeting on tuesday not thursday",
        )
        .unwrap();
        assert!(v.matched_in_order, "{v:?}");
        let v = asr_word_order_check("I like it", "I like it.").unwrap();
        assert_eq!(v.coverage, 1.0);
        assert!(v.matched_in_order);
    }

    #[test]
    fn shuffled_words_are_out_of_order_with_full_coverage() {
        let v = asr_word_order_check(
            "thursday not meeting we're on tuesday",
            "We're meeting on Tuesday, not Thursday.",
        )
        .unwrap();
        assert!(!v.matched_in_order, "{v:?}");
        assert_eq!(v.coverage, 1.0);
    }

    #[test]
    fn a_reversed_short_sentence_is_caught() {
        let v = asr_word_order_check("man bites dog the", "the dog bites man").unwrap();
        assert!(!v.matched_in_order, "{v:?}");
    }

    #[test]
    fn accent_spellings_still_match() {
        let v = asr_word_order_check("the beach is closed", "the beech is closed").unwrap();
        assert!(v.matched_in_order);
        assert_eq!(v.coverage, 1.0);
    }

    #[test]
    fn missed_words_lower_coverage_but_not_the_order() {
        let v =
            asr_word_order_check("please give me the red book", "please give the book").unwrap();
        assert!(v.matched_in_order);
        assert!((v.coverage - 4.0 / 6.0).abs() < 1e-6);
    }

    #[test]
    fn wrong_words_in_the_right_order_are_not_an_order_problem() {
        let v = asr_word_order_check(
            "alice lives in cairo now today",
            "lily lives in carolina now today",
        )
        .unwrap();
        assert!(v.matched_in_order);
        assert!(v.coverage < 1.0);
    }

    #[test]
    fn digits_are_spelled_out() {
        let v = asr_word_order_check("two six four eight", "2648").unwrap();
        assert_eq!(v.coverage, 1.0);
        assert!(v.matched_in_order);
        let v = asr_word_order_check("it is twenty six", "it is 26").unwrap();
        assert_eq!(v.coverage, 1.0);
    }

    #[test]
    fn one_or_two_matched_words_say_nothing_about_order() {
        let v = asr_word_order_check("big red", "red big").unwrap();
        assert!(v.matched_in_order);
    }

    #[test]
    fn no_words_no_opinion() {
        assert!(asr_word_order_check("hello", "  ").is_none());
        assert!(asr_word_order_check("...", "hello").is_none());
    }
}
