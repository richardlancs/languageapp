# P1-ML-2: mispronunciation classifier

This directory trains the classifier behind `clearspeak_mdd::Classifier::load`.
It is a LightGBM tree ensemble over the per-phone GOP features the scoring service already
computes, plus context and L1-prior features. The ensemble is exported to one JSON file, and
`crates/mdd` evaluates that file in pure Rust. Results are in [`ml/reports/p1-mdd.md`](../reports/p1-mdd.md).

| File | What it does |
|---|---|
| `phones.py` | Phone tables, ARPAbet to espeak tokens, L1 substitution maps, and the model-input matrix (`feature_matrix`). Rust mirrors this in `crates/mdd/src/lib.rs` (`FEATURE_NAMES`, `Gbdt::input`). |
| `extract.py` | Runs model A on speechocean762 and writes per-phone `PhoneFeatures` (plus pooled hidden states for the step 3 experiment) to `out/feat_{train,test}.npz`. |
| `check_onnx.py` | Checks that the ONNX export of model A (what Rust runs) gives the same features as the PyTorch model. |
| `train.py` | Cross-validation, calibration, threshold, final fit, test evaluation, JSON export and the Rust parity fixture. |
| `mddmetrics.py` | Shared helpers (P/R/F1, threshold search, input matrix). |
| `hidden_head.py`, `ft_top.py` | Step 3 experiments: an MLP head over pooled wav2vec2 hidden states, and fine-tuning the top 4 layers of model A on MPS (`ft_top.py cache`, then `ft_top.py train`). Neither was adopted. |
| `segment.py` | v2 segment features: local variant re-alignment (deletion and every substitution) and blank/peak posteriors per phone, to `out/seg_{train,test}.npz`. Rust: `crates/speech/src/variants.rs`. |
| `exp_seg.py`, `exp_ctx.py`, `exp_ctx2.py` | Validation-only (train OOF) experiments that chose the v2 feature set. |
| `rust_parity.py` | Feature and p_error parity between the Rust scoring pipeline (`scoring mdd-eval --dump`) and this Python code on the same ONNX model. |
| `model/mdd-gbdt-v2.json` | **Shipped model** (v2: 76 columns, 0.8 MB). The scoring service loads it by default. |
| `train_v3.py` | PA-ML-2: the strict two-head classifier (three levels), trained on served-model features from `freedecode` (so762 + PA-EVAL-1 synthetic dev). Writes `model/mdd-gbdt-v3.json` and `crates/mdd/tests/fixtures/parity_v3.json`. |
| `librispeech_set.py` | A speechocean762-shaped copy of LibriSpeech test-clean (every phone native) so `scoring mdd-eval` can dump native features for the false-flag guard. |
| `clips.py`, `freedecode/` | Clip lists and labels for each set; a standalone Rust tool (not a workspace member) that dumps the service's per-phone features plus the PA-ML-3 free-decode columns. |
| `model/mdd-gbdt-v3.json` | v3 (interface 4, `mdd-gbdt-p5a-v3`, 2.4 MB): `accented` and `wrong` heads, threshold table per strictness, `feature_source` = `A.int8.onnx`. Report: [`ml/reports/p5a-classifier.md`](../reports/p5a-classifier.md). |
| `model/mdd-gbdt-v1.json` | The first model (57 columns, 1.7 MB), kept for comparison. |

`out/` holds features, runs and candidate models. It is gitignored, and none of it is committed.

## Reproduce

The assets live outside the repo, in the Phase 0 worktree: the venv
`$CLEARSPEAK_ML_DIR/.venv312`, model A in the Hugging Face cache, and
speechocean762 at `.../ml/data/speechocean762`.

