# Phase 5A build plan: strict, trustworthy scoring

Goal: when a learner with a strong accent reads an item, the app must say so. Today it mostly says "clear". This phase makes the scoring engine (read-aloud drills and free speech) catch accented and wrong sounds, refuse to score audio that is not the target sentence, and report only verdicts we have measured. It runs before the Phase 5 release candidate, because shipping an app whose main feedback is "all good" to everyone is not useful. It absorbs P5-ML-2.

Constraints (unchanged): local only, no paid services, no deploys. Downloads (L2-ARCTIC, model B) and training compute need Richard's yes first (D-A.3).

## 1. Why strong accents pass today

These are measured or read from the code on `main` (2026-11-29). C2 to C9 each make the scorer lenient on their own; together they explain what Richard sees. C1 was the first suspect and was ruled out.

| # | Cause | Evidence | Effect |
|---|---|---|---|
| C1 | ~~The live stack runs a classifier on features it was not trained on.~~ **Checked in Wave 0 and ruled out.** On the first 200 so762 test clips, `A.int8.onnx` and `A.onnx` give the same verdicts to within 2 phones (F1 0.135 vs 0.132, AUC 0.900 vs 0.898, 6 of 21 wrong phones caught by both). The "F1 reads 0" note in the roadmap comes from another evaluation (human labels), not from quantisation. | `scoring mdd-eval --n 200`, 2026-11-29 | INT8 is not why accents pass. PA-ML-1 keeps the startup self-test and the version check, but drops the INT8 investigation. |
| C2 | **The training label treats accent as correct.** A phone counts as wrong only when its speechocean762 mean expert accuracy is below 0.5 on the 0-2 scale, where 1 means "accented". Only 3% of phones are wrong under that label. The annotation guidelines say the same: "a foreign accent that still delivers the right phoneme is C". | `ml/mdd/README.md` (Protocol); `qa/annotation/guidelines.md` §1 | The model is taught that accented speech is fine. Its calibrated `p_error` is low for almost every phone, so scores sit at 85-100. |
| C3 | **The UI hides most flags.** `confidence = (p - t) / (1 - t)` with `t = 0.3045`, and the web app shows "unsure" below 0.5, so a flagged phone needs `p_error >= 0.65` to be shown. At that point recall is under 0.49 even on the lenient label. Unsure phones are left out of the headline count, so "all clear" can appear with half the phones hidden. | `crates/mdd/src/lib.rs:566`; `web/app/src/config.ts:11`; `web/app/src/results/verdict.ts:26,80` | Even the errors the model does catch mostly never reach the learner. |
| C4 | **There is no "close" in practice.** Distortion is the fallback type and fired on 30 of 1,961 flags. An unflagged phone is always "good". | `ml/reports/p1-mdd.md` (Diagnosis); `crates/mdd/src/lib.rs` error-type rule | There is no middle level for "understandable but accented", which is exactly what an accented speaker needs to hear. |
| C5 | **Forced alignment always finds the target.** The CTC path is aligned to the expected phones only, insertions are not reported, and nothing checks that the learner said the target sentence. | `crates/scoring/src/scorer.rs` header and `score_detailed` | Wrong words, a different sentence, mumbling or a partial read still produce phones that look plausible, then get averaged. |
| C6 | **Averaging dilutes errors.** Word score is the mean of phone scores and the overall score is the mean of all phones. One missed vowel in a five-phone word still gives about 80. | `crates/scoring/src/scorer.rs` `mean_score` | Numbers look good even when a word was not understandable. |
| C7 | **Free-speech bands are generous and Whisper hides errors.** Free speech scores what Whisper heard. Whisper's language model writes the intended word, so the scorer then aligns to the right word. Bands are good at 80+, close at 55+. | `crates/freespeech/src/pipeline.rs`; `web/app/src/speak/freeSpeech.ts:15` | Free speech is even more lenient than drills. |
| C8 | **Trained and measured on one L1.** All speechocean762 speakers are Mandarin, half are children. The other five launch L1s are not measured. | `ml/reports/p1-mdd.md` | We cannot claim it works for Hindi, Japanese, Korean, Vietnamese or Cantonese speakers. |
| C9 | **Mastery is lenient too.** `SCORE_FAIL = 0`, so a 70 counts as 0.7 mastery. | `crates/engine/src/learner.rs:45` | Even when the score drops, the engine thinks the skill is mostly learnt. |

