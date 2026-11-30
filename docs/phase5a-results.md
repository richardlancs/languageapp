# Phase 5A results: strict and trustworthy scoring

Branch `phase5a/integration`. Plan: `docs/phase5a-accuracy-plan.md`. Scorecards: `qa/accuracy/int/`
(`v3-graded-clear.json` / `.html` is the final one; `baseline-main.json` is `main` before 5A).

## The short version

A strong accent no longer passes. On `main`, native, mild and strong accents all scored a median 100,
0 of 528 wrong-sentence / noise / silence clips were caught, and synthetic substitutions were shown 0.4%
of the time. On the integration branch, real strong-accent speakers (speechocean762 bottom quartile)
score a median **61** (experts: 58), a 60% synthetic accent scores **45**, native speech stays at
**97**, and **97%** of off-target audio is rejected.

The phone classifier is the remaining weak point on *real* learner speech: it catches 55% of non-native
phones there (precision 53%). The pooled gate passes because synthetic accents are easy. Closing that
gap needs real L2 training data (L2-ARCTIC, D-A.3, not approved) or model B.

## Scorecard (test half, strictness `clear`)

| Gate | main | 5A | Target | |
|---|---|---|---|---|
| Live stack = evaluated stack | no check | startup self-test + classifier `feature_source` sha256 | refuse to start on mismatch | pass |
| Non-native phones caught, pooled (recall / precision) | 0.05 / 0.88 | **0.81 / 0.83** | ≥ 0.75 / ≥ 0.70 | pass |
| ... real speech only (so762) | 0.18 / 0.89 | 0.55 / 0.53 | | **short** |
| Wrong phones caught after UI filter, pooled | 0.07 / 0.78 | **0.90 / 0.82** | ≥ 0.80 / ≥ 0.65 | pass |
| ... real speech only (so762) | 0.37 / 0.78 | 0.73 / 0.43 | | **short** |
| Native phones flagged wrong / accented | 0 / 0 | 0.6% / 0.3% | ≤ 3% / ≤ 8% | pass |
| Off-target audio caught | 0% | **97.3%** (shuffled words 85%) | ≥ 97% | pass |
| Median overall: native / mild / strong | 100 / 100 / 100 | **97 / 84 / 52** | ≥ 85 / 60-80 / ≤ 50 | close |
| Strong-accent clips above 70 | all | 30% | none | fail (see below) |
| Free speech: mispronounced words marked good | 57% | 33% | ≤ 15% | fail |
| Guard: native clips below 80 | 0% | 1.1% | ≤ 2% | pass |
| Guard: mild-accent phones called wrong | 0% | 0.5% | ≤ 5% | pass |
| Guard: strong-accent right sentence rejected | 0% | 1.3% | ≤ 2% | pass |
| Per-L1 recall gap | n/a | zh 0.14 below pooled | ≤ 0.10 | fail (see below) |
| Latency p95 (CPU, 4 threads) | 423 ms | 282 ms | ≤ 600 ms | pass |

Every "not too strict" guard passes.

## Why the misses are what they are

- **Score separation.** The overall score is now graded (fitted to the speechocean762 experts' sentence
  accuracy; Pearson 0.71 vs 0.64 for the first 5A mapping). The experts themselves rate 14% of the
  bottom-quartile speakers' clips above 70, so "no strong clip above 70" contradicts the experts; most of
  the 30% are synthetic 30% clips whose substitutions the classifier misses. The mild median (84) is the
  experts' view too: so762 top-quartile speakers score 96, which the experts call near-native (90).
- **Per-L1.** Only zh has real speech; hi / ja / ko / vi / yue numbers come from synthetic accents. The
  "gap" is real speech vs synthetic, not Mandarin vs the rest.
- **Free speech.** For 27% of the deliberately mispronounced words, the acoustic model hears the word
  exactly as the target, so no threshold on that signal catches them; the rest needs a better phone
  classifier.
