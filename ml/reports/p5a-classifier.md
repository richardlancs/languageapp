# PA-ML-2: strict two-head classifier (v3)

**Status (round 2, 2026-11-29, Apple M5 Max, CPU).** The shipped model is `ml/mdd/model/mdd-gbdt-v3.json` (`mdd-gbdt-p5a-v3`, interface 4, 2.4 MB).
* It is trained on so762 train plus the dev half of the PA-EVAL-1 synthetic accents. All features come from the served `A.int8.onnx`.
* **At `clear`, every guard passes.**
* **Classifier gates:**
  * **Synthetic test half (exact labels):** all four gates pass.
  * **Pooled detection set (so762 test + synthetic test):** wrong recall passes. The other three gates miss by 0.02 to 0.06.
  * **so762 test alone:** all four gates fail.
* **Precision depends on the label.** At the same thresholds it is about 0.94 on synthetic labels and 0.46 to 0.55 on so762 labels (see "Precision").
* **The PA-ML-3 free-decode columns did not help on train OOF.** The shipped model leaves them out. `crates/mdd` supports them (`classify_levels_free`).
* This round was the last one, as agreed: it adds new evidence rather than retraining again.

**Non-native cut-off:** a phone counts as non-native when its mean so762 expert accuracy is below **1.5**, as briefed. Section 2 of the plan says "< 2", which would count 19% of phones instead of 8%, most of them because a single expert gave a 1. The lead is fixing the plan text.

## Round 2: what changed

1. **Branch merges:** `origin/phase5a/eval` (PA-EVAL-1) and `origin/phase5a/recognise` (PA-ML-3). `origin/phase5a/foundation` was also merged for the clippy fix 695a401, which neither of the other two branches carried. Clippy now passes without `--no-deps`.
2. **Free-decode features per phone, four columns:**
   * `fd_word_lr`: the word's `lr_per_frame`.
   * `fd_match`: the free phone with the largest frame overlap is the expected phone.
   * `fd_post`: that free phone's posterior.
   * `fd_ins_adj`: an inserted phone sits right before or after this phone.

   The definition is the pure function `clearspeak_mdd::free_features`, so the scorer and the training dump compute the same thing. The dump comes from a new standalone binary, `ml/mdd/freedecode` (package `mdd-freedecode`, not a workspace member, so the root `Cargo.toml` and `Cargo.lock` are untouched).
   * It runs the service steps `log_posteriors`, `align_utterance` and `segment_features`, then `recognise` and `forced_vs_free`.
   * The dump in `crates/scoring/src/mdd_eval.rs` belongs to another stream, so it was not changed.
   * Its base features match `scoring mdd-eval --dump` to 4.8e-7 (ONNX thread noise), with identical frames and categories on 20 test clips (283 phones).
3. **Synthetic accents (`--extra-rows synth_dev`):** the 828 dev-half clips (voices af_heart, am_adam, af_nicole; 20,271 phones; exact per-phone labels) are training rows, grouped by voice in the 5 folds.
   * Labels map onto the accuracy scale: native 2, insertion host (accented) 1, substitution or deletion (wrong) 0.
   * Dev `native_tts` clips feed the native false-flag guard during tuning.
   * The test half (voices af_bella, am_michael, af_sarah) is a report set only. Its voices are disjoint from training. The items are shared with the dev half, because the voice split is the split PA-EVAL-1 froze.
4. **Two threshold tables per strictness,** tuned on the train OOF detection pool (so762 train + synthetic dev L1 substitutions), the mild-accent pool (so762 top-quartile speakers + synthetic 10% rung) and two native pools (LibriSpeech tune speakers, synthetic dev native TTS). Every guard must hold on each native pool.
   * **(a) gates-first**, as in round 1: highest recall at the target precision (`clear`: 0.65 wrong, 0.70 non-native). This table is the shipped `strictness`.
   * **(b) recall-first:** highest recall at precision ≥ 0.55 with every guard passing (`intelligible` 0.65, `near_native` 0.50 for non-native). It is stored as `strictness_recall_first` in the model file. `crates/mdd` does not read it.
