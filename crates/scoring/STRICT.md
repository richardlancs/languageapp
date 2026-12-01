# Strict scoring (PA-SCORE-1)

Code: `crates/strict/src/lib.rs` (`clearspeak-strict`: mapping and the per-strictness table, shared with
`clearspeak-mobile-core`; the verify-crate check stays in `crates/scoring/src/strict.rs`), wired in `Scorer::score_detailed`
(`src/scorer.rs`). Measured with the PA-EVAL-1 accent ladder (`scoring accuracy-eval`, 3,384 clips, `qa/accuracy/`),
served stack: `A.int8.onnx` + `mdd-gbdt-p1-v2` (the v2 classifier, threshold 0.3045). Apple M5 Max, release build.

Scorecards: `qa/accuracy/score-5a-clear.json` (default), `score-5a-intelligible.json`, `score-5a-near_native.json`.
Baseline: `qa/accuracy/baseline-main.json`. Thresholds were tuned on the dev half only; the numbers below are the
test half unless marked "all".

## Mapping

| Rule | Value (`clear`) |
|---|---|
| Phone level | wrong when `p_wrong >= wrong_at`, else accented when `p_accented >= accented_at`, else native |
| Phone score | native 90-100, accented 50-85, wrong 0-40, linear in the probability inside each band |
| Unjudged | only when both decisions are within 0.02 of their threshold |
| Confidence | 0.5 at the threshold, 1.0 at the far end of the band; < 0.5 only for unjudged |
| Word | `round(0.7 * min + 0.3 * mean)` of its phones |
| Overall | graded `100 * exp(-z)`, `z = 2.0 * mean p_accented + 0.25 * share of words with a wrong phone + 0.5 * share of words with a wrong or accented phone`; capped at 45 when 2+ phones are wrong with confidence >= 0.635; 0 when the utterance check is not `matched` (Wave 2, see "Graded overall" below) |
| Insertions | free-decode insertions with posterior >= 0.5 and gain >= 8 nats become `wrong` phones, `error = insertion` |
| Utterance check | word covered when forced-vs-free LR >= -4.0 per frame; `matched` needs coverage >= 0.5 and utterance LR >= -3.5; `partial` from coverage 0.3; `no_speech` when the free decode has fewer phones than 15% of the target |

Stand-in thresholds (today's single-head classifier, `p_accented = p_wrong = p_error`), as multiples of the classifier
threshold:

| Strictness | `wrong_at` | `accented_at` | cap from |
|---|---|---|---|
| `intelligible` | 0.30x (0.091) | 0.15x (0.046) | p 0.40 |
| `clear` (default) | 0.15x (0.046) | 0.05x (0.015) | p 0.30 |
| `near_native` | 0.12x (0.037) | 0.03x (0.009) | p 0.18 |

### Where the guards stopped the tuning (dev half)

- **Wrong threshold.** At 0.10x, native TTS clips under 80 rise to 4.4% (0.6% at 0.15x) and mild-accent phones called
  wrong to 1.5%. 0.15x is the lowest that keeps both guards.
- **Cap.** Capping on *any* wrong phone capped 19% of LibriSpeech dev reads at 55 (classifier false positives, 0.6% of
  native phones, in 45-phone clips). The cap now needs a wrong phone above the classifier's own threshold (confidence
  0.635), or an insertion. The phone is still shown as wrong; it just does not cap the clip.
- **Insertions.** At gain 5 nats, 3 of 101 LibriSpeech dev clips had a false insertion, each capping a native read. Gain 8
  (RECOGNISE.md: 0.03 false per 50 native words).
- **Utterance check.** At LR -3.0 / coverage 0.6, 13% of so762 dev strong-accent reads were rejected. At -3.5 / 0.5,
  6% (8 clips; 6 of them have an expert completeness below 10, i.e. really were partial reads). Negatives caught: 99.2%.

## Scorecard: `clear` vs `main`