```sh
cd ml/mdd
PY=$CLEARSPEAK_ML_DIR/.venv312/bin/python
uv pip install --python $PY lightgbm scikit-learn       # once
export HF_HUB_OFFLINE=1
$PY extract.py --split train --out out/feat_train.npz --hidden 12,18,24   # about 6 min on CPU
$PY extract.py --split test  --out out/feat_test.npz  --hidden 12,18,24
$PY check_onnx.py --n 20
# The LightGBM wheel needs an OpenMP runtime. Reuse the one shipped with scikit-learn
# (or `brew install libomp`). Do not import torch and lightgbm in the same process.
DYLD_LIBRARY_PATH=$($PY -c "import sklearn,os;print(os.path.dirname(sklearn.__file__))")/.dylibs \
  $PY train.py --out out/run1          # writes model/mdd-gbdt-v1.json and crates/mdd/tests/fixtures/parity.json
$PY hidden_head.py --run out/run1 --layer 18    # optional, step 3
# v2 (shipped): segment features, then train with --v2 (about 25 + 11 min on CPU)
$PY segment.py --split train --out out/seg_train.npz
$PY segment.py --split test  --out out/seg_test.npz
DYLD_LIBRARY_PATH=... $PY train.py --v2 --out out/run2 --model-out model/mdd-gbdt-v2.json \
  --fixture-out ../../crates/mdd/tests/fixtures/parity_v2.json
cd ../.. && cargo test -p clearspeak-mdd        # Rust evaluator parity (v1 and v2 fixtures)

# End to end in Rust (the shipped numbers): scoring mdd-eval on all of so762 test
ML=$CLEARSPEAK_ML_DIR
MODEL_PATH=$ML/models/A.onnx LEXICON_PATH=$ML/data/cmudict.dict CLEARSPEAK_ML_DIR=$ML \
  ./target/release/scoring mdd-eval --dump ml/mdd/out/rust_test_v2.jsonl --out ml/mdd/out/rust_test_v2.json
# Rust vs Python feature parity on 50 clips (also run by the gated test below)
(cd ml/mdd && $PY rust_parity.py --rows out/rust50v2.jsonl --model model/mdd-gbdt-v2.json --torch)
CLEARSPEAK_ML_DIR=$ML cargo test -p clearspeak-scoring --release --test real_model -- --nocapture
```

Training is deterministic (`deterministic=True`, fixed seeds), so a rerun gives the same model file.

## Protocol

* **Label:** a phone is wrong when its mean expert accuracy in `scores.json` is below 0.5. This is the Phase 0 definition.
* **Tuning uses train only.** Train is split into 5 folds by speaker (`GroupKFold`). The hyperparameter grid, early stopping, isotonic calibration and the decision threshold all come from the out-of-fold (OOF) predictions. The final model is refit on all of train, with 1.1 times the mean best iteration.
* **Test is used once,** for the numbers in the report.
* **Proxy:** benchmark v0 has no annotations yet, so speechocean762 test stands in for it. All 250 so762 speakers are Mandarin L1, so the numbers say nothing about other L1s.

## Feature definitions and the choices we made

These match the `PhoneFeatures` doc comments and `ml/bakeoff/gop_eval.py`. Where those were silent, we chose as follows. The scoring service must make the same choices.