## 2. What "accurate" means (exit gate)

The gate is measured on the frozen **accent ladder** scorecard (PA-EVAL-1), not on speechocean762 alone. Numbers are per L1 where data exists.

| Metric | Today (estimate) | Gate |
|---|---|---|
| Live stack equals the evaluated stack (same model, classifier, features) | No (C1) | Startup self-test passes, else the service refuses to start |
| Recall of **non-native** phones (accented or wrong; so762 mean expert accuracy < 1.5, plus synthetic and L2-ARCTIC labels) | near 0 live | ≥ 0.75 at precision ≥ 0.70 |
| Recall of **wrong** phones (so762 accuracy < 0.5, L2-ARCTIC substitutions and deletions) | ≤ 0.49 shown | ≥ 0.80 at precision ≥ 0.65, counted **after** the UI's confidence filter |
| False flags on native speech (LibriSpeech test-clean, native TTS voices) | unmeasured | ≤ 3% of phones flagged as wrong, ≤ 8% as accented |
| Off-target audio (different sentence, gibberish, silence, noise, half the sentence) scored as if it were the target | not detected | ≥ 97% caught as `off_target`, `partial` or `no_speech` |
| Overall score separation, accent ladder | unmeasured | Median native ≥ 85, mild accent 60-80, strong accent ≤ 50; no strong-accent clip above 70 |
| Free speech: deliberately mispronounced words the scorer marks good | unmeasured | ≤ 15% |
| **Not too strict:** native clips scored below 80 | unmeasured | ≤ 2% |
| **Not too strict:** mild-accent clips (so762 top-quartile speakers, synthetic 10%) with a wrong verdict on a phone the label calls native or accented | unmeasured | ≤ 5% of those phones |
| **Not too strict:** strong-accent reads of the right sentence rejected as off-target | unmeasured | ≤ 2% |

**Strict, but not too strict.** Every strictness gate above has a matching guard, and thresholds are tuned on both at once: a threshold that meets the recall gate by flagging native speakers or calling an accented-but-intelligible sound "wrong" fails. The intent is that a strong accent always hears about it, a mild accent hears "close" on the few sounds that are off, and a native speaker almost never sees a flag. Accented sounds are reported as "close", not "miss", so stricter detection does not turn into a wall of red crosses. If the two sides cannot both pass, the guard wins and the report says by how much the strictness gate fell short.
| Every L1 with data (zh from so762; hi, ko, vi, zh, ar from L2-ARCTIC, evaluation only) | zh only | No L1 more than 0.10 below the pooled non-native recall |
| Latency | p95 ~340 ms on CPU | p95 ≤ 600 ms with all new checks on |

"Strong accent" is defined by data, not by feel: so762 speakers whose utterance accuracy is in the bottom quartile, L2-ARCTIC speakers with the highest annotated error rate, and synthetic clips with 30% or more L1-typical substitutions.

## 3. Branches and ownership

Ten streams, each in its own worktree and branch `phase5a/<area>`, with no two streams owning the same file. Shared files (root `Cargo.toml`, `Cargo.lock`, `crates/domain`, `proto/`, `openapi/`, `.env.example`, `web/app/src/api/types.ts`, CI) are edited only by the lead, in Wave 0, before anyone fans out.

