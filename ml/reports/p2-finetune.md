# P2-ML-2: fine-tuning the phoneme recognizer on L2 speech

**Status (measured 2026-11-28 on an Apple M5 Max):** the fine-tuned model with a retrained GBDT gets **F1 0.611 on the speechocean762 test split** in the Rust scoring pipeline (`FT.onnx+mdd-gbdt-p2-ft1`). The Phase 1 pipeline gets 0.562 (`A.onnx+mdd-gbdt-p1-v2`). The gain is **+0.049**. **That is 0.0007 short of the +0.05 promotion bar, so the gate is not met as written.** The gain is real: the 95% speaker-bootstrap CI is +0.019 to +0.076, it holds for children and for teens/adults, native PER rises by only 0.5 points, and latency does not change. Since +0.049 and +0.05 cannot be told apart statistically, the lead has to decide. **Defaults are unchanged.** If the lead adopts it, the swap is under "Adoption" below.

All numbers are on so762 test, which stands in for benchmark v0 (no annotations yet). Every so762 speaker is Mandarin L1, so the "no L1 regression" half of the gate can only be checked for `zh`. The other five L1s are **untested**.

## Headline: Rust pipeline end to end (so762 test, 2,500 clips, 47,369 phones, 1,412 wrong, 0 skipped)

| Pipeline (`model_version`) | AUC | P | R | **F1** | False-error rate | TP / FP / FN |
|---|---|---|---|---|---|---|
| `A.onnx+mdd-gbdt-p1-v2` (Phase 1, rerun today) | 0.968 | 0.483 | 0.671 | **0.562** | 2.21% | 947 / 1014 / 465 |
| `FT.onnx+mdd-gbdt-p1-v2` (new model, old GBDT; not valid) | 0.963 | 0.704 | 0.460 | 0.557 | 0.60% | 650 / 274 / 762 |
| **`FT.onnx+mdd-gbdt-p2-ft1`** (new model, retrained GBDT) | **0.973** | **0.541** | **0.702** | **0.611** | **1.83%** | 991 / 842 / 421 |
| `FT.int8.onnx+mdd-gbdt-p2-ft1` | 0.973 | 0.536 | 0.709 | 0.610 | 1.89% | 1001 / 868 / 411 |

* The rerun of Phase 1 matches `p1-mdd.md` exactly (947/1014/465).
* The Rust confusion counts for `FT.onnx+mdd-gbdt-p2-ft1` are **identical** to the Python evaluation (`ml/mdd/train.py` test numbers), so the new GBDT JSON and the fine-tuned ONNX run in Rust with no parity loss.
* The new acoustic model needs the retrained GBDT. With the Phase 1 GBDT, the new posteriors are more confident, so its threshold flags too little (row 2).
* The GBDT train OOF F1 rises from 0.620 to 0.675, and OOF AP from 0.645 to 0.697.

**Significance:** a paired bootstrap over the 125 test speakers (2,000 resamples) puts the F1 gain at +0.049 [95% CI +0.019, +0.076]. In 47% of resamples it is at least +0.05.

**By age (so762 test, Python, the same flags as Rust):**

| Group | phones | wrong | P1 F1 | FT F1 | P1 FER | FT FER |
|---|---|---|---|---|---|---|
| children (age ≤ 12) | 16,404 | 387 | 0.491 | 0.546 | 2.42% | 2.42% |
| teens and adults (age > 12) | 30,965 | 1,025 | 0.592 | 0.642 | 2.09% | 1.52% |

No subgroup regresses.

## 1. GOP alone (Phase 0 style: forced alignment + GOP, one global threshold)

| Model | test AUC | test AP | Threshold (from train) | P | R | F1 | F1 at the P0 threshold -7.13 |
|---|---|---|---|---|---|---|---|
| A | 0.889 | 0.258 | -7.16 | 0.289 | 0.438 | 0.348 | 0.347 |
| **FT** | **0.916** | **0.452** | -4.73 | 0.406 | 0.602 | **0.485** | 0.445 |

Both rows use the same feature code (`ml/mdd/extract.py`). For A, the threshold comes from its train features. For FT, it comes from the out-of-fold train features (see protocol), so neither row has seen its own training data. `gop_eval.py` printed AUC 0.904 for A in Phase 0, because its AUC helper treats ties differently. The 0.889 here is the same number `p1-mdd.md` reports for the GOP baseline. GOP AP also improves on speakers the model never saw: 0.339 to 0.483 on train OOF.

## 2. Native regression (LibriSpeech test-clean, 300 seeded utterances, `ml/bakeoff/run_bakeoff.py`)

| Model | PER | Non-English labels emitted |
|---|---|---|
| A | 8.64% (8.6% in Phase 0) | 2 |
| FT | **9.14%** (+0.50 points) | 0 |

The limit is a 1-point rise above 8.6%, and FT is within it.

## 3. Latency (`scoring bench --n 200`, so762 test clips with a mean of 3.4 s, CPU with 4 ONNX threads, two alternating rounds)

| Model | score() p50 / p95, per clip | normalised to a 4 s clip, p50 / p95 |
|---|---|---|
| A fp32 | 168–174 / 302–308 ms | 200–204 / 274–276 ms |
| FT fp32 | 166–171 / 241–310 ms | 199–204 / 209–268 ms |
| A INT8 | 157–173 / 234–364 ms | 192–196 / 210–427 ms |
| FT INT8 | 157–178 / 230–275 ms | 191–214 / 201–309 ms |

