# Tournament stage 2: product classifier retrained on the finalists

Run 2026-12-11 on Richard's Mac. Shipped v3 recipe (`ml/mdd/train_v3.py`, unchanged) retrained on four
feature sets; per-model `clear` thresholds tuned on dev to v3's precision targets; frozen test half
scored once. The retrained A control reproduces shipped v3 (OOF AP 0.642/0.600 vs 0.641/0.605).
Full write-up and artefacts: `~/clearspeak-data/tournament/stage2/results/stage2_results.md`
(code: local commit e264a88, to be pushed).

## so762 test, paired speaker bootstrap vs the A control (* = 95% CI excludes 0)

| model | non-native P / R | wrong P / R | accented AUC | native false flags (Libri) | vs A |
|---|---|---|---|---|---|
| A control | 0.540 / 0.584 | 0.469 / 0.681 | 0.920 | 0.72% | |
| B | 0.554 / 0.589 | 0.429 / 0.692 | 0.926 | 0.74% | wrong precision −0.039\* |
| ZIPA-small | 0.548 / 0.568 | 0.478 / 0.657 | 0.919 | 0.36% | ≈ |
| **B + ZIPA-small fused** | 0.555 / **0.640** | 0.462 / **0.749** | **0.934** | **0.42%** | non-native recall +0.056\*, wrong recall +0.068\*, AUC +0.013\*, precision unchanged |

- Seed robustness: across three seeds, fusion beats A every time (AUC +0.013 to +0.014, non-native
  recall +0.040 to +0.065, wrong recall +0.048 to +0.068). A varies ±0.001 AUC between seeds.
- Recording conditions: fused wrong-call precision at SNR 5 is 0.343 vs A 0.174; at SNR 10 0.435 vs
  0.299; native false flags at SNR 5 1.8% vs 2.7%. Reverb still hurts every model.
- Mixed: on the 99-clip condition subset the fusion's accented false flags are 0.6% vs 0.3% (small
  sample; on the full LibriSpeech set they are lower).

## Conclusions
1. **Stage 1's single-model win for B does not survive the full classifier.** With the GBDT's richer
   features, B alone only matches A (and loses wrong precision). B also fails two scorecard gates
   (off-target 0.955; native clips < 80 2.5%). B alone is not adopted.
2. **B + ZIPA-small fusion is the winner:** about +6-7 points recall at equal precision, better AUC,
   fewer native false flags, and much better robustness to noise. Licences: Apache-2.0 + CC BY 4.0.
3. Retrain noise is about as large as single-model effects (control vs shipped v3: −0.030 wrong F1).
   Candidates must be compared against a retrained control, never the shipped file.

## To serve the fusion (Rust)
- Kaldi-style 80-bin filterbank front end for ZIPA (ONNX).
- Multi-unit phones (ZIPA EY → e ɪ) in alignment and segment features (`crates/speech` assumes one
  espeak token per phone today).
- Two acoustic models per clip; the classifier source check must cover both files.
- Cost: B INT8 358 MB (99.4% frame agreement with fp32), CPU p95 258 ms; ZIPA-small 260 MB, ~25 ms
  per 4 s. Python-to-Rust parity must be shown before any scorecard claim.