1. **Normalisation.** The waveform is normalised as `(x - mean) / sqrt(var + 1e-7)` over the whole utterance (`Wav2Vec2FeatureExtractor`, `do_normalize=True`). Audio is 16 kHz mono float32.
2. **log_softmax** is taken over the full 392-token vocabulary, including `<pad>` (blank), `<s>`, `</s>` and `<unk>`, in float32. In `gop`, `max_over_vocab` covers all 392 tokens, blank included.
3. **Alignment** uses `torchaudio.functional.forced_align` (CTC Viterbi) with blank id 0. Spans come from the `gop_eval.py` walk: a non-blank frame starts a new target when its token differs from the previous non-blank frame's token, or when a blank came in between. With CTC forced alignment every target gets at least one frame, so `frames == 0` only happens when alignment failed. If the audio is shorter than the target sequence, the whole utterance is dropped (no such case occurred in so762).
4. **AH/ER columns** of `mean_log_posteriors`: the logsumexp of the two tokens (`ə`,`ʌ` and `ɚ`,`ɜː`) is taken **per frame**, and the mean over frames comes after.
5. **The expected token for `gop`**: `AH0` gives `ə`, and any other AH (`AH1`, `AH2`, or AH with no digit) gives `ʌ`. ER works the same way with `ɚ` and `ɜː`. `gop` is computed against that single token, not the logsumexp.
6. **`stress`** is the lexicon digit for vowels. A vowel with no digit (so762 has bare `IH` and `UH`) gets `None`, and consonants always get `None`. In the model input `None` becomes -1.
7. **`duration_ms`** is `20 * frames`, using the wav2vec2 frame stride of 320 samples.
8. **`prev`/`next`** cross word boundaries and use base phones, without stress.
9. **The ONNX export of model A** gives the same frame counts as PyTorch. It differs by at most about 1e-3 in `gop` and in `mean_log_posteriors` (`check_onnx.py`, 20 test utterances). That is small next to the split thresholds. Running PyTorch on MPS differs by about 5e-4, so extraction defaults to CPU.

## Model input (57 columns)

The input is the 52 raw `PhoneFeatures` values plus derived columns. All derived columns are computed in float32 so that Python and Rust round identically (see `phones.py::feature_matrix`).

