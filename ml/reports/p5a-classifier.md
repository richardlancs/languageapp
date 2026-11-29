# PA-ML-2: strict two-head classifier (v3)

**Status (2026-11-29, Apple M5 Max, CPU):** model `ml/mdd/model/mdd-gbdt-v3.json` (`mdd-gbdt-p5a-v3`, interface 4, 1.7 MB) is trained on features from the served model `A.int8.onnx` and loads in `crates/mdd` (Rust/Python parity to 3e-8). **Every "not too strict" guard passes with a wide margin. None of the four section-2 classifier gates passes at any strictness on the speechocean762 test split.** At the default `clear`, non-native recall is 0.49 against a gate of 0.75, and wrong recall is 0.61 against 0.80. The guards did not cause the shortfall: they are nowhere near binding. The limit is how well these features rank phones, with OOF average precision about 0.67 for both heads. Four training attempts moved OOF AP by 0.01 or less, so retraining stopped there (see "Attempts").

The synthetic-accent set (PA-EVAL-1) and the free-decode features (PA-ML-3) are not in yet. The gates are meant to be measured on the accent ladder, so the numbers below are a so762-only reading.

## Setup

* **Label (three levels):** mean so762 expert phone accuracy (0 to 2): **native** at 1.5 or above, **accented** from 0.5 up to 1.5, **wrong** below 0.5. Train has 47,076 phones (91.6% native, 4.2% accented, 4.2% wrong). Test has 47,369 phones (93.1%, 3.9%, 3.0%). Note: section 2 says non-native means "accuracy < 2". The brief uses < 1.5, which is what is trained here. Under < 2, 19% of phones would count as non-native, most of them a single expert giving 1.
* **Features:** the v2 input (76 columns: per-phone GOP and posteriors, segment re-alignment, context). They are taken from `scoring mdd-eval --dump`, the Rust service code path, with `MODEL_PATH=A.int8.onnx`. That is what is served, so there is no Python/ONNX feature gap. The served v2 model on these INT8 features reaches test F1 0.557, against 0.562 on fp32 in the P1 report.
* **Native speech:** 771 LibriSpeech test-clean utterances (40 speakers, up to 20 each, at most 30 words, no out-of-vocabulary words; cmudict first pronunciation). That gives 41,648 phones, all native by assumption. They are run through the same Rust dump (`librispeech_set.py`). Speakers are split in two halves: 20 speakers (20,266 phones) **tune** the thresholds, and the other 20 (21,382 phones) **report** the numbers below.
* **Mild accent:** so762 speakers in the top quartile of mean utterance accuracy, per split (13,720 test phones).
* **Protocol:** as v2. 5-fold GroupKFold by speaker on train, with a grid of leaves {15, 31, 63} × min_child {20, 100} and early stopping. One isotonic calibrator per head is fitted on OOF predictions. Thresholds per strictness are tuned on train OOF plus the LibriSpeech tune speakers. The final model is refit on all of train. Test and the LibriSpeech report speakers were used once, for the final model.
* **Heads:** `accented` = P(acc < 1.5) and `wrong` = P(acc < 0.5). Each head is either a binary LightGBM model or the shared ordinal model (one L2 regression on accuracy), whichever has the higher train OOF AP:

| Head | Binary OOF AP | Ordinal OOF AP | Chosen |
|---|---|---|---|
| accented | **0.670** (15 leaves, min_child 20) | 0.669 | binary |
| wrong | 0.637 | **0.669** (15 leaves, min_child 100, non-native rows weight 3) | ordinal |