5. **The model file stays under 3 MB:** v3 ensembles leave out `default_left` and `missing_type` where prediction cannot use them (categorical splits and `missing_type` None). The Rust reader defaults them.

### Which model (train OOF only)

| Run | Train rows | Columns | OOF AP accented / wrong (all train) | so762 part | synthetic part | `clear` OOF non-native R @ P / wrong R @ P | File |
|---|---|---|---|---|---|---|---|
| round 1 | so762 | 76 | 0.670 / 0.669 | same | – | 0.51 @ 0.71 / 0.61 @ 0.65 | 1.7 MB |
| free only | so762 | 80 | 0.669 / 0.668 | same | – | – | 1.0 MB |
| free + synthetic | so762 + synth dev | 80 | 0.757 / 0.788 | 0.641 / 0.613 | 0.941 / 0.966 | 0.66 @ 0.71 / 0.74 @ 0.68 | 2.6 MB |
| **synthetic, no free (shipped)** | so762 + synth dev | 76 | **0.758 / 0.788** | 0.641 / 0.605 | 0.942 / 0.968 | **0.66 @ 0.72 / 0.76 @ 0.67** | **2.4 MB** |

**Free-decode columns.** With or without the synthetic rows, they leave OOF AP unchanged to within 0.001. The trees do use them: `fd_match` and `fd_word_lr` rank 11th and 16th by gain. So they carry evidence, but it duplicates what GOP, the posteriors and the segment re-alignment already give. The shipped model is the run without them. Its OOF AP is the same (accented 0.758 against 0.757, wrong 0.788 against 0.788), its `clear` OOF wrong recall is a little higher (0.76 against 0.74), it is smaller, and it needs no free decode in the classifier's serving path. Rust parity of an 80-column model was also checked: 3.6e-15 on raw scores, 2.9e-8 on probabilities, same levels. That model is not committed.

**Test-set use.** `train_v3.py` always evaluates the report sets, so test numbers were printed for both synthetic runs. The choice above used OOF only.

**Heads (shipped):** both are binary LightGBM models (31 leaves, min_child 100). They beat the ordinal model on OOF AP: 0.758 against 0.746 for accented, 0.788 against 0.784 for wrong.

## Round 2 test numbers against section 2 (gates-first, the shipped table)

Detection pools: **so762** = so762 test (47,369 phones, 125 speakers); **synth** = synthetic test half, L1 substitution clips (voices disjoint from training); **pooled** = both together. Native pools: LibriSpeech report speakers (21,382 phones) and synthetic test native TTS (4,125 phones).

| Gate or guard | Target | `intelligible` so762 / synth / pooled | `clear` so762 / synth / pooled | `near_native` so762 / synth / pooled |
|---|---|---|---|---|
| Non-native recall | ≥ 0.75 | 0.466 / 0.838 / 0.597 | 0.577 / **0.890** / 0.688 | 0.664 / **0.925** / **0.756** |
| Non-native precision | ≥ 0.70 | 0.659 / **0.982** / **0.787** | 0.550 / **0.944** / 0.680 | 0.465 / **0.905** / 0.589 |
| Wrong recall (after unjudged) | ≥ 0.80 | 0.598 / **0.877** / 0.731 | 0.700 / **0.926** / **0.808** | 0.700 / **0.926** / **0.808** |
| Wrong precision | ≥ 0.65 | 0.556 / **0.979** / **0.738** | 0.456 / **0.945** / 0.635 | 0.456 / **0.945** / 0.635 |
| Native flagged wrong: LibriSpeech / native TTS | ≤ 3% | 0.41% / 0.24% ✓ | 0.75% / 0.39% ✓ | 0.75% / 0.39% ✓ |
| Native flagged accented: LibriSpeech / native TTS | ≤ 8% | 0.14% / 0.05% ✓ | 0.30% / 0.15% ✓ | 0.83% / 0.32% ✓ |
| Mild accent, native/accented phones called wrong (so762 top quartile / synth 10%) | ≤ 5% | 0.36% / 0.15% ✓ | 0.74% / 0.50% ✓ | 0.74% / 0.50% ✓ |
| Unjudged phones (so762 / synth) | info | 0.20% / 0.04% | 0.20% / 0.04% | 0.20% / 0.04% |
| Per-L1 non-native recall, synth (hi, ja, ko, vi, yue, zh) | none more than 0.10 below pooled synth | 0.91, 0.78, 0.87, 0.84, 0.84, 0.80 ✓ | 0.95, 0.85, 0.90, 0.92, 0.89, 0.86 ✓ | 0.97, 0.92, 0.93, 0.94, 0.92, 0.90 ✓ |