| ID | Branch | Owns | Starts | Model |
|---|---|---|---|---|
| PA-EVAL-1 | `phase5a/eval` | new `qa/accuracy/`, new `ml/accuracy/`, new subcommand file `crates/scoring/src/accuracy_eval.rs` | Wave 1 | Sonnet |
| PA-ML-1 | `phase5a/parity` | `crates/inference/`, `crates/scoring/src/config.rs`, new `crates/scoring/tests/self_test.rs`, `scripts/prod.sh` | Wave 1 | Sonnet |
| PA-ML-2 | `phase5a/classifier` | `ml/mdd/`, `crates/mdd/` | Wave 1 | Opus |
| PA-ML-3 | `phase5a/recognise` | new `crates/speech/src/recognise.rs`, `crates/speech/src/variants.rs`, `crates/speech/src/align.rs` | Wave 1 | Opus |
| PA-ML-4 | `phase5a/verify` | new crate `crates/verify/` (utterance verification) | Wave 1 | Sonnet |
| PA-ML-5 | `phase5a/acoustic` | `ml/bakeoff/`, new `ml/accent-ensemble/`, `ml/reports/p5a-acoustic.md` | Wave 1 (after D-A.3) | Opus |
| PA-ML-6 | `phase5a/freespeech` | `crates/freespeech/`, `crates/asr/` | Wave 1 | Sonnet |
| PA-SCORE-1 | `phase5a/score` | `crates/scoring/src/scorer.rs`, `crates/scoring/src/service.rs`, `crates/scoring/src/main.rs` | Wave 1 (against fakes), integrates in Wave 2 | Opus |
| PA-FE-1 | `phase5a/ui` | `web/app/src/results/`, `web/app/src/speak/freeSpeech.ts`, `web/app/src/config.ts`, `web/app/src/i18n/` strings for verdicts | Wave 1 | Sonnet |
| PA-ENG-1 | `phase5a/engine` | `crates/engine/`, `content/coach/`, `content/feedback/` | Wave 1 | Sonnet |

How many run at once is D-A.1. With a cap of 4: Wave 1a runs EVAL-1, ML-1, ML-2, ML-3; Wave 1b runs ML-4, SCORE-1, FE-1, ML-6; ENG-1 and ML-5 go in when a slot frees.

## 4. Interfaces (frozen in Wave 0 by the lead)

1. **Three-level phone verdict.** `PhoneScore` gains `level: native | accented | wrong | unjudged`, `p_accented` (probability the phone is not native-like) and `p_wrong` (probability it is not the intended phoneme). The existing `error`, `recognized`, `score_0_100` and `confidence` stay, with `error` set only when `level = wrong`. `accented` maps to the existing "close" verdict in the UI. Added to `crates/domain`, `proto/`, `openapi/` (API 1.5.0-draft.1) and `web/app/src/api/types.ts`.
2. **Utterance check.** `ScoringResult` gains `utterance_check: { status: matched | partial | off_target | no_speech, target_coverage_0_1, recognised_phones?: [string], recognised_text?: string }`. When the status is not `matched`, `words` is empty or carries only the covered words, and `overall_0_100` is 0. The UI shows "That didn't sound like the sentence, try again" instead of a score.
3. **Strictness.** `ScoreRequest.strictness: intelligible | clear | near_native` (default from D-A.2). It moves the decision thresholds only, never the model. Echoed in the result.
4. **Classifier model file v3.** JSON with two heads (`accented`, `wrong`), each with its own isotonic calibrator and a threshold table per strictness, the `feature_source` it was trained on (model file name and sha256) and the feature list. `Classifier::load` refuses a file whose `feature_source` does not match the served acoustic model.
5. **Free recognition output** (PA-ML-3 to PA-SCORE-1): `recognise(&Emission, &PhoneVocab) -> FreeDecode { phones: Vec<(PhoneToken, start_frame, end_frame, posterior)>, path_logprob }`, plus `forced_vs_free(&AlignedUtterance, &FreeDecode) -> Vec<WordEvidence { lr_per_frame, free_phones, insertions }>`.
6. **Verifier** (PA-ML-4 to PA-SCORE-1): `Verifier::check(target_phones, &FreeDecode, samples, Option<AsrResult>) -> UtteranceCheck`. It must run in under 30 ms without Whisper; Whisper is an optional second opinion used only when the phone check is unsure.
7. **Scorecard** (PA-EVAL-1 to everyone): `scoring accuracy-eval --set <manifest> --out scorecard.json` writes every gate metric in section 2, per L1 and per strictness, plus a confusion table. Every stream reports its result as a scorecard diff against `main`.

Wave 0 also checked C1 before any fan-out (done 2026-11-29): INT8 and fp32 give the same verdicts, so `.env` stays on `A.int8.onnx`. Note the lenient label: only 21 of 2,976 phones in those 200 clips count as wrong today, so the three-level label in PA-ML-2 matters more than any serving fix.

## 5. Components

