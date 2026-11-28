# P1-ML-2: mispronunciation classifier

**Status (shipped, measured 2026-11-27 on an Apple M5 Max):** the Rust scoring pipeline (`scoring mdd-eval`, model `A.onnx+mdd-gbdt-p1-v2`) gets **F1 0.562 on the speechocean762 test split** (P 0.483, R 0.671, AUC 0.968). The Phase 0 GOP threshold gets 0.347 and the first GBDT (v1) gets 0.503. That is **still below the Phase 1 target of 0.65**.

**Evaluation set:** benchmark v0 has no annotations yet, so every number here is on the **speechocean762 test split**, which stands in for it. All so762 speakers are Mandarin L1, and about half are children. The numbers do not cover the other five launch L1s.

**Code:** `ml/mdd/` (see its README for how to reproduce). Shipped model: `ml/mdd/model/mdd-gbdt-v2.json` (0.8 MB, committed). It is evaluated in pure Rust by `crates/mdd`. The segment features are computed by `crates/speech/src/variants.rs`.

## Final numbers: the Rust pipeline end to end (speechocean762 test, 2,500 clips, 47,369 phones)

Each clip is scored by the Rust service code path against its corpus phones: ONNX model A, then CTC alignment, GOP and segment features, then the classifier. The verdicts are compared with the expert labels (wrong = mean accuracy < 0.5). The thresholds were all chosen on train. No clip was skipped.

| Classifier (`model_version`) | AUC | Precision | Recall | **F1** | False-error rate | TP / FP / FN |
|---|---|---|---|---|---|---|
| `A.onnx+mdd-threshold-p0` (GOP < -7.13) | 0.888 | 0.286 | 0.441 | 0.347 | 3.4% | 622 / 1551 / 790 |
| `A.onnx+mdd-gbdt-p1-v1` (57 features) | 0.941 | 0.440 | 0.588 | 0.503 | 2.3% | 830 / 1058 / 582 |
| **`A.onnx+mdd-gbdt-p1-v2` (76 features, shipped)** | **0.968** | **0.483** | **0.671** | **0.562** | **2.2%** | 947 / 1014 / 465 |

The Rust confusion counts are **identical** to the Python evaluation of the same models (`train.py` test numbers) for all three rows.

**Threshold sweep of v2 on test** (for information only; the shipped threshold is 0.3045, chosen on train OOF):

| p ≥ | 0.1 | 0.2 | 0.3 | 0.4 | 0.5 | 0.6 |
|---|---|---|---|---|---|---|
| Precision | 0.297 | 0.407 | 0.483 | 0.518 | 0.595 | 0.631 |
| Recall | 0.870 | 0.752 | 0.671 | 0.609 | 0.512 | 0.485 |
| F1 | 0.442 | 0.528 | 0.562 | 0.560 | 0.550 | 0.549 |

**What v2 adds** (selected on train out-of-fold (OOF) predictions only; definitions in `ml/mdd/README.md`):

| Input set (5-fold OOF on train) | OOF AP | OOF F1 |
|---|---|---|
| v1: 57 per-phone columns | 0.550 | 0.564 |
| + segment / local variant re-alignment (deletion delta, best substitution delta and phone, blank mean, window peak) | 0.572 | 0.571 |
| + previous / next phone context | 0.616 | 0.599 |
| + word context (min / mean of lp_expected, min margin, max sub_delta) | 0.625 | 0.608 |
| + utterance means = **v2 as shipped** (`train.py --v2`: 15 leaves, 286 trees) | 0.645 | 0.620 |

Rows 2–4 are exploratory runs (`exp_seg.py`, `exp_ctx.py`) whose columns differ slightly from the final ones. For example, row 3 uses only the neighbours' lp_expected and margin. The last row is the final feature set, through the same grid and protocol as v1.