The architecture is identical, so latency is the same within run-to-run noise. The p95 values vary by up to 2x between rounds on this laptop. The raw lines are in `ml/finetune/out/eval/bench.txt`.

## 4. Interface 11 check

`FT.onnx` has the same input (`input_values` float32 [batch, samples]) and output (`logits` [batch, frames, 392]) as `A.onnx`. Its `.vocab.json` is byte-for-byte the same vocabulary (`export_onnx.py --ref-vocab` asserts this). ONNX against PyTorch on a so762 clip: fp32 max abs diff 2.5e-4 with argmax agreement 100%; INT8 argmax agreement 99.4%. `crates/inference` loads it through `MODEL_PATH` with no code change. Sizes: 1.26 GB fp32 (external data), 358 MB INT8.

## Method

**Data:** speechocean762 *train* only (CC BY 4.0, 2,500 utterances, 125 speakers) for training. LibriSpeech test-clean is used only for the PER check. No L2-ARCTIC (non-commercial, not available) and no user data (none is consented yet).

**Targets:** canonical so762 phones mapped to espeak tokens exactly as the scorer aligns them (`phones.py::token`). Phones the experts marked wrong (mean accuracy < 0.5, which is the MDD label) are **dropped from the CTC target** (`--policy drop`). The model is therefore never taught that a mispronounced segment is the canonical phone. so762 does not record which phone was actually produced, so training on annotated phones was not possible. The vocabulary and CTC head are kept unchanged.

**Training** (`ml/finetune/train_ctc.py`): CNN feature encoder frozen; all 24 transformer layers plus the head trained; AdamW at lr 5e-5 with 100 warmup steps; batches of about 60 s of audio; SpecAugment and LayerDrop as in the model config; MPS. Every 50 steps the run scores GOP average precision on a 20% speaker-held-out validation slice, stops early after 4 evaluations without improvement, and keeps the best checkpoint.

**Cross-fitting, so the GBDT never sees features from a model trained on the same speakers:** the train speakers are split once (seed 762) into halves A (63) and B (62). The fold-A model gives the features for half B, and the fold-B model gives the features for half A. The **full** model, trained on all train speakers except the validation slice, gives the test features and is the one that ships. The GBDT is the unchanged Phase 1 recipe (`ml/mdd/train.py --v2`: 5-fold speaker CV, grid, isotonic calibration, OOF threshold), run on those features (`ml/finetune/gbdt.sh`). Test was scored once.

**Sweep** (fold A, scored on half B, train split only, `ml/finetune/sweep.sh`):

| Run | steps (best) | minutes | half-B GOP AP | half-B GOP AUC |
|---|---|---|---|---|
| base model A | 0 | – | 0.365 | 0.890 |
| canonical targets, lr 2e-5 (teaches errors as correct) | 306 (250) | 15.0 | 0.462 | 0.906 |
| `<unk>` for wrong phones, lr 2e-5 | 248 (200) | 15.0 | 0.453 | 0.910 |
| drop wrong phones, lr 2e-5 | 400 (400) | 15.9 | 0.503 | 0.909 |
| **drop wrong phones, lr 5e-5 (chosen)** | 400 (200) | 11.5 | **0.513** | 0.909 |

Most of the gain comes from adapting to so762 audio, since even canonical targets help. Dropping the wrong phones adds about +0.04 AP over canonical targets at equal steps (validation AP 0.330 against 0.303 at step 250). A planned lr 1e-5 run was cut to save budget. Final runs: fold B stopped early at step 250 (half-A GOP AP 0.460); the full model stopped early at step 300. **Total MPS training time was about 85 minutes**, inside the 3-hour bound. Feature extraction ran on CPU, as in Phase 1, for train/serve parity.

## Adoption (not done; the lead decides)

The candidate files are local and gitignored, not committed. They live in `ml/finetune/out/`: `onnx/FT.onnx` (+ `.onnx.data`, `.vocab.json`), `onnx/FT.int8.onnx`, and `gbdt/mdd-gbdt-ft.json`. Before you swap, copy them to the model store, then set in `.env`, as a pair:

```sh
MODEL_PATH=/abs/path/FT.onnx            # or FT.int8.onnx (vocab falls back to FT.onnx.vocab.json)
MODEL_VERSION=FT.onnx
MDD_MODEL_PATH=/abs/path/mdd-gbdt-ft.json
```

**Swap the two together.** FT with the Phase 1 GBDT is worse than Phase 1 (row 2 above), and A with the new GBDT is untested. To reproduce: run `ml/finetune/sweep.sh` (fold A is `sweep/drop_5e-5`), then `ml/finetune/run_folds.sh`, the `features.py extract|segment` calls in its docstring, `gbdt.sh`, `export_onnx.py --int8 --ref-vocab`, and `scoring mdd-eval`.

## Caveats

* The gate's "no L1 regression" can only be checked for Mandarin. A Mandarin-only fine-tune may hurt other L1s, so benchmark v0 must check them before promotion.
* Part of the gain may be specific to so762 (its recording conditions, its children, its scoring rubric). The native PER rise shows the model moved toward this corpus.
* Test thresholds come from OOF features made by half-data fold models, while test features come from the full model. Calibration on test may therefore be slightly off. The F1 curve was not swept on test.