| ID | Component | Done when |
|---|---|---|
| PA-EVAL-1 | **Accent ladder benchmark and scorecard.** Four sources, each with a manifest in `qa/accuracy/`: (a) speechocean762 test with the three-level label (accuracy 2 native, 1 accented, 0 wrong) and speaker-level accent strength; (b) L2-ARCTIC annotated utterances for hi, ko, vi, zh, ar, **evaluation only** (CC BY-NC); (c) **synthetic accents**: Kokoro reads each item from a phone string in which L1-typical substitutions from `content/l1_profiles/*.yaml` are applied at 10%, 30% and 60% of eligible phones, so every error has a known ground truth, across at least 4 voices; (d) **negatives**: native TTS and LibriSpeech (native), the wrong sentence from the bank, shuffled words, half the sentence, gibberish phone strings, silence, room noise, music. Plus the `accuracy-eval` harness and a one-page HTML scorecard. | The scorecard runs on `main` and records today's numbers for every row of section 2. The set is frozen with a sha256 per manifest; a test fails if a frozen manifest changes. |
| PA-ML-1 | **Serving parity.** C1 is ruled out, so this is a guard, not a fix: find why the roadmap's human-label F1 read 0 (P5-ML-2; likely label mapping in that evaluation) and fix it. Add a startup self-test: the service scores 5 committed golden clips (2 native, 3 with known errors) and refuses to start if the verdicts differ from the committed expected ones. `scripts/prod.sh` prints the model and classifier versions it starts. | The served stack's so762 F1 matches the evaluated stack within 0.01. Starting with a mismatched model and classifier exits with a clear error. |
| PA-ML-2 | **Strict classifier v3.** Relabel with the three levels; train two calibrated heads on the same features (an ordinal model is acceptable if it wins); add the synthetic-accent clips from PA-EVAL-1(c) to training, keeping their held-out speakers and voices out; add free-decode evidence from PA-ML-3 as features once available (likelihood ratio, free-phone agreement); tune one threshold table per strictness on train OOF for the section 2 precision targets; train on the served model's features. Per-L1 offsets only where they win on OOF. | The two heads meet the non-native and wrong-phone gates on the so762 test split and on the synthetic set, and pass every "not too strict" guard (native false flags at most 3% / 8%, mild accents rarely called wrong). Report `ml/reports/p5a-classifier.md`. |
| PA-ML-3 | **Free phone recognition and insertion detection.** An unconstrained CTC decode (greedy and a phone-loop beam with a small bigram prior from the lexicon) beside the forced alignment; per word, the forced-vs-free log-likelihood ratio, the free phones and any inserted phones (for example a vowel added after a final consonant, common for ja, ko, vi). Insertions become `error = insertion` phones. | On the synthetic set, inserted vowels are detected with recall ≥ 0.7; free-decode PER on native speech is reported; cost ≤ 15 ms per clip. |
| PA-ML-4 | **Utterance verification.** Decide `matched`, `partial`, `off_target` or `no_speech` from target-vs-free phone edit distance, coverage of target words in time, VAD speech ratio and the forced/free likelihood ratio; call Whisper only in the unsure band. | On the negatives in PA-EVAL-1(d), ≥ 97% caught; on native and accented reads of the right sentence (including strong accents), ≤ 2% wrongly rejected. Strong accents must not be rejected as off-target: this is a separate gate. |
| PA-ML-5 | **Accent-robust acoustic evidence (time-boxed, 1 week).** Compare model A, model B (xlsr-53) and an A+B posterior average on the accent ladder; if B helps, export it to ONNX and hand its features to PA-ML-2. Stop when a second attempt does not move the scorecard. | Report `ml/reports/p5a-acoustic.md` with the scorecard diff and a recommendation (adopt, ensemble, or drop), including latency and memory. |
| PA-ML-6 | **Strict free speech.** Run Whisper with no previous-text conditioning and keep per-token probabilities; compare each Whisper word against the free phone decode of its span (PA-ML-3) and flag words where Whisper's text and the phones disagree; use the v3 classifier and the same bands as drills. | On free-speech reads of the synthetic accent set, ≤ 15% of mispronounced words marked good; the free-speech WER gate from P5-ML-1 does not get worse. |
| PA-SCORE-1 | **Pipeline and score mapping.** Wire interfaces 2-6 into `score_detailed`; replace means with a strict mapping: a phone's score comes from `p_accented` and `p_wrong` (native 90-100, accented 50-85, wrong 0-40); a word takes its worst phone weighted with the mean (`0.7·min + 0.3·mean`); the overall score is the mean of word scores, capped at 55 when any word is wrong (accented-only words are not capped, so a mild accent still lands in 60-80) and at 0 when the utterance check fails. Confidence is recomputed so that a phone is `unjudged` only when the model genuinely does not know (both heads near their threshold), not because it is just above it. All thresholds sit in one config table per strictness. | With fakes in Wave 1; with the real parts in Wave 2. On the scorecard, the score-separation gate passes and p95 latency is ≤ 600 ms. |
| PA-FE-1 | **Truthful results screen.** Show the `accented` level as "close" with its own wording ("understandable, but not quite the English sound"); headline "all clear" only when every judged phone is native and at most 10% are unjudged, otherwise say how many were not judged; show the utterance-check message instead of a score; strictness picker in settings; free-speech bands follow the same levels; the drill "passed" state needs no wrong phone. | Vitest covers every level and the off-target screen; e2e shows a strong-accent fixture result with at least one close or miss; contrast and spelling checks pass. |
| PA-ENG-1 | **Engine and coach follow the stricter scale.** Mastery evidence from the phone levels (native 1.0, accented 0.4, wrong 0.0) rather than `score/100`; a skill is mastered only after native-level evidence on at least two different items; the coach never praises an accented sound; weak-sound ranking counts accented phones. | Engine tests pass with the new evidence mapping; the synthetic learner simulation (`crates/sim`) shows strong-accent learners keep their weak sounds in rotation instead of graduating them. |