Bold marks a passing gate. Thresholds (`accented` / `wrong`): `intelligible` 0.49 / 0.41, `clear` 0.34 / 0.21, `near_native` 0.24 / 0.21.

**Shortfall at `clear`, pooled:** non-native recall −0.06 and precision −0.02, wrong precision −0.02; wrong recall passes (0.81). On so762 alone, all four gates miss by 0.15 to 0.20.

**so762 alone, compared with round 1** (so762-only training and thresholds): the thresholds are now set on a pool that includes easy synthetic errors, so they sit lower. At `clear`, so762 recall rose (non-native 0.49 → 0.58, wrong 0.61 → 0.70) and precision fell (0.66 → 0.55, 0.55 → 0.46). Training on synthetic rows also lowered so762 ranking a little: test AP accented 0.601 → 0.591, wrong 0.593 → 0.569. The synthetic test half reaches accented AP 0.969 and wrong AP 0.977.

### Recall-first table (b)

| | Target | `intelligible` so762 / synth / pooled | `clear` so762 / synth / pooled | `near_native` so762 / synth / pooled |
|---|---|---|---|---|
| Thresholds (accented / wrong) | | 0.27 / 0.21 | 0.17 / 0.16 | 0.15 / 0.16 |
| Non-native recall | ≥ 0.75 | 0.624 / **0.909** / 0.725 | 0.705 / **0.941** / **0.788** | 0.739 / **0.949** / **0.813** |
| Non-native precision | ≥ 0.70 | 0.505 / **0.928** / 0.633 | 0.419 / **0.865** / 0.535 | 0.388 / **0.835** / 0.498 |
| Wrong recall | ≥ 0.80 | 0.700 / **0.926** / **0.808** | 0.772 / **0.943** / **0.853** | 0.772 / **0.943** / **0.853** |
| Wrong precision | ≥ 0.65 | 0.456 / **0.945** / 0.635 | 0.385 / **0.905** / 0.552 | 0.385 / **0.905** / 0.552 |
| Native flagged wrong (Libri / TTS) | ≤ 3% | 0.75% / 0.39% | 1.08% / 0.75% | 1.08% / 0.75% |
| Native flagged accented (Libri / TTS) | ≤ 8% | 0.54% / 0.24% | 1.04% / 0.46% | 1.43% / 0.80% |
| Mild accent called wrong (so762 / synth) | ≤ 5% | 0.74% / 0.50% | 1.23% / 1.06% | 1.23% / 1.06% |

Every guard still passes, with room to spare: at most 1.4% native flags, against limits of 3% and 8%. Recall-first meets both recall gates on the pooled set at `clear`, at a pooled precision of 0.54 to 0.55. On so762 alone, 42% of non-native flags land on phones the experts called native.

### Precision: synthetic (exact labels) against so762 (lenient expert labels)

At the same `clear` thresholds, non-native precision is **0.944 on the synthetic test half and 0.550 on so762 test**. Wrong precision is **0.945 and 0.456**. Native false flags stay below 1% on both LibriSpeech and native TTS. So the "false positives" on so762 are not flags on native-like speech in general. They are flags on learner phones that the experts scored ≥ 1.5. At `clear`, 1,545 so762 native-labelled phones are flagged (771 accented, 774 wrong), out of 44,097. Given how lenient the label is (a phone is native at mean ≥ 1.5, and experts tolerate accent), a good share of these are likely real accent. That cannot be shown with so762 alone.

