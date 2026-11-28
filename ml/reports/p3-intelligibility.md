# P3-ML-2: intelligibility score

**Status (measured 2026-11-28 on an Apple M5 Max):** the shipped model `intel-v0.1.0-so762` gets **Pearson r 0.734
(95% CI 0.666 to 0.786) with the speechocean762 human `total` score on the official test split**, and r 0.706
(0.631 to 0.762) with `accuracy`. That passes the **proxy** target of r >= 0.7. The point estimate passes, but the
lower CI bound does not.
**The roadmap gate (r >= 0.7 with a listener panel) is still open.** No panel has been run, and this proxy is not
intelligibility (see "What the proxy measures"). The panel protocol is in `qa/listener-panel/`.

**Code:** `ml/intelligibility/` (fit, calibration, export), `crates/intelligibility` (features and the
pure-Rust evaluator). Model file: `ml/intelligibility/model/intel-v0.1.0-so762.json` (6 KB, committed, embedded in
the crate as `IntelligibilityModel::shipped()`). Numbers: `qa/benchmark/intelligibility/so762_test.json`.

## Pipeline

1. **Rust features.** `so762_dump` (an example in `crates/intelligibility`) scores all 5,000 so762 clips with the
   production read-speech `Scorer`. It uses `A.onnx`, the v2 MDD classifier and prosody v1, scores against the
   corpus phones, and sets `l1 = zh`. No clip failed. `so762_features` turns each `ScoringResult` into
   `IntelligibilityFeatures` with `features_from_read`. Free speech goes through `features_from_free`, which uses
   the same definitions (`crates/intelligibility/src/features.rs`). Training therefore sees exactly the numbers
   the service computes.
2. **Model.** The model has 8 scaled inputs: phone accuracy, functional-load-weighted error load, word accuracy,
   stress accuracy, prosody/100, words-per-minute/100, pause ratio and SNR/10. It adds hinge terms at the train
   quartiles. Each input is clamped to its 0.5 to 99.5 percentile range on train, and missing optional inputs get
   the train median. The fit is a **sign-constrained ridge** (bounded least squares), so the score can never drop
   when a pronunciation input improves. The Rust test `shipped_model_is_monotone_in_pronunciation` checks this.
   This is followed by **isotonic calibration** to the 0-100 scale.
3. **Protocol.** Only so762 train is used. The model uses 5 speaker-grouped folds (GroupKFold). The folds choose
   the ridge penalty (alpha 10; r is flat between 0.01 and 30) and give out-of-fold raw scores for every train
   clip. The isotonic curve is fitted on those out-of-fold scores, so each clip is held out from the model that
   scored it. The interval width (`residual_sd` 9.1 points) comes from the same scores. The final additive model
   is then refit on all of train. **Test was used once**, for this report.
4. **Target.** `total` (0-10) x 10. `accuracy`, `fluency` and `prosodic` are reported against the same score.
   No separate model was fitted for them.

## Results (so762 test, 2,500 clips, 125 speakers; CIs: 2,000 speaker-resampled bootstraps)

| Target | Pearson r [95% CI] | Spearman [95% CI] | MAE (points) |
|---|---|---|---|
| **total** | **0.734** [0.666, 0.786] | 0.641 [0.564, 0.704] | 7.8 |
| accuracy | 0.706 [0.631, 0.762] | 0.601 [0.518, 0.670] | 8.8 |
| fluency | 0.733 | 0.670 | |
| prosodic | 0.717 | 0.656 | |