## 6. Waves

1. **Wave 0 (lead, about half a day).** Confirm C1 and fix `.env` locally if needed. Freeze interfaces 1-7: domain types, proto, OpenAPI, web types, the v3 model-file schema and the scorecard schema, with fakes for the new fields so every stream compiles. Merge to `phase5a/foundation`; every stream branches from it.
2. **Wave 1 (parallel).** All ten streams. Each opens a PR to `phase5a/foundation` with a scorecard diff in the description. PA-SCORE-1 works against fakes until PA-ML-2, -3 and -4 land.
3. **Wave 2 (integration).** PA-SCORE-1 wires the real parts in; the lead merges on `phase5a/integration` and runs the full scorecard, web checks and cargo tests.
4. **Wave 3 (tune and gate).** Tune thresholds per strictness on the frozen dev half of the ladder, report on the frozen test half once. Richard tests with his own strong-accent recordings (any number, kept local) and the result goes into the report. If a gate fails, the report says which and by how much; there is no loop of retraining after two attempts stop paying off.

## 7. Only Richard can do

- D-A.3: approve downloading L2-ARCTIC (about 9 GB, CC BY-NC, evaluation only) and model B (about 1.3 GB), and up to a day of local training compute.
- Record about 20 items in a strong accent (his own or a consenting friend's), plus 20 read normally, as a personal check set. Kept local, never used for training.
- Later, in P5-QA-1: annotators label benchmark v0 with the three-level guideline (section 8), which replaces the synthetic labels as the final word.

## 8. Changes to other documents (made by this phase)

- `qa/annotation/guidelines.md` v0.2: add the `A` (accented, intelligible) label between `C` and the error labels, so human labels match the three levels. Agreement figures from v0.1 stay valid for the `wrong` level only.
- `docs/01-roadmap-and-phases.md`: Phase 5A row before Phase 5; P5-ML-2 marked as absorbed into PA-ML-1; P6-ML-1's F1 target restated against the two heads.
- `qa/regression/thresholds.yaml`: new gates from section 2 once Wave 3 records them.

## 9. Decisions for Richard

| ID | Question | Recommendation |
|---|---|---|
| D-A.1 | How many agents at once for this phase? | 6 at once (raised from 4 for this phase only), since the streams are file-disjoint and most are Sonnet. |
| D-A.2 | Default strictness for new learners | `clear`: flags accented sounds as "close", keeps "miss" for wrong ones. `intelligible` is offered to beginners in onboarding, `near_native` to advanced learners. |
| D-A.3 | Downloads and compute | Approve L2-ARCTIC (evaluation only) and model B now; PA-ML-5 waits on it, the rest does not. |
| D-A.4 | Off-target audio | Show no score and ask for a retry, rather than a low score. A low score teaches nothing when the learner read the wrong line. |
| D-A.5 | Phase order | Run 5A before the Phase 5 release candidate work that depends on scoring (P5-QA-2 beta); the Phase 5 items that do not touch scoring (store, billing, legal) can run alongside. |