* **Levels:** a phone is **wrong** when `p_wrong >= t.wrong` (or it has no frames). Otherwise it is **accented** when `p_accented >= t.accented`, otherwise **native**. It becomes **unjudged** when its confidence is below `t.unjudged_below`.
* **Confidence** is not the distance from a threshold. It measures how far the three-level posterior is from fully ambiguous: `(max(P_native, P_accented, P_wrong) - 1/3) / (2/3)`, with `P_native = 1 - max(pa, pw)`, `P_accented = max(pa - pw, 0)` and `P_wrong = pw`. A phone just past a low threshold is still judged when the model is sure it is not native. `unjudged_below` is 0.10 at every strictness, and only 0.02% of test phones come out unjudged. The C3 problem (half the flags hidden) is gone. The recall numbers below are counted after this filter.
* **Threshold tuning per strictness:** first `t.wrong`, as the highest wrong recall at or above the target precision, under the wrong-side guards. Then `t.accented` the same way for non-native. When no threshold reaches the target precision, the tuner takes the best F1 instead. Guards are hard constraints.

| Strictness | Target precision (wrong / non-native) | Guards used in tuning (native wrong / native accented / mild called wrong) | t.wrong | t.accented |
|---|---|---|---|---|
| `intelligible` | 0.75 / 0.80 | 1.5% / 4% / 2.5% | 0.56 | 0.54 |
| `clear` | 0.65 / 0.70 (section 2) | 3% / 8% / 5% (section 2) | 0.38 | 0.46 |
| `near_native` | 0.65 / 0.60 | 3% / 8% / 5% | 0.38 | 0.30 |

## Test numbers against section 2 (so762 test, LibriSpeech report speakers)

| Gate or guard | Target | `intelligible` | `clear` | `near_native` | v2 as served (t 0.3045) |
|---|---|---|---|---|---|
| Non-native recall | ≥ 0.75 | 0.380 ✗ | 0.488 ✗ | 0.596 ✗ | 0.395 |
| Non-native precision | ≥ 0.70 | 0.750 ✓ | 0.658 ✗ | 0.541 ✗ | 0.678 |
| Wrong recall (after unjudged filter) | ≥ 0.80 | 0.441 ✗ | 0.606 ✗ | 0.606 ✗ | 0.654 |
| Wrong precision | ≥ 0.65 | 0.686 ✓ | 0.551 ✗ | 0.551 ✗ | 0.485 |
| Native phones flagged wrong (LibriSpeech) | ≤ 3% | 0.05% ✓ | 0.09% ✓ | 0.09% ✓ | 0.07% |
| Native phones flagged accented (LibriSpeech) | ≤ 8% | 0.08% ✓ | 0.14% ✓ | 0.43% ✓ | 0 |
| Mild-accent native/accented phones called wrong | ≤ 5% | 0.07% ✓ | 0.20% ✓ | 0.20% ✓ | 0.33% |
| Unjudged phones | (info) | 0.02% | 0.02% | 0.02% | 0 |
| All accented phones called wrong | (info) | 8.0% | 16.6% | 16.6% | 19.8% |

**Shortfall at `clear`:** non-native recall −0.26 and precision −0.04, wrong recall −0.19 and precision −0.10. On train OOF, `clear` met both precision targets (non-native 0.71, wrong 0.65), with recall 0.51 and 0.61. On test, precision drops because test has fewer wrong phones than train (3.0% against 4.2%), the same prior shift the P1 report found. `intelligible` meets both precision gates on test, but at low recall.

**Against v2 as served,** at `clear`: non-native recall rises from 0.40 to 0.49 and wrong precision from 0.48 to 0.55, at slightly lower wrong recall (0.61 against 0.65). Accented phones also get their own level instead of being "good". Ranking on test: accented AUC 0.925 and AP 0.601 (v2 p_error: 0.906 and 0.556); wrong AUC 0.969 and AP 0.593 (v2: 0.968 and 0.566).

**Why the guards are so far from binding:** LibriSpeech is clean adult native read speech, and the heads almost never fire on it: at the chosen thresholds, at most 0.43% of native phones are flagged. In tuning, the guards never rejected the threshold that would otherwise have been picked. The precision target is what stops the thresholds going lower. A lower threshold would catch more non-native phones only by flagging more so762 *native-labelled* phones, mostly from children and weak speakers. So the bottleneck is label noise and feature separability inside so762, not strictness against native speakers. Gaining recall needs better evidence (free decode, PA-ML-3; model B, PA-ML-5) or cleaner labels (synthetic accents, L2-ARCTIC), not lower thresholds.