The synthetic numbers flatter the model in turn. The synthetic errors are whole-phone substitutions and deletions spoken by a clean TTS voice. That is easier than real L2 speech, and the test items are the same sentences as the dev items (only the voices differ). The honest reading: true precision on real learners sits somewhere between the two. L2-ARCTIC (D-A.3) or the v0.2 human labels would settle it.

### Three-level confusion (gates-first `clear`; rows = label, columns = native / accented / wrong / unjudged)

| Label | so762 test | synthetic test (L1 substitution clips) |
|---|---|---|
| native | 42,502 / 771 / 774 / 50 | 14,264 / 28 / 67 / 2 |
| accented | 1,105 / 319 / 408 / 28 | 109 / 395 / 2 / 1 |
| wrong | 236 / 172 / 989 / 15 | 83 / 8 / 1,184 / 3 |

On synthetic speech the accented level works: 78% of insertion hosts are called accented, and almost none are called wrong. On so762, accented is still the hardest level, and 22% of expert-accented phones are called wrong.

### Per phone, so762 test, top 10 by non-native count (`clear`)

| Phone | n | accented | wrong | non-native P / R | wrong P / R | AUC accented | AUC wrong |
|---|---|---|---|---|---|---|---|
| AH | 4437 | 265 | 157 | 0.55 / 0.47 | 0.46 / 0.57 | 0.874 | 0.946 |
| T | 3958 | 103 | 88 | 0.55 / 0.62 | 0.43 / 0.76 | 0.910 | 0.972 |
| IH | 2927 | 93 | 85 | 0.59 / 0.63 | 0.50 / 0.74 | 0.939 | 0.973 |
| N | 3012 | 104 | 71 | 0.63 / 0.65 | 0.41 / 0.75 | 0.935 | 0.976 |
| EH | 1271 | 102 | 71 | 0.60 / 0.57 | 0.47 / 0.69 | 0.897 | 0.946 |
| L | 1858 | 103 | 56 | 0.46 / 0.46 | 0.33 / 0.54 | 0.900 | 0.933 |
| Z | 1297 | 97 | 43 | 0.45 / 0.59 | 0.40 / 0.81 | 0.884 | 0.955 |
| DH | 1495 | 99 | 36 | 0.44 / 0.44 | 0.20 / 0.42 | 0.835 | 0.922 |
| EY | 800 | 75 | 57 | 0.70 / 0.78 | 0.52 / 0.65 | 0.946 | 0.937 |
| D | 1866 | 70 | 56 | 0.52 / 0.56 | 0.39 / 0.61 | 0.906 | 0.949 |

**Calibration (so762 test):** both heads are monotone but read high on so762, for example p 0.87 gives 74% non-native and p 0.94 gives 81% wrong. The isotonic fit is on pooled OOF, which includes the easy synthetic rows. The probabilities are calibrated for the training mix, not for so762 alone.

## Rust API (`crates/mdd`, round 2)

Unchanged from round 1 (`classify_levels`, `LevelVerdict`, `check_feature_source`, `load_checked`, `level_thresholds`), plus:

```rust
pub fn free_features(forced: &[ForcedSpan], free: &[FreeSpan], words: &[WordFree]) -> Vec<FreeFeatures>
pub struct FreeFeatures { word_lr_per_frame: f32, free_match: bool, free_posterior: f32, insertion_adjacent: bool }
Classifier::uses_free_features(&self) -> bool          // false for the shipped model
Classifier::classify_levels_free(&self, phones, seg, free: Option<&[FreeFeatures]>, l1, strictness) -> Vec<LevelVerdict>
Classifier::raw_scores_levels(&self, phones, seg, free, l1)   // gained the `free` argument
```

