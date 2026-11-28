# P1-ML-2: mispronunciation classifier, first results

**Status:** measured on 2026-11-27 on an Apple M5 Max. The test-set F1 is **0.503**, up from **0.347** for the Phase 0 GOP threshold. That is still **below the Phase 1 target of 0.65**.

**Evaluation set:** benchmark v0 has no annotations yet, so every number here is on the **speechocean762 test split**, which stands in for it. All so762 speakers are Mandarin L1, and about half are children. The numbers do not cover the other five launch L1s.

**Code:** `ml/mdd/` (see its README for how to reproduce). Model: `ml/mdd/model/mdd-gbdt-v1.json` (1.7 MB, committed). Rust evaluator: `crates/mdd`.

## Setup

* **Label:** a phone is wrong when its mean expert accuracy is below 0.5. This is the Phase 0 definition. Train has 47,076 phones (4.23% wrong), and test has 47,369 phones (2.98% wrong). No utterances were dropped.
* **Features:** `PhoneFeatures` from model A (`wav2vec2-lv-60-espeak-cv-ft`), computed with CTC forced alignment, exactly as in `gop_eval.py`. Derived context features are added on top: expected, previous and next phone, the best competing phone and its margin, the rank of the expected phone, and the L1 prior from `content/l1_profiles/zh.yaml`. There are 57 columns in all.
* **Model:** LightGBM, binary objective, 63 leaves, min_child_samples 100, learning rate 0.05, 145 trees. Isotonic calibration is applied on top.
* **Protocol:** 5-fold CV on train, grouped by speaker. The hyperparameter grid (6 configs), early stopping, calibration and the threshold all come from the out-of-fold (OOF) predictions. The threshold is **0.2945 on calibrated p**, chosen to maximise OOF F1. The final model is refit on all of train, and **test was scored once**.

## Test results (speechocean762 test, 47,369 phones)

| Method | AUC | Precision | Recall | **F1** | False-error rate |
|---|---|---|---|---|---|
| Phase 0: GOP < -7.13 | 0.888 | 0.286 | 0.441 | 0.347 | 3.4% |
| GOP with the threshold re-tuned on all of train (-7.16) | 0.888 | 0.289 | 0.438 | 0.348 | 3.3% |
| **GBDT (this work), p ≥ 0.2945** | **0.941** | **0.440** | **0.588** | **0.503** | **2.3%** |

Average precision is 0.477 for the GBDT. False-error rate means the share of correct phones that get flagged. It is 2.3%, well under the 10% cap in `sections/speech-ai-models.md`.

The Phase 0 baseline reproduces exactly: P 0.286, R 0.441, F1 0.347. The AUC is 0.888 here against 0.904 in `p0-bakeoff.md`, because 62% of phones have GOP exactly 0 (a single peaky CTC frame). The Phase 0 rank formula broke those ties in favour of the wrong phones. Here we use `sklearn.roc_auc_score`, which averages ties.

**Threshold sweep on test** (for information only; the shipped threshold came from train):

| p ≥ | 0.1 | 0.2 | 0.3 | 0.4 | 0.5 | 0.6 |
|---|---|---|---|---|---|---|
| Precision | 0.266 | 0.417 | 0.440 | 0.506 | 0.555 | 0.640 |
| Recall | 0.776 | 0.613 | 0.588 | 0.495 | 0.440 | 0.319 |
| F1 | 0.396 | 0.496 | 0.503 | 0.501 | 0.491 | 0.426 |

The F1 curve is flat between 0.2 and 0.5. Even the best possible test threshold would not reach 0.65, so the gap does not come from the threshold.

### Ablations (OOF on train, the same 5 folds)

| Inputs | OOF AP | OOF F1 |
|---|---|---|
| GOP only | 0.316 | 0.408 |
| expected phone + GOP + 39 mean log posteriors | 0.525 | 0.552 |
| all except context (no prev/next/position/stress) | 0.531 | 0.552 |
| all except the L1 prior (`l1_prior`, `l1_sub_margin`) | 0.543 | 0.556 |
| **all 57 columns (shipped)** | **0.550** | **0.564** |

Most of the gain comes from the full posterior vector and the phone identity. Context and the L1 prior each add a little, about +0.01 F1. The top features by gain are `lp_expected`, `rank_expected`, `margin`, `expected`, `prev`, `best_other` and `next`.

### Calibration (test, isotonic fitted on train OOF)