Ideas tried and **not adopted**, because they did not win on validation:
* **Per-phone thresholds:** OOF F1 0.534–0.556 against 0.560 for one global threshold, under cross-validated threshold selection.
* **The L1-only variant delta (`l1_delta`):** OOF AP 0.546 against 0.550 without it.
* **±2-phone neighbours:** AP +0.003 but F1 -0.006, so they were dropped to keep the model smaller.

**About the L1-variant expansion:** the local re-alignment tries every other phone as the variant, not only the `zh.yaml` substitutes. The general version is what helped; the L1-restricted one did not.

**Feature parity, Rust against Python** on the first 50 so762 test clips (898 phones). Both sides run the same `A.onnx` and are compared with `ml/mdd/rust_parity.py`, which the gated test `real_model_mdd_feature_parity` also runs:

| Quantity | Max abs diff (Rust vs Python on ONNX) | Rust vs PyTorch training backend |
|---|---|---|
| gop | 8.6e-5 | 1.1e-3 |
| mean_log_posteriors (39) | 1.4e-4 | 2.1e-3 |
| deletion_delta / sub_delta | 3.7e-4 / 4.8e-4 | 8.0e-3 / 9.9e-3 |
| blank_mean / window_expected_peak | 3.0e-4 / 1.1e-4 | 6.5e-3 / 1.5e-3 |
| frames, start_frame, duration_ms, index_in_word, word_len, expected/prev/next, stress, sub_best | exact | exact |
| p_error | 3.0e-8 | 3.0e-8 |
| flag decisions | 0 mismatches | 0 mismatches |

The Rust feature code matched the documented definitions on first comparison, so no fixes were needed. The remaining differences come from float32 summation order and input normalisation (f64 in Rust, f32 in the Hugging Face processor). They are far too small to move a tree split on these clips. The evaluator itself agrees with Python to about 2e-15 on raw score (`crates/mdd/tests/parity.rs`, 300 v1 rows and 24 whole utterances for v2).

**Latency impact** (500 so762 test clips, mean 3.6 s of audio, CPU with 4 ONNX threads, `scoring mdd-eval`):

| Classifier | align + GOP + segment + classify p50 / p95 | whole `score()` p50 / p95 |
|---|---|---|
| GOP threshold | 0.03 / 0.06 ms | 186 / 289 ms |
| v1 | 0.30 / 0.50 ms | 188–194 / 289–307 ms |
| v2 | 0.73–0.79 / 1.2–1.4 ms | 216–239 ms / 336–667 ms (two runs) |

The classifier part of v2, including the 43 local re-alignments per phone, costs **under 1.5 ms per clip**. The whole-`score()` times are dominated by ONNX inference, and they varied by tens of ms between back-to-back runs of the same model. So the v1-to-v2 difference in that column is run-to-run noise, not cost.

**Diagnosis (v2, test):** 1,961 phones flagged: 1,113 substitutions, 818 deletions and 30 distortions. 727 of the 818 deletions come from the local re-alignment rule: removing the phone fits the frames better than any variant does. The most common substitutions are EH→IY, AH→IH, AH→EY, EY→IY and HH→SH. Diagnosis accuracy is still **not measured**, because so762 has no record of which phone was actually produced.

**Per phone (v2, test; sorted by number of wrong phones):**