The shipped model does not use the free columns, so `classify_levels` is enough. Parity on 24 so762 test utterances (468 phones): 3.6e-15 on raw scores and 2.9e-8 on probabilities, with levels matching at every strictness.

## Reproduce (round 2)

```sh
cargo build --release --manifest-path ml/mdd/freedecode/Cargo.toml          # CARGO_TARGET_DIR as usual
(cd ml/mdd && $PY -I clips.py --so762 $CLEARSPEAK_ML_DIR/data/speechocean762 --accuracy-dir ~/clearspeak-data/accuracy)
# per set (so762_train, so762_test, libri, synth_dev, synth_test), sharded:
target/release/mdd-freedecode --in ml/mdd/out/clips_<set>.jsonl --out ml/mdd/out/fd_<set>.0.jsonl --shard 0/2
(cd ml/mdd && $PY train_v3.py --out out/r2 --no-free --extra-rows synth_dev --acoustic-model $MODEL_PATH)
```

## Round 1 (so762 only, 2026-11-29): kept for reference

The shipped model has changed since this round (see Round 2). The text below describes the round-1 model.

**Status (2026-11-29, Apple M5 Max, CPU):** model `ml/mdd/model/mdd-gbdt-v3.json` (`mdd-gbdt-p5a-v3`, interface 4, 1.7 MB) is trained on features from the served model `A.int8.onnx` and loads in `crates/mdd` (Rust/Python parity to 3e-8). **Every "not too strict" guard passes with a wide margin. None of the four section-2 classifier gates passes at any strictness on the speechocean762 test split.** At the default `clear`, non-native recall is 0.49 against a gate of 0.75, and wrong recall is 0.61 against 0.80. The guards did not cause the shortfall: they are nowhere near binding. The limit is how well these features rank phones, with OOF average precision about 0.67 for both heads. Four training attempts moved OOF AP by 0.01 or less, so retraining stopped there (see "Attempts").

The synthetic-accent set (PA-EVAL-1) and the free-decode features (PA-ML-3) are not in yet. The gates are meant to be measured on the accent ladder, so the numbers below are a so762-only reading.

### Setup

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

### Test numbers against section 2 (so762 test, LibriSpeech report speakers)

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

### Attempts (chosen on train OOF only; the model is under 3 MB)

| Run | Change | OOF AP accented / wrong | `clear` OOF non-native R at P / wrong R at P | File |
|---|---|---|---|---|
| 1 | lr 0.05, ordinal unweighted | 0.678 / 0.668 | 0.46 @ 0.75 / 0.58 @ 0.68 | 6.5 MB (too big) |
| 2 | lr 0.1 | 0.672 / 0.662 | 0.53 @ 0.70 / 0.59 @ 0.66 | 2.2 MB |
| 3 | lr 0.1, non-native rows weight 3 in the ordinal model (unweighted early stopping) | 0.676 / 0.675 | 0.54 @ 0.71 / 0.64 @ 0.65 | 8.2 MB (folds ran to 3,000 trees) |
| **4 (shipped)** | as 3, weighted early stopping, at most 1,000 rounds per fold | 0.670 / 0.669 | 0.51 @ 0.71 / 0.61 @ 0.65 | **1.7 MB** |

After the first run, OOF AP moved by 0.01 or less, so retraining stopped. Run 1 printed test numbers during development (`train_v3.py` always evaluates). Selection used OOF only, and the test numbers reported above come from the shipped run.

### Rust API (`crates/mdd`)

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

### Hooks and follow-ups

* (Round 1 only: the `--extra-rows` hook was not run yet. Round 2 runs it as `--extra-rows synth_dev`.)
* (Round 1 only: free-decode evidence was not a feature yet. Added and evaluated in round 2.)
* (Round 1 only: clippy failed on `crates/domain/src/scoring.rs:284`. Fixed by the foundation merge in round 2.)
* Per-L1 offsets were not tried, because so762 has one L1.
