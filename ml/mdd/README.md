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
| `model/mdd-gbdt-v1.json` | The exported model (committed; see the report for its size). |

`out/` holds features, runs and candidate models. It is gitignored, and none of it is committed.

## Reproduce

The assets live outside the repo, in the Phase 0 worktree: the venv
`/Users/richardlan/languageapp-phase0-speech-ai/ml/.venv312`, model A in the Hugging Face cache, and
speechocean762 at `.../ml/data/speechocean762`.

```sh
cd ml/mdd
PY=/Users/richardlan/languageapp-phase0-speech-ai/ml/.venv312/bin/python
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
cd ../.. && cargo test -p clearspeak-mdd        # Rust parity test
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