| p bin | n | mean p | share wrong |
|---|---|---|---|
| 0.0–0.1 | 43,246 | 0.012 | 0.007 |
| 0.1–0.2 | 2,044 | 0.141 | 0.113 |
| 0.2–0.3 | 191 | 0.265 | 0.188 |
| 0.3–0.4 | 507 | 0.334 | 0.258 |
| 0.4–0.5 | 263 | 0.428 | 0.297 |
| 0.5–0.6 | 415 | 0.534 | 0.412 |
| 0.6–0.7 | 309 | 0.642 | 0.531 |
| 0.7–0.8 | 170 | 0.756 | 0.647 |
| 0.8–0.9 | 224 | 0.849 | 0.786 |

The ordering is monotone, but p is about 0.1 too high throughout. The cause is that train has more wrong phones than test (4.2% against 3.0%), and the calibrator learned the train rate. `p_error` should therefore be read as a ranking score with roughly calibrated scale. Recalibrate on benchmark v0 once it exists.

### Per phone (test; sorted by number of wrong phones)

| Phone | n | wrong | P | R | F1 | AUC | GOP-baseline F1 |
|---|---|---|---|---|---|---|---|
| AH | 4437 | 157 | 0.45 | 0.45 | 0.45 | 0.897 | 0.17 |
| T | 3958 | 88 | 0.37 | 0.56 | 0.45 | 0.934 | 0.38 |
| IH | 2927 | 85 | 0.44 | 0.60 | 0.51 | 0.938 | 0.30 |
| EH | 1271 | 71 | 0.48 | 0.62 | 0.54 | 0.927 | 0.31 |
| N | 3012 | 71 | 0.38 | 0.55 | 0.45 | 0.904 | 0.42 |
| S | 2157 | 62 | 0.65 | 0.71 | 0.68 | 0.959 | 0.63 |
| AY | 1228 | 60 | 0.68 | 0.83 | 0.75 | 0.983 | 0.43 |
| EY | 800 | 57 | 0.43 | 0.61 | 0.50 | 0.932 | 0.45 |
| D | 1866 | 56 | 0.40 | 0.50 | 0.44 | 0.900 | 0.39 |
| L | 1858 | 56 | 0.29 | 0.36 | 0.32 | 0.875 | 0.24 |
| IY | 1868 | 53 | 0.50 | 0.66 | 0.57 | 0.965 | 0.50 |
| R | 1200 | 45 | 0.25 | 0.40 | 0.31 | 0.852 | 0.29 |
| Z | 1297 | 43 | 0.49 | 0.84 | 0.62 | 0.957 | 0.62 |
| M | 1464 | 40 | 0.43 | 0.57 | 0.49 | 0.941 | 0.50 |
| ER | 695 | 39 | 0.33 | 0.54 | 0.41 | 0.897 | 0.17 |
| AE | 1465 | 36 | 0.48 | 0.67 | 0.56 | 0.967 | 0.29 |
| DH | 1495 | 36 | 0.44 | 0.39 | 0.41 | 0.968 | 0.26 |
| AO | 750 | 35 | 0.49 | 0.71 | 0.58 | 0.962 | 0.40 |
| UH | 563 | 32 | 0.61 | 0.59 | 0.60 | 0.954 | 0.60 |
| OW | 782 | 26 | 0.29 | 0.54 | 0.37 | 0.927 | 0.18 |
| W | 1562 | 26 | 0.44 | 0.65 | 0.52 | 0.989 | 0.48 |
| K | 1429 | 25 | 0.50 | 0.76 | 0.60 | 0.987 | 0.51 |
| HH | 1081 | 24 | 0.54 | 0.79 | 0.64 | 0.966 | 0.62 |
| NG | 565 | 24 | 0.38 | 0.62 | 0.48 | 0.910 | 0.47 |
| F | 855 | 20 | 0.76 | 0.65 | 0.70 | 0.896 | 0.65 |
| SH | 346 | 19 | 0.48 | 0.68 | 0.57 | 0.969 | 0.56 |
| TH | 348 | 19 | 0.47 | 0.74 | 0.57 | 0.922 | 0.24 |
| UW | 1409 | 18 | 0.30 | 0.50 | 0.37 | 0.965 | 0.25 |
| AW | 352 | 17 | 0.40 | 0.35 | 0.38 | 0.918 | 0.32 |
| AA | 416 | 16 | 0.88 | 0.44 | 0.58 | 0.947 | 0.43 |
| V | 810 | 12 | 0.10 | 0.25 | 0.14 | 0.899 | 0.23 |
| P | 690 | 11 | 0.41 | 0.82 | 0.55 | 0.977 | 0.67 |
| G | 543 | 9 | 0.70 | 0.78 | 0.74 | 0.956 | 0.88 |
| CH | 181 | 6 | 0.46 | 1.00 | 0.63 | 0.990 | 0.75 |
| JH | 179 | 5 | 0.50 | 0.80 | 0.62 | 0.974 | 0.55 |
| Y | 625 | 5 | 0.43 | 0.60 | 0.50 | 0.993 | 0.36 |
| B | 846 | 4 | 0.50 | 0.75 | 0.60 | 0.995 | 0.75 |
| ZH | 19 | 3 | 0.43 | 1.00 | 0.60 | 0.948 | 0.57 |
| OY | 20 | 1 | 1.00 | 1.00 | 1.00 | 1.000 | 0.00 |