* Speaker level (each speaker's mean over 20 clips vs their mean `total`): r **0.907**. The score is much
  better at ranking learners than at ranking single sentences.
* 80% interval coverage on test: 78.0%, against a nominal 80%.
* Train OOF after calibration: r 0.839. The gap to test (0.734) is mostly **feature leakage**, not model
  overfitting. The MDD classifier that makes the phone verdicts was trained on so762 train phones, so phone
  accuracy is cleaner on train than on test. The model may therefore lean too heavily on phone accuracy. The fix
  is to recompute train features with out-of-fold MDD verdicts. That needs a per-fold classifier in the Rust
  dump, and it is not done.

**Bias by speaker level** (test speakers split into thirds by their mean human `total`):

| Level | Speakers | Human mean | Predicted mean | Bias | r within level |
|---|---|---|---|---|---|
| low | 42 | 57.6 | 63.1 | **+5.5** | 0.67 |
| mid | 39 | 76.4 | 75.6 | -0.8 | 0.27 |
| high | 44 | 83.6 | 80.0 | **-3.6** | 0.21 |

The score is pulled towards the middle: weak speakers are over-scored and strong speakers under-scored. Within the
top two thirds it barely separates speakers.
**By age:** children (12 and under, 1,040 clips) get r 0.59 and bias -1.0. Teens and adults (1,460 clips) get
r 0.80 and bias +1.2. Children are harder, which matches the MDD report.

**Single inputs on test** (r with `total`): phone accuracy 0.65, error load -0.64, word accuracy 0.53, speech rate
0.49, pause ratio -0.45, prosody 0.11, SNR 0.07.

**Fitted weights:** the model is driven by phone accuracy (91 points per unit), speech rate (a concave shape:
positive slope, flattening above about 117 wpm) and pause ratio (a steep penalty above 0.32). Prosody adds a little.
Error load and word accuracy end at 0: they are collinear with phone accuracy and were held at the sign bound.
Stress accuracy is **constant on so762**: 1,481 train clips have 1.0, and the other 1,018 have no polysyllable with
a stress verdict. The model therefore learned nothing about stress. A stress weight has to come from the listener
panel.

## Experiments (train-only selection; test shown for the record)

| Model | Train OOF r | Test r total | Test r accuracy |
|---|---|---|---|
| **A. shipped: 8 inputs, sign-constrained ridge + hinges + isotonic** | 0.814 raw / 0.839 cal. | **0.734** | **0.706** |
| B. same 8 inputs, monotone GBDT (HistGradientBoosting) + isotonic | 0.832 | 0.732 | 0.715 |
| C1. extended features, ridge + isotonic | 0.864 | 0.772 | 0.758 |
| C2. extended features, GBDT + isotonic | 0.861 | 0.771 | 0.757 |

C adds features read from the full `ScoringResult`: phone p_error mean, 90th percentile and max, the share of
phones with p_error > 0.5, GOP mean, 10th percentile and min, word score mean, min and 25th percentile, phones per
second and words per second, utterance span, rhythm score and nPVI, the prosody score, `overall_0_100` and SNR. On
the same train-only protocol, C beats A by about **+0.04 r**. It cannot ship yet, because `score(&features)`
takes the frozen `IntelligibilityFeatures`, and those have no p_error or GOP statistics (see the change request).
The GBDT is no better than the ridge, so the small additive model stays.
Reproduce with `experiments.py`.

## What the proxy measures, and what it does not

* **so762 `total` is an expert pronunciation-quality rating, not intelligibility.** Five experts gave scores from
  0 to 10 to children and adults reading short scripted sentences, with the text in front of them. Intelligibility
  is whether a listener who does **not** know the text recovers the words. A rater who knows the sentence can
  "hear" words that a naive listener would miss. The rating also mixes in accent and fluency, and a strong accent
  can be perfectly intelligible. A correlation with `total` is evidence that the score tracks pronunciation
  quality. It is not evidence that the score predicts transcription accuracy or listener effort.
* **Read speech only.** so762 has no spontaneous speech. In free speech, ASR errors and unscored regions
  (`scored_ratio`) change what the features see. The free-speech path reuses the read-speech weights untested.
* **Mandarin L1 only**, and about 40% children. The other five launch L1s have different error profiles. The
  functional-load weighting (`content/skills.yaml`, provisional) cannot be validated here: the fitted weight on
  error load is 0.
* **Range.** so762 totals cluster between 6 and 9 out of 10. The low end, where intelligibility actually breaks
  down, is thin, so the calibration curve is least trustworthy there.
* Labels are integers, and different experts rated different clips. Human-human agreement on so762 `total` caps
  the achievable r somewhere near the 0.7 to 0.8 range reported in the literature. 0.73 is therefore close to
  the label ceiling, not to the truth.

The score is labelled `calibration: so762_proxy` everywhere it appears, and the UI copy should not call it a
listener-validated number until the panel passes.

## Rust and Python parity

* `crates/intelligibility/tests/parity.rs` covers 60 fixture rows from `fit.py`: 50 spread over the score range
  plus 10 with missing stress or prosody. Max |raw diff| is 1.5e-5, and max |calibrated diff| is 5.0e-5
  (tolerance 1e-3).
* End to end on all 2,500 test clips (Rust `so762_features --model` vs `fit.py` predictions): max |raw diff| is
  2.3e-5, max |calibrated diff| is 8.6e-4, and the rounded `score_0_100` matched on every clip.

## Reproduce

```sh
ML=/Users/richardlan/languageapp-phase0-speech-ai/ml; PY=$ML/.venv312/bin/python
export MODEL_PATH=$ML/models/A.onnx LEXICON_PATH=$ML/data/cmudict.dict INFERENCE_THREADS=2
cargo build --release -p clearspeak-intelligibility --examples
O=ml/intelligibility/out; mkdir -p $O
for s in train test; do for k in 0 1 2 3; do   # about 20 min for all 5,000 clips with 8 processes
  ./target/release/examples/so762_dump --data $ML/data/speechocean762 --split $s --shard $k/4 --out $O/res_${s}_$k.jsonl &
done; done; wait
for s in train test; do ./target/release/examples/so762_features --out $O/feat_$s.jsonl $O/res_${s}_*.jsonl; done
(cd ml/intelligibility && $PY fit.py && $PY experiments.py)   # writes the model, fixture, summary
./target/release/examples/so762_features --model ml/intelligibility/model/intel-v0.1.0-so762.json \
  --out $O/rust_scored_test.jsonl $O/res_test_*.jsonl              # end-to-end parity input
cargo test -p clearspeak-intelligibility
```

The fit is deterministic. A rerun on the same dumps gives the same model file.

## Open

* Listener panel (`qa/listener-panel/`): a person runs it, then `analyze.py fit` recalibrates and switches
  `calibration` to `listener_panel`.
* Out-of-fold MDD verdicts for the train features (leakage, above).
* Extended features (+0.04 r) need new `IntelligibilityFeatures` fields.
* Validate on free speech and on other L1s once data exists.