| Phone | n | wrong | P | R | F1 | AUC | v1 F1 | GOP-baseline F1 |
|---|---|---|---|---|---|---|---|---|
| AH | 4437 | 157 | 0.45 | 0.57 | 0.50 | 0.943 | 0.45 | 0.17 |
| T | 3958 | 88 | 0.46 | 0.69 | 0.55 | 0.974 | 0.45 | 0.38 |
| IH | 2927 | 85 | 0.50 | 0.72 | 0.59 | 0.974 | 0.51 | 0.30 |
| EH | 1271 | 71 | 0.49 | 0.68 | 0.57 | 0.940 | 0.54 | 0.31 |
| N | 3012 | 71 | 0.48 | 0.66 | 0.56 | 0.981 | 0.45 | 0.42 |
| S | 2157 | 62 | 0.68 | 0.76 | 0.72 | 0.985 | 0.68 | 0.63 |
| AY | 1228 | 60 | 0.63 | 0.87 | 0.73 | 0.988 | 0.75 | 0.43 |
| EY | 800 | 57 | 0.50 | 0.61 | 0.55 | 0.947 | 0.50 | 0.45 |
| D | 1866 | 56 | 0.47 | 0.61 | 0.53 | 0.964 | 0.44 | 0.39 |
| L | 1858 | 56 | 0.36 | 0.50 | 0.42 | 0.942 | 0.32 | 0.24 |
| IY | 1868 | 53 | 0.54 | 0.77 | 0.64 | 0.985 | 0.57 | 0.50 |
| R | 1200 | 45 | 0.33 | 0.64 | 0.44 | 0.941 | 0.31 | 0.29 |
| Z | 1297 | 43 | 0.49 | 0.81 | 0.61 | 0.970 | 0.62 | 0.62 |
| M | 1464 | 40 | 0.53 | 0.68 | 0.59 | 0.976 | 0.49 | 0.50 |
| ER | 695 | 39 | 0.39 | 0.69 | 0.50 | 0.934 | 0.41 | 0.17 |
| AE | 1465 | 36 | 0.46 | 0.58 | 0.51 | 0.954 | 0.56 | 0.29 |
| DH | 1495 | 36 | 0.50 | 0.44 | 0.47 | 0.969 | 0.41 | 0.26 |
| AO | 750 | 35 | 0.49 | 0.86 | 0.62 | 0.980 | 0.58 | 0.40 |
| UH | 563 | 32 | 0.65 | 0.62 | 0.63 | 0.967 | 0.60 | 0.60 |
| OW | 782 | 26 | 0.33 | 0.65 | 0.44 | 0.952 | 0.37 | 0.18 |
| W | 1562 | 26 | 0.50 | 0.77 | 0.61 | 0.986 | 0.52 | 0.48 |
| K | 1429 | 25 | 0.61 | 0.80 | 0.69 | 0.990 | 0.60 | 0.51 |
| HH | 1081 | 24 | 0.63 | 0.79 | 0.70 | 0.984 | 0.64 | 0.62 |
| NG | 565 | 24 | 0.44 | 0.67 | 0.53 | 0.946 | 0.48 | 0.47 |
| F | 855 | 20 | 0.70 | 0.70 | 0.70 | 0.915 | 0.70 | 0.65 |
| SH | 346 | 19 | 0.71 | 0.63 | 0.67 | 0.991 | 0.57 | 0.56 |
| TH | 348 | 19 | 0.38 | 0.53 | 0.44 | 0.920 | 0.57 | 0.24 |
| UW | 1409 | 18 | 0.37 | 0.61 | 0.46 | 0.929 | 0.37 | 0.25 |
| AW | 352 | 17 | 0.56 | 0.59 | 0.57 | 0.966 | 0.38 | 0.32 |
| AA | 416 | 16 | 0.50 | 0.50 | 0.50 | 0.981 | 0.58 | 0.43 |
| V | 810 | 12 | 0.23 | 0.50 | 0.32 | 0.948 | 0.14 | 0.23 |
| P | 690 | 11 | 0.38 | 0.73 | 0.50 | 0.991 | 0.55 | 0.67 |
| G | 543 | 9 | 0.75 | 0.67 | 0.71 | 0.994 | 0.74 | 0.88 |
| CH | 181 | 6 | 0.43 | 1.00 | 0.60 | 0.993 | 0.63 | 0.75 |
| JH | 179 | 5 | 0.57 | 0.80 | 0.67 | 0.990 | 0.62 | 0.55 |
| Y | 625 | 5 | 0.50 | 0.80 | 0.62 | 0.995 | 0.50 | 0.36 |
| B | 846 | 4 | 0.57 | 1.00 | 0.73 | 0.999 | 0.60 | 0.75 |
| ZH | 19 | 3 | 0.50 | 1.00 | 0.67 | 1.000 | 0.60 | 0.57 |
| OY | 20 | 1 | 0.33 | 1.00 | 0.50 | 1.000 | 1.00 | 0.00 |