- **New sentence checker (PA-ML-4).** Integrated behind `SCORING_VERIFY` (`standin` default, `crate`,
  `both`). `both` catches 99.2% of off-target audio but rejects 17% of strong-accent right-sentence reads
  (guard ≤ 2%), so it stays off until its thresholds are re-tuned in this pipeline's units.

## Strictness levels (test half)

| | intelligible | clear (default) | near_native |
|---|---|---|---|
| Non-native caught, pooled (recall / precision) | 0.74 / 0.91 | 0.81 / 0.83 | 0.86 / 0.76 |
| Median native / mild / strong | 98 / 89 / 66 | 97 / 84 / 52 | 97 / 81 / 40 |
| Real strong-accent speakers (so762 bottom quartile) | 75 | 61 | 55 |
| Native clips below 80 (guard 2%) | 0% | 1.1% | 4.3% |

Near-native is opt-in and meant to be the hardest marker; it is the one level over the native guard,
because its lower "accented" threshold flags more sounds on native speech.

## What changed

- **Serving parity (PA-ML-1):** startup self-test on golden clips; the classifier records the sha256 of
  the feature code it was trained on and the scorer refuses a mismatch.
- **Free phone recognition (PA-ML-3):** free CTC decode, forced-vs-free likelihood ratio per word,
  inserted-sound detection.
- **Three-level classifier v3 (PA-ML-2):** native / accented ("close") / wrong, trained with synthetic
  L1-typical accents; default classifier is `ml/mdd/model/mdd-gbdt-v3.json`.
- **Strict scoring (PA-SCORE-1):** phone levels, utterance check (`matched` / `partial` / `off_target` /
  `no_speech`, score 0 unless `matched`), graded overall with a cap on two or more confident wrong
  phones, three strictness levels.
- **Sentence checker crate (PA-ML-4):** behind `SCORING_VERIFY`.
- **Free speech (PA-ML-6):** Whisper without previous-chunk context, word-vs-free-phone flags,
  `asr_word_order_check` (89% of shuffled reads caught, 0.2% false rejection).
- **Engine and coach (PA-ENG-1):** follow the three levels; accented sounds feed practice, not failure.
- **Results screen (PA-FE-1):** three levels, a retry screen for off-target audio, strictness picker.
- **Wiring:** strictness saved per user (`user_profiles.scoring_strictness`, `PATCH /v1/me`), passed to
  the scorer; phone levels and utterance status stored; mastery counts only confident native evidence.
- **Contracts:** proto fields added (all optional), OpenAPI `1.5.0-draft.2`; pre-5A results still parse.
- **Benchmark (PA-EVAL-1):** frozen accent ladder (3,384 clips), `scoring accuracy-eval`,
  `qa/accuracy/run.sh`. LibriSpeech clips are now split into words (they were one "word" each, which
  made the native guard read 10.8% instead of 0.4%).

## Not done

- **On-device scoring (`crates/mobile-core`) still uses the pre-5A mapping.** Its parity test against
  the server (`crates/mobile-core/tests/real_model.rs`) fails on word scores (device 100, server 96 on
  so762 000030012). Offline results are a first pass re-checked online, so learners end up with the
  server score; the fix is to move `crates/scoring/src/strict.rs` into a crate both can use.
- L2-ARCTIC and model B (PA-ML-5): blocked on D-A.3.
- Whisper word order is not yet fed to the sentence checker's `AsrHint`.
- `FreePhoneSource::probe` in `crates/scoring` (free-speech strict phone check is off by default).
- `drillPassed`: no pass gate exists in the session flow to wire it to.
- `mdd-eval` on v3 (it reads `Detailed.verdicts`, which v3 leaves empty).
- `web/app/src/session/today.test.tsx` fails on this branch and before the 5A changes.
- Richard's own check set: about 20 items in a strong accent plus 20 read normally.

## Reproduce

```bash
set -a; . .env; set +a
SCORING_SELF_TEST=off bash qa/accuracy/run.sh qa/accuracy/int/v3-graded-clear
```