| Gate (section 2) | Target | main (all) | 5A clear (test) | 5A clear (all) | Pass |
|---|---|---|---|---|---|
| Non-native phones, recall / precision (shown) | >= 0.75 / >= 0.70 | 0.048 / 0.876 | 0.390 / 0.423 | 0.383 / 0.419 | no |
| Wrong phones, recall / precision (shown) | >= 0.80 / >= 0.65 | 0.067 / 0.770 | 0.374 / 0.380 | 0.370 / 0.378 | no |
| Native false flags, wrong / accented | <= 0.03 / <= 0.08 | 0.000 / 0.000 | 0.004 / 0.007 | 0.003 / 0.008 | yes |
| Off-target caught | >= 0.97 | 0.000 | 0.973 | 0.983 | yes |
| Median overall: native / mild / strong | >= 85 / 60-80 / <= 50 | 100 / 100 / 100 | 99 / 99 / 92 | 99 / 99 / 92 | no |
| Strong-accent clips above 70 | 0 | 1,105 of 1,120 | 431 of 560 | 859 of 1,120 | no |
| Guard: native clips below 80 | <= 0.02 | 0.000 | 0.161 | 0.150 (LibriSpeech 0.42, native TTS 0.00) | no (see below) |
| Guard: mild-accent phones called wrong | <= 0.05 | 0.000 | 0.008 | 0.007 | yes |
| Guard: strong-accent right sentence rejected | <= 0.02 | 0.000 | 0.013 | 0.013 | yes |
| Per-L1 recall gap | <= 0.10 | 0.048 | | 0.241 | no |
| Latency p95 | <= 600 ms | 419 ms | 389 ms | 390 ms | yes |

Unjudged native phones: 71 of 17,425 (0.4%), against 9 on main; every other phone is judged and shown.

### Other strictness levels (all)

| Metric | intelligible | clear | near_native |
|---|---|---|---|
| Non-native recall / precision | 0.314 / 0.507 | 0.383 / 0.419 | 0.494 / 0.307 |
| Wrong recall / precision | 0.342 / 0.394 | 0.370 / 0.378 | 0.433 / 0.334 |
| Native false flags, wrong / accented | 0.002 / 0.001 | 0.003 / 0.008 | 0.008 / 0.040 |
| Median native / mild / strong | 100 / 100 / 95 | 99 / 99 / 92 | 98 / 98 / 90 |
| so762 strong median | 55 | 55 | 55 |
| Native below 80 | 0.061 | 0.150 | 0.170 |
| Mild phones called wrong | 0.006 | 0.007 | 0.011 |
| Off-target caught / strong rejected | 0.983 / 0.013 | 0.983 / 0.013 | 0.983 / 0.013 |
| Latency p95 | 440 ms | 390 ms | 468 ms |

### Separation by source (median overall, all)

| Rung | Source | main | 5A clear |
|---|---|---|---|
| native | LibriSpeech | 100 | 93 |
| native | native TTS | 100 | 100 |
| mild | so762 top quartile | 100 | 99 |
| mild | synthetic 10% | 100 | 99 |
| moderate | so762 middle quartiles | 100 | 92 |
| strong | so762 bottom quartile | 93 | **55** |
| strong | synthetic 30% / 60% | 100 | 94 |

## Reading the misses

1. **The classifier is the limit, not the mapping.** On the dev dump, the v2 classifier's `p_error` for synthetic
   substitutions (labelled wrong) has median 0.009 and 90th percentile 0.19, while native phones reach 0.034 at the 99th
   percentile. No threshold separates them, so strong synthetic clips stay at 94 and mild clips at 99. Real strong
   accents (so762 bottom quartile) do drop to 55. The separation, recall and per-L1 gates need PA-ML-2's two-head
   classifier; the swap point is `strict::levels_for`.