**Calibration (v2, test; isotonic fitted on train OOF):**

| p bin | n | mean p | share wrong |
|---|---|---|---|
| 0.0–0.1 | 43,229 | 0.007 | 0.004 |
| 0.1–0.2 | 1,531 | 0.148 | 0.108 |
| 0.2–0.3 | 648 | 0.241 | 0.177 |
| 0.3–0.4 | 300 | 0.325 | 0.290 |
| 0.4–0.5 | 445 | 0.410 | 0.308 |
| 0.5–0.6 | 130 | 0.501 | 0.292 |
| 0.6–0.7 | 626 | 0.632 | 0.506 |
| 0.7–0.8 | 170 | 0.763 | 0.706 |
| 0.8–0.9 | 214 | 0.849 | 0.846 |
| 0.9–1.0 | 76 | 0.950 | 0.882 |

As with v1, p reads a little high on test, because train has more wrong phones than test. The ordering is monotone except in the 0.4–0.6 bins, where there are few phones.

---

The rest of this report covers the first round (v1) and is kept for reference.

## v1 setup

* **Label:** a phone is wrong when its mean expert accuracy is below 0.5. This is the Phase 0 definition. Train has 47,076 phones (4.23% wrong), and test has 47,369 phones (2.98% wrong). No utterances were dropped.
* **Features:** `PhoneFeatures` from model A (`wav2vec2-lv-60-espeak-cv-ft`), computed with CTC forced alignment, exactly as in `gop_eval.py`. Derived context features are added on top: expected, previous and next phone, the best competing phone and its margin, the rank of the expected phone, and the L1 prior from `content/l1_profiles/zh.yaml`. There are 57 columns in all.
* **Model:** LightGBM, binary objective, 63 leaves, min_child_samples 100, learning rate 0.05, 145 trees. Isotonic calibration is applied on top.
* **Protocol:** 5-fold CV on train, grouped by speaker. The hyperparameter grid (6 configs), early stopping, calibration and the threshold all come from the out-of-fold (OOF) predictions. The threshold is **0.2945 on calibrated p**, chosen to maximise OOF F1. The final model is refit on all of train, and **test was scored once**.

## v1 test results (Python; the Rust numbers above are identical)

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

* **The shipped Rust number is F1 0.562 on so762 test.** That is +0.215 over Phase 0 and +0.059 over v1, but **below the ≥ 0.65 target, which is not met**.
* On validation the model reaches OOF F1 0.62 on train. Test is lower (0.56), and the difference is consistent with test's lower error rate: 3.0% of test phones are wrong against 4.2% of train phones, so precision drops at the same threshold.
* The F1 curve on test is flat between thresholds 0.3 and 0.6 (0.55–0.56). A better threshold would not close the gap.
* What helped was utterance context (neighbours, word, utterance) and local variant re-alignment. The acoustic per-phone signal itself plateaued at OOF F1 of about 0.56–0.57 across everything we tried: GOP, posterior vectors, pooled hidden states and top-layer fine-tuning.
* **Caveat on context features:** so762 experts scored phones within words and sentences, and errors cluster within words. Part of the context gain may therefore be specific to this label. Benchmark v0 must confirm it.
* Part of the gap may also be label noise. The 0.5 cut on an average of 5 experts leaves many borderline phones, and the inter-annotator ceiling for this binary label is not measured.
* **Likely next steps, in order:**
  1. Measure on benchmark v0 once it is annotated. That is the actual gate, and its label definition differs.
  2. Train an end-to-end MDD head with a CTC phone-recognition objective (Phase 2 P2-ML-2), with more L2 data such as L2-ARCTIC, if its licence allows.
  3. Train the classifier on ONNX-extracted features, so training and serving share one backend. Today it trains on PyTorch features, which differ by about 1e-3 to 1e-2.
  4. Recalibrate on the target distribution.