### Three-level confusion (test, rows = label, columns = verdict)

`clear` (default):

| Label \ verdict | native | accented | wrong | unjudged |
|---|---|---|---|---|
| native (44,097) | 43,210 | 440 | 389 | 58 |
| accented (1,860) | 1,263 | 260 | 308 | 29 |
| wrong (1,412) | 350 | 172 | 856 | 34 |

`intelligible`: native row 43,625 / 278 / 136 / 58; accented row 1,462 / 220 / 149 / 29; wrong row 505 / 251 / 622 / 34.
`near_native`: native row 42,383 / 1,267 / 389 / 58; accented row 1,049 / 474 / 308 / 29; wrong row 211 / 311 / 856 / 34.

Most accented-labelled phones are still called native (68% at `clear`). This level is where so762 experts disagree most.

### Per phone, top 10 by non-native count (test, `clear`)

| Phone | n | accented | wrong | non-native P / R | wrong P / R | AUC accented | AUC wrong | accented called wrong |
|---|---|---|---|---|---|---|---|---|
| AH | 4437 | 265 | 157 | 0.66 / 0.38 | 0.58 / 0.53 | 0.872 | 0.952 | 9% |
| T | 3958 | 103 | 88 | 0.65 / 0.49 | 0.55 / 0.59 | 0.913 | 0.976 | 17% |
| IH | 2927 | 93 | 85 | 0.68 / 0.57 | 0.54 / 0.65 | 0.939 | 0.966 | 24% |
| N | 3012 | 104 | 71 | 0.73 / 0.58 | 0.49 / 0.61 | 0.947 | 0.979 | 26% |
| EH | 1271 | 102 | 71 | 0.69 / 0.49 | 0.56 / 0.63 | 0.900 | 0.941 | 23% |
| L | 1858 | 103 | 56 | 0.59 / 0.36 | 0.46 / 0.43 | 0.900 | 0.949 | 9% |
| Z | 1297 | 97 | 43 | 0.56 / 0.49 | 0.48 / 0.77 | 0.889 | 0.974 | 18% |
| DH | 1495 | 99 | 36 | 0.62 / 0.30 | 0.46 / 0.44 | 0.868 | 0.964 | 9% |
| EY | 800 | 75 | 57 | 0.76 / 0.65 | 0.52 / 0.60 | 0.939 | 0.944 | 31% |
| D | 1866 | 70 | 56 | 0.65 / 0.42 | 0.57 / 0.55 | 0.917 | 0.970 | 14% |

The weakest are AH, L and DH, where accent recall is 0.30 to 0.38. Those are the reduced vowel, dark L and TH-stopping, which are typical Mandarin-L1 patterns.

### Calibration (test; isotonic fitted on train OOF)

| bin | accented: mean p / share non-native (n) | wrong: mean p / share wrong (n) |
|---|---|---|
| 0.0–0.1 | 0.02 / 0.01 (38,399) | 0.01 / 0.00 (43,294) |
| 0.1–0.2 | 0.14 / 0.12 (3,783) | 0.14 / 0.10 (1,525) |
| 0.2–0.3 | 0.25 / 0.20 (1,471) | 0.24 / 0.21 (580) |
| 0.3–0.4 | 0.35 / 0.29 (886) | 0.32 / 0.25 (417) |
| 0.4–0.5 | 0.46 / 0.41 (606) | 0.44 / 0.32 (416) |
| 0.5–0.6 | 0.52 / 0.48 (573) | 0.55 / 0.44 (254) |
| 0.6–0.7 | 0.66 / 0.59 (412) | 0.65 / 0.55 (354) |
| 0.7–0.8 | 0.75 / 0.66 (406) | 0.75 / 0.65 (155) |
| 0.8–0.9 | 0.87 / 0.81 (467) | 0.85 / 0.82 (233) |
| 0.9–1.0 | 0.96 / 0.93 (366) | 0.95 / 0.88 (141) |

Both heads are monotone and read slightly high on test, the same train/test prior shift as above.