2. **"Native below 80" is mostly a harness artifact.** The LibriSpeech manifest gives each clip as one pseudo-word of
   up to 140 phones, so `0.7 * min` turns one accented phone into a word (and clip) score near 80, and one wrong phone into
   about 43. All 84 native clips below 80 are LibriSpeech (42% of them); native TTS clips, which have real words, are at 0 of 360. Splitting the LibriSpeech manifest into words
   (the transcripts are next to the audio) would measure this guard properly. Until then the guard reads as failed.
3. **Mild accent above 80.** Same cause as 1: the classifier gives so762 "accented" phones a median `p_error` of 0.045,
   which overlaps native speech, so few of them reach the accented band without breaking the native guards.

## Graded overall (Wave 2)

The first mapping capped the overall at 55 on one confident wrong phone and otherwise
averaged word scores. With the v3 classifier that made the score close to binary:
synthetic 10%, 30% and 60% accents all scored a median 55, while real so762
bottom-quartile speakers scored 82 (no single confident wrong phone).

The graded form was fitted on the dev half (`ACCURACY_DUMP` per-clip dump), weighted 3:1
toward real so762 speech, with targets = expert sentence accuracy x 10 for so762, 97 for
native, 72 / 45 / 25 for synthetic 10% / 30% / 60%. "Native below 80 <= 0.8% on dev" was
a hard constraint (the 2% guard with margin); a pure linear fit could not hold native
near 97 and drop strong accents, so the form is exponential.

| Test half, clear | single-phone cap (55) | graded |
|---|---|---|
| so762 Pearson / Spearman with expert accuracy | 0.637 / 0.615 | **0.706 / 0.651** |
| native median (Libri / TTS) | 99 / 99 | 96 / 98 |
| native clips below 80 | 0.4% | 1.1% |
| so762 mild / moderate / strong median | 99 / 98 / 82 | 96 / 92 / **61** |
| synthetic 10% / 30% / 60% median | 55 / 55 / 55 | **83 / 68 / 45** |
| rung medians native / mild / strong | 99 / 92 / 55 | 97 / 84 / **52** |

The experts give so762 bottom-quartile clips a mean accuracy of 58 and rate 14% of them
above 70, so "no strong clip above 70" cannot be met without disagreeing with the
experts; 31% of strong-rung test clips score above 70 (mostly synthetic 30% clips, whose
substitutions the classifier misses).

`intelligible` scales the weights by 0.7 (cap 55); `near_native` by 1.2 and caps at 40, also on two or more confident wrong phones (capping on one put
8.6% of native test clips below 80; 1.4x weights still put 6.5% there). At 1.2x: 4.3% of native test clips below 80, so762 strong
median 54.5, mild 81. Near-native is opt-in; the 2% guard is met at `clear` and `intelligible`.

## Swap points for Wave 2

- `strict::levels_for(classifier, verdicts, features, table) -> Vec<LevelVerdict>`: replace the body with PA-ML-2's
  `Classifier::classify_levels` and its per-strictness thresholds; feed its `p_accented` / `p_wrong` through
  `strict::decide` (or use its levels and keep `decide` for score and confidence). `wrong_scale` / `accented_scale` in
  the table then go away.
- `strict::check_utterance(target_phones, free, evidence, table) -> CheckOutcome`: replace with PA-ML-4's
  `Verifier::check`; `covered` (per target word) is still needed to keep the covered words.

## Latency

`recognise` + `forced_vs_free` + the mapping add under 1 ms per clip (0.19 ms recognise on a 3 s so762 clip); the
scorecard p95 (390 ms, 4 ONNX threads) is inference. A first dev run on a loaded machine read 536-588 ms, still under
the 600 ms gate.

## Reproducing

```bash
export PATH=$HOME/.cargo/bin:$PATH; set -a; . ~/languageapp/.env; set +a
cargo run --release -p clearspeak-scoring -- accuracy-eval --strictness clear --out qa/accuracy/score-5a-clear.json
# Raw per-phone evidence for offline tuning (dev half):
STRICT_DUMP=/tmp/dev.jsonl STRICT_HALF=dev \
  cargo test --release -p clearspeak-scoring --lib strict::tune -- --ignored --nocapture
```