`expected`, `prev`, `next` (categorical ids in `Phoneme::ALL` order, where 39 means none), `gop`, `lp_<phone>` for the 39 phones,
`duration_ms`, `frames`, `index_in_word`, `word_len`, `stress`; then
`lp_expected` (the expected phone's column), `best_other` (categorical: the argmax over the other 38 phones, with the first index winning ties),
`lp_best_other`, `margin = lp_expected - lp_best_other`, `rank_expected` (how many phones score above the expected one),
`l1_prior` (1 if `best_other` is a listed substitute for the expected phone in the learner's L1 profile),
`l1_sub_margin` (the best listed substitute's column minus `lp_expected`, or -50 when the profile lists none), `word_initial`, `word_final`.

**The L1 substitution map** is built from `content/l1_profiles/<l1>.yaml`. It takes `substitutions` (target to replacements) and `vowel_mergers` (each pair, in both directions). All six profiles, plus a union map `*`, are embedded in the model JSON. `classify(f, l1)` uses the map for `l1`, and falls back to `*` when `l1` is `None` or unknown. Training used `zh` only, because so762 is all Mandarin, so the other maps are an untested extrapolation.

## Model file format (`clearspeak-mdd-gbdt-v1`)

The model file is one JSON object with these keys: `format`, `version`, `feature_names`, `categorical`, `phones`, `none_id`, `no_sub_margin`,
`threshold` (on calibrated p), `calibration` (`isotonic` with `x` and `y` knots, applied like `np.interp` and clipped at the ends),
`l1_substitutions`, `meta`, and `lightgbm`. The `lightgbm` value is `Booster.dump_model()`, pruned to `objective`, `num_class`, `feature_names` and `tree_info[].tree_structure`, which keeps only `split_feature`, `threshold`, `decision_type`, `default_left`, `missing_type`, the children and `leaf_value`.
Rust computes `p_error = isotonic(sigmoid(sum of leaf values))` and flags the phone when `p_error >= threshold`.

## Verdict rule

* `confidence` is the distance from the threshold, scaled to 0..1: `(p - t) / (1 - t)` when the phone is flagged, and `(t - p) / t` when it is not.
* **Error type** when flagged:
  * **Deletion** (`recognized = None`) when `frames == 0`, or when both `lp_expected` and `lp_best_other` are below `ln 0.01`. In that case no English phone is heard, and the frames are blank or non-English output.
  * **Substitution** (`recognized = best_other`) when `lp_best_other > lp_expected`.
  * **Distortion** (`recognized = expected`) otherwise.

  This refines the brief's "deletion when the expected posterior is negligible". If a different English phone is clearly present, we call it a substitution. speechocean762 has no labels for the phone actually produced, so diagnosis accuracy cannot be measured here. It needs L2-ARCTIC or benchmark v0.
* When `frames == 0`, the verdict is a deletion with `p_error = max(p, threshold)`.

## v2 features (shipped model)

The v2 input is the 57 v1 columns, then 5 segment columns, then 14 context columns (`phones.py::FEATURE_NAMES_V2`).

**Segment columns** (`segment.py`, Rust `clearspeak_speech::variants`, `clearspeak_mdd::SegmentFeatures`).
Each phone `i` has a window: the frames from just after phone `i-2`'s span (0 if `i < 2`) to the start of phone `i+2`'s span (the end of the utterance if there is none).
Inside it the sequence `[prev, X, next]` is CTC-aligned, with neighbours only where they exist.
The path score is the sum of the log-probabilities along the Viterbi path.

* `del_delta`: the score with `X` removed, minus the canonical score.
* `sub_delta`: the best score with `X` replaced by any token of another phone (all 41 tokens; AH and ER have two each), minus the canonical score. Phones are tried in `Phoneme::ALL` order and tokens in `posterior_ids` order, and only a strictly better score replaces the current best.
* `sub_best`: the phone of that best replacement. It is categorical, and 39 means no replacement fits.
* Both deltas are clipped to -100..100. A variant that does not fit in the window scores -inf, so its delta clips to -100.
* `seg_blank`: the mean of `log_softmax[blank]` over the phone's own span.
* `win_exp_peak`: the maximum over the window frames of the expected phone's 39-column log posterior (logsumexp for AH and ER).

`segment.py` also computes `l1_delta` (the same delta, but only over the L1 profile's substitutes). It is **not used**: on the train out-of-fold (OOF) predictions it lowered average precision.

**Context columns** (`phones.py::context_features`, Rust `context_features` in `crates/mdd/src/lib.rs`). Let `q = (lp_expected, margin, sub_delta, del_delta)`.

* `p1_*` and `n1_*` are `q` for the previous and next phone in the utterance. They are 0 at the utterance edges.
* The word columns are the word min and mean of `lp_expected`, the word min `margin` and the word max `sub_delta`. A word starts at `index_in_word == 0`.
* The utterance columns are the utterance means of `lp_expected` and `margin`.
* Means are sequential float64 sums divided by the count, then cast to float32.

The context columns make the classifier utterance-level. The scoring service calls `Classifier::classify_utterance(phones, Some(segment), l1)`. `classify(f, l1)` on a v2 model treats `f` as a one-phone utterance with no segment features (NaN), so use it only as a fallback.

**Diagnosis with v2:** a flagged phone is a deletion when `deletion_delta > 0` and `deletion_delta >= sub_delta`. It is a substitution of `sub_best` when `sub_delta > 0`. Otherwise the v1 rule applies. Before either of these, the v1 checks still come first: no frames, or negligible posteriors, mean a deletion.

## Rust and Python parity

There are three checks:

1. **Evaluator:** `crates/mdd/tests/parity.rs` feeds the committed fixtures to the Rust model. The v1 fixture has 300 phones; the v2 fixture has 24 whole utterances (469 phones). The test asserts that raw score and p differ by less than 1e-4.
2. **Features:** `scoring mdd-eval --dump` writes every phone's features as computed by Rust. `rust_parity.py` recomputes them in Python from the same `A.onnx`. It checks the max abs difference of every feature, plus p_error and the flags.
3. **Gated end-to-end test:** `crates/scoring/tests/real_model.rs::real_model_mdd_feature_parity` runs check 2 on 50 clips, with tolerance 1e-3 for the float features and exact match for the integer and categorical ones.

The measured differences are in `ml/reports/p1-mdd.md`. The Rust side needed no fixes; it already matched the definitions above.

## v3: three levels, two heads (Phase 5A, PA-ML-2)

Results and decisions: [`ml/reports/p5a-classifier.md`](../reports/p5a-classifier.md) (round 2 is the shipped model).

```sh
# 1. features from the served model plus PA-ML-3 free decode (standalone Rust tool, not a workspace member)
set -a; . .env; set +a            # MODEL_PATH=.../A.int8.onnx
cargo build --release --manifest-path ml/mdd/freedecode/Cargo.toml
(cd ml/mdd && $PY -I librispeech_set.py --libri $CLEARSPEAK_ML_DIR/data/LibriSpeech/test-clean \
   --lexicon $CLEARSPEAK_ML_DIR/data/cmudict.dict --out out/libri --per-speaker 20)
(cd ml/mdd && $PY -I clips.py --so762 $CLEARSPEAK_ML_DIR/data/speechocean762 --accuracy-dir ~/clearspeak-data/accuracy)
for s in so762_train so762_test libri synth_dev synth_test; do for k in 0 1; do
  target/release/mdd-freedecode --in ml/mdd/out/clips_$s.jsonl --out ml/mdd/out/fd_$s.$k.jsonl --shard $k/2 & done; done; wait
# 2. train (shipped: synthetic dev rows, no free-decode columns)
cd ml/mdd && DYLD_LIBRARY_PATH=... $PY train_v3.py --out out/r2 --no-free --extra-rows synth_dev --acoustic-model $MODEL_PATH
cd ../.. && cargo test -p clearspeak-mdd
```

* **Label:** mean expert accuracy `>= 1.5` native, `>= 0.5` accented, else wrong. Synthetic rows (PA-EVAL-1) carry exact labels
  mapped to 2 / 1 / 0 (native, insertion host, substitution or deletion).
* **Heads:** `accented` = P(acc < 1.5), `wrong` = P(acc < 0.5). Each head is a binary LightGBM model or the
  shared ordinal model (L2 regression on accuracy, non-native rows weighted `--ord-weight`), whichever has the higher
  train OOF average precision. Each head has its own isotonic calibrator (input: sigmoid of the raw score
  for `logistic`, minus the prediction for `negate`).
* **Levels:** wrong when `p_wrong >= t.wrong` (or no frames), else accented when `p_accented >= t.accented`,
  else native; unjudged when confidence `< t.unjudged_below`. Confidence =
  `(max(P_native, P_accented, P_wrong) - 1/3) / (2/3)` with `P_native = 1 - max(pa, pw)`,
  `P_accented = max(pa - pw, 0)`, `P_wrong = pw`.
* **Thresholds:** per strictness on train OOF (so762 + synthetic dev) plus the LibriSpeech tune speakers. Two
  tables: `strictness` (gates-first, read by `crates/mdd`) and `strictness_recall_first` (recall at precision >= 0.55).
* **Extra rows:** `--extra-rows <set>` adds `out/fd_<set>.*.jsonl` + `out/labels_<set>.json` as training rows
  (speakers or voices must be disjoint from every report set).
* **Free-decode columns** (`--no-free` drops them): `fd_word_lr`, `fd_match`, `fd_post`, `fd_ins_adj`, computed by
  `clearspeak_mdd::free_features` from `clearspeak_speech::recognise` output. They did not improve OOF, so the
  shipped model does not use them.

**Model file v3** (`clearspeak-mdd-gbdt-v3`): `format`, `interface` (4), `version`, `feature_source`
{`model`, `sha256`}, `feature_names` (the 76 v2 columns, optionally + the 4 free-decode ones), `categorical`, `phones`, `none_id`,
`no_sub_margin`, `levels`, `ensembles` (pruned LightGBM dumps; `default_left`/`missing_type` omitted where unused),
`heads.{accented,wrong}` {`kind`, `link`, `ensemble` index, `calibration`},
`strictness.{intelligible,clear,near_native}` {`accented`, `wrong`, `unjudged_below`}, `strictness_recall_first`,
`default_strictness`, `l1_substitutions`, `meta`.