## Attempts (chosen on train OOF only; the model is under 3 MB)

| Run | Change | OOF AP accented / wrong | `clear` OOF non-native R at P / wrong R at P | File |
|---|---|---|---|---|
| 1 | lr 0.05, ordinal unweighted | 0.678 / 0.668 | 0.46 @ 0.75 / 0.58 @ 0.68 | 6.5 MB (too big) |
| 2 | lr 0.1 | 0.672 / 0.662 | 0.53 @ 0.70 / 0.59 @ 0.66 | 2.2 MB |
| 3 | lr 0.1, non-native rows weight 3 in the ordinal model (unweighted early stopping) | 0.676 / 0.675 | 0.54 @ 0.71 / 0.64 @ 0.65 | 8.2 MB (folds ran to 3,000 trees) |
| **4 (shipped)** | as 3, weighted early stopping, at most 1,000 rounds per fold | 0.670 / 0.669 | 0.51 @ 0.71 / 0.61 @ 0.65 | **1.7 MB** |

After the first run, OOF AP moved by 0.01 or less, so retraining stopped. Run 1 printed test numbers during development (`train_v3.py` always evaluates). Selection used OOF only, and the test numbers reported above come from the shipped run.

## Rust API (`crates/mdd`)

```rust
Classifier::load(path)                       // v1, v2 and v3
Classifier::load_checked(path, served_model_file_name, served_sha256)
Classifier::check_feature_source(&self, model_file_name: &str, sha256: &str) -> Result<(), MddError>
Classifier::feature_source(&self) -> Option<&FeatureSource>          // { model, sha256 }
Classifier::is_three_level(&self) -> bool
Classifier::level_thresholds(&self, Strictness) -> Option<LevelThresholds> // { accented, wrong, unjudged_below }
Classifier::classify_levels(&self, phones: &[PhoneFeatures], seg: Option<&[SegmentFeatures]>,
                            l1: Option<&str>, strictness: Strictness) -> Vec<LevelVerdict>
Classifier::raw_scores_levels(&self, phones, seg, l1) -> Option<Vec<(f64, f64)>>
pub struct LevelVerdict { level: PhoneLevel, p_accented: f32, p_wrong: f32,
                          error: Option<PhoneError>, recognized: Option<Phoneme>, confidence: f32 }
```

* `error` is `Some` only when the level is `Wrong`. It follows the v2 diagnosis rule (deletion, substitution or distortion). For any other level, `recognized` is the expected phone.
* `classify_utterance` and `classify` are unchanged. On a v3 model they use the wrong head at the `clear` threshold.
* On a v1 or v2 model or the baseline, `classify_levels` maps the old verdict to wrong or native, with both probabilities set to `p_error`.
* **Feature-source check:** `crates/mdd` has no sha256 dependency, so the caller (PA-ML-1 or PA-SCORE-1) hashes the served file and calls `check_feature_source` or `load_checked`. The committed model declares `A.int8.onnx`, sha256 `a69eb6f0…816ae`.
* **Parity:** `crates/mdd/tests/parity.rs::rust_matches_python_predictions_v3` runs 24 whole test utterances (468 phones). Max difference is 1.8e-15 on raw scores and 2.9e-8 on both probabilities and the confidence. Levels match at all three strictness values. The v1 and v2 parity tests still pass.

## Hooks and follow-ups

* `train_v3.py --extra-rows synth.npz` adds training rows: the `load_dump` keys plus `spk`, with speakers disjoint from so762. It is meant for the PA-EVAL-1 synthetic accents. Held-out voices must stay out. Not run yet.
* Free-decode evidence from PA-ML-3 (likelihood ratio, free-phone agreement) is not a feature yet. It needs new columns in `phones.py`, `crates/mdd` and the v3 feature list.
* `cargo clippy -p clearspeak-mdd --all-targets -- -D warnings` fails on a `collapsible_if` in `crates/domain/src/scoring.rs:284` (Wave 0 code, outside this stream). With `--no-deps` it passes.
* Per-L1 offsets were not tried, because so762 has one L1.