The largest gains over GOP are on vowels, especially reduced ones: AH 0.17 to 0.45, ER 0.17 to 0.41, AE 0.29 to 0.56, TH 0.24 to 0.57. The weakest phones are L, R, V and OW/UW. Phones with fewer than about 20 wrong examples have very noisy per-phone numbers.

### Diagnosis

Of the 1,888 phones flagged on test, the rule in `crates/mdd/src/lib.rs` labels 1,463 as substitutions, 414 as deletions and 11 as distortions. The deletions are the cases where no English phone has a posterior of at least 0.01. The most frequent recognised substitutions are EH→IY, AH→EY, EY→AE, M→N, AH→IH and L→N. speechocean762 does not record which phone was actually produced, so **diagnosis accuracy is not measured**. It needs L2-ARCTIC (licence pending) or benchmark v0. The low distortion count is expected: so762's score of 1 ("heavy accent") is mostly above the 0.5 label cut-off.

## Step 3: stronger acoustic signals (not adopted)

Each option was compared with the GBDT on the same validation phones (train only):

| Approach | Validation | AP | F1 (best threshold) | GBDT on the same phones |
|---|---|---|---|---|
| MLP on model A hidden layer 12, mean-pooled per phone, plus the 57 features | 5-fold OOF | 0.486 | 0.521 | AP 0.550 / F1 0.564 |
| same, layer 18 | 5-fold OOF | 0.492 | 0.518 | AP 0.550 / F1 0.564 |
| same, layer 24 | 5-fold OOF | 0.498 | 0.513 | AP 0.550 / F1 0.564 |
| average of the layer-18 MLP and the GBDT | 5-fold OOF | 0.573 | 0.572 | AP 0.550 / F1 0.564 |
| Fine-tune the top 4 transformer layers of model A plus a per-phone head (MPS), lr 2e-5 | fold 0 | 0.525 (epoch 1, then overfits: 0.46–0.49) | 0.540 | AP 0.542 / F1 0.544 |
| same, lr 5e-6 | fold 0 | 0.525 (epoch 1, then 0.50–0.52) | 0.544 | AP 0.542 / F1 0.544 |

None of these beat the GBDT by a margin worth the pipeline change. The best, the MLP-plus-GBDT average, gains only +0.008 OOF F1. Adopting any of them would need a **scoring-pipeline change**: the ONNX export of model A would have to output a hidden layer, and `crates/scoring` would have to pool it per phone. That is recorded as a change request, not done. The fine-tuning runs used about 15 (cache plus about 5 min per run) minutes of MPS time, well inside the 2-hour bound.

## Rust parity

`crates/mdd/tests/parity.rs` loads the committed model with `Classifier::load` and scores 300 so762 test phones from `crates/mdd/tests/fixtures/parity.json` (192 KB). The fixture has 100 wrong and 200 correct phones; 75 rows use the `ja` or `ko` map or no L1 (union map). On these rows, the maximum difference against Python is 1.3e-15 in raw score and 2.9e-8 in calibrated p, and every flag decision agrees.

## Honest status against the target

* **F1 is 0.503 against a target of ≥ 0.65.** That is +0.156 over Phase 0, but **not met**.
* The threshold sweep shows the gap is not a threshold problem. Within this feature family, every variant tried lands at OOF F1 0.55–0.57: GOP, posterior vectors, context, L1 priors, pooled hidden states, and top-layer fine-tuning.
* Part of the gap may be label noise. Published work on speechocean762 mostly reports phone-score correlation (around 0.6 for GOP-feature transformers such as GOPT; not re-verified here), not a binary F1, so there is no direct reference point for 0.65. The 0.5 cut on an average of 5 experts leaves many borderline phones. We have no measurement of the inter-annotator ceiling for this binary label.
* **Likely next steps, in order:**
  1. Measure on benchmark v0 once it is annotated. That is the actual gate, and its label definition differs.
  2. Add L1-variant expansion in alignment, as planned, so substitutions are aligned to the variant and are not forced onto the canonical phone.
  3. Train an end-to-end MDD head with a CTC phone-recognition objective (Phase 2 P2-ML-2), with more L2 data such as L2-ARCTIC, if its licence allows.
  4. Recalibrate on the target distribution.
