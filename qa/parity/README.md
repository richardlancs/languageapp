# Serving parity (PA-ML-1)

Two jobs: make it impossible to serve a model and classifier pair we did not evaluate, and explain the
roadmap note "Scorer F1 against human labels reads 0 with `A.int8.onnx`" (P5-ML-2).

## 1. Why "F1 reads 0" (cause found, no scorer bug)

The 0 comes from `crates/freespeech/examples/freespeech_eval.rs` (results in
`qa/benchmark/freespeech/README.md`, "vs human labels"). It is not a label-mapping, threshold or INT8
problem. Three things combine:

1. **A tiny, unrepresentative slice.** The eval takes the first 199 speechocean762 test clips
   (`so762::load(.., "test", n)` keeps file order, so these are the first 10 of 125 speakers). In those
   clips 21 of 2,976 phones (0.7%) are wrong by the expert label (mean accuracy < 0.5). The whole test
   split has 1,412 of 47,369 (3.0%). The human-label comparison is further restricted to words whose
   lexicon phones equal the corpus phones, and (Whisper run) to words the ASR got right and the scorer
   scored: 1,136 phones, which holds only a handful of wrong ones. With about 21 positives in the best
   case and a handful in the Whisper run, "no true positives" is a count of 0, not a measurement.
2. **The read-speech arm of the same eval is not 0 and is not the dev figure either.** With oracle ASR
   and `A.onnx` the same slice gives read-speech F1 0.14 (README table). Re-running the production
   evaluator, `scoring mdd-eval --n 200`, with `A.int8.onnx` gives F1 0.135 (6 of 21 wrong phones
   caught, 62 false flags), and the fp32 model gives 0.132. So the slice, not the model, sets the
   number.
3. **The 0.562 is a different population.** It is `scoring mdd-eval` on all 2,500 test clips
   (`ml/reports/p1-mdd.md`: P 0.483, R 0.671, 947 TP / 1,014 FP / 465 FN). Re-run on 2026-11-29 with `A.int8.onnx` (`MODEL_VERSION=local`, default classifier):
`scoring mdd-eval` on all 2,500 clips gives **F1 0.557** (P 0.485, R 0.654, AUC 0.968, 924 TP / 982 FP /
488 FN, 47,369 phones, 1,412 wrong). That is within 0.006 of 0.562 (fp32), so the INT8 model reproduces the
dev-set figure and P5-ML-2's gate holds.

What it is not: the label mapping (the eval compares corpus ARPAbet phones with the scorer's expected
phones and checks they are equal before counting), the classifier file (the default
`ml/mdd/model/mdd-gbdt-v2.json` was loaded, `model_version` read `local+mdd-gbdt-p1-v2`), the
threshold (unchanged between the runs), or quantisation (plan section 1, C1).

Where to fix, outside this stream's files: `crates/freespeech/examples/freespeech_eval.rs` should
(a) report the number of wrong phones next to every human-label F1 and print "n/a" under 30 positives,
(b) draw clips across speakers instead of the first N, and (c) run on the full split for the F1 row.
`docs/01-roadmap-and-phases.md` P5-ML-2 and `STATUS.md` line 24 can then be closed as "cause documented:
sample too small, scorer config fine". Neither file is owned by this stream.

## 2. What now guards the served stack

* **Self-test at start** (`crates/scoring/src/config.rs`, `self_test`; called from `build_scorer`). The
  five clips in `crates/scoring/tests/golden/clips/` (2 rated fully correct, 3 rated wrong by experts;
  licence and attribution in `tests/golden/README.md`) are scored through the normal path (text plus
  lexicon, L1 `zh`). Native clips must have no flagged phone; error clips must keep at least 80% overlap
  of flagged phone positions with `tests/golden/expected.json` and the utterance score within 4 points.
  The entry is keyed `<model file name>+<classifier version>`, not `MODEL_VERSION`: `.env` sets
  `MODEL_VERSION=local` for every file, so that string cannot tell INT8 from fp32. A pair with no entry
  is refused too ("not evaluated"). `SCORING_SELF_TEST=off` skips it, `record` prints the entry for the
  configured pair.
* **Classifier `feature_source`** (same file, `check_classifier_source`). A v3 classifier declares
  `feature_source: {model_file, sha256[, data_sha256]}`; the served file name and SHA-256 (hashed once per
  process, cached by path, size and mtime, `crates/inference/src/digest.rs`) must equal it, else start-up
  fails before the model is loaded. Today's v2 file has no `feature_source`: the service logs a warning.
  `data_sha256` covers `<model>.data` for the fp32 model, whose weights live outside `A.onnx`.
* **Evidence the INT8/fp32 swap is caught:** on the golden clips the two models differ clearly (flag
  overlap about 0.6 on `069020075`, utterance score 33 against 23 on `014040088`), see
  `crates/scoring/tests/self_test.rs`.
* `scripts/prod.sh up` prints model name and SHA-256, classifier version and `feature_source`, the
  self-test switch and, after start, the self-test line from the scoring log. An empty `MDD_MODEL_PATH`
  now defaults to the committed classifier instead of mounting nothing (which made the service fall back
  to the GOP threshold baseline without saying so; the self-test would now also refuse that).

## 3. Needed from other streams

* PA-ML-2 must write `feature_source` into the v3 classifier (file name and `sha256` of the served
  model, optionally `data_sha256`), and `Classifier::load` may keep its own check; this one runs first.
* Whoever changes verdicts (PA-ML-2, PA-SCORE-1) must regenerate `tests/golden/expected.json` with
  `SCORING_SELF_TEST=record` in the same change, or the service refuses to start by design.
* `infra/docker-compose.prod.yml` does not forward `SCORING_SELF_TEST` to the scoring container (leave
  it unset: on is the default).
* Workspace `cargo clippy -p ... -- -D warnings` currently fails in `crates/domain/src/scoring.rs:284`
  (collapsible `if`, from the Wave 0 foundation commit), which this stream may not edit.
