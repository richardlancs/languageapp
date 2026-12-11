# Tournament stage 1: acoustic-model screening (GOP only)

Run 2026-12-10/11 on Richard's Mac. Code: `ml/tournament/` (phones.py, ctc_align.py, extract.py,
analyze.py, bench.py; tests 5/5). Raw outputs: `~/clearspeak-data/tournament/stage1/`.

## Method
- Accent-ladder manifests minus negatives: so762 1,000, LibriSpeech 200, synthetic 1,656 clips; both
  halves; 10 configs; 0 errors.
- GOP = mean over the CTC-forced-aligned frames of log p(unit) − max log p (as `ml/bakeoff/gop_eval.py`).
  numpy CTC Viterbi, checked against `torchaudio.forced_align` (300/300) and brute force.
- Per-model unit mapping to our 39 ARPAbet: espeak models direct; ZIPA token sequences
  (EY → e ɪ, CH → t ʃ, ER → ə ˞); POWSM-CTC 6,405 tokens reduced to 279 base units.
- Threshold = max F1 on so762 **dev**; test reported once. Paired speaker-cluster bootstrap vs
  A-int8 (2,000 resamples). so762 test: 9,277 phones; non-native positives 649, wrong 272.
- This ranks raw acoustic evidence only. The product classifier (GBDT v3) uses more features;
  stage 2 retrains it on the finalists.

## so762 non-native (accented or wrong), test. Δ vs A-int8 [95% CI], * = CI excludes 0

| config | AUC | F1 | native false flags (Libri) | licence |
|---|---|---|---|---|
| A-int8 (current) | 0.840 | 0.388 | 4.4% | Apache-2.0 |
| A-fp32 | 0.844 (+0.004) | 0.394 | 5.6% | Apache-2.0 |
| **B = wav2vec2-xlsr-53-espeak** | **0.858 (+0.019 [+0.008, +0.030]\*)** | **0.427 (+0.039\*)** | **3.6% (−0.8\*)** | Apache-2.0 |
| ZIPA small / large | 0.818 / 0.802 (worse\*) | 0.351 / 0.314 | 8.3% / 7.9% | CC BY 4.0 |
| ZIPA small-ns / large-ns | 0.823 / 0.807 (worse\*) | 0.377 / 0.332 | 7.4% / 7.5% | CC BY-NC-SA (eval only) |
| POWSM-CTC `<eng>` | 0.822 (worse\*) | 0.381 | 8.0% | CC BY 4.0 |
| LR(A+B) | 0.868 (+0.029\*) | 0.416 (+0.029\*) | 6.6% | |
| LR(B+ZIPA-small) | **0.871 (+0.031\*)** | 0.419 | 7.6% | |

## so762 wrong phones, test

| config | AUC | F1 | native false flags |
|---|---|---|---|
| A-int8 | 0.885 | 0.312 | 2.4% |
| **B** | **0.904 (+0.019\*)** | 0.362 (+0.050) | **0.5% (−1.9\*)** |
| LR(A+B) | 0.911 (+0.026\*) | 0.366 (+0.054\*) | 0.7% |
| LR(B+ZIPA-small) | **0.912 (+0.027\*)** | **0.405 (+0.093\*)** | 3.0% |

## Speed and size (per 4 s audio)
A-int8 153 ms CPU, 0.8 GB. B 144 ms CPU / **26 ms Mac GPU**, 2.15 GB. ZIPA-small **25 ms CPU**, 0.67 GB.
POWSM-CTC 2.2 s CPU (pads to 20 s).

## Findings
1. **Model B is the only single model that beats today's model significantly**, on both tasks, and
   it also cuts native false flags. It uses the same espeak vocabulary, so it drops into the Rust
   pipeline. Cost: about 2 GB more memory.
2. **Better phone recognisers are worse error detectors.** ZIPA and POWSM-CTC recognise native speech
   3-5× better (LibriSpeech PER 0.017-0.030 vs 0.081) but rank learner errors worse with GOP. Their
   posteriors are less peaky, so the mean-ratio GOP is diluted. A leaderboard for phone recognition
   would have picked the wrong model here.
3. **Fusion helps more than any swap:** LR(B+ZIPA-small) gives the best wrong-phone F1 (+0.093).
   Average posteriors are worse than feature fusion (AB posterior mean: LibriSpeech PER 0.207).
4. Quantising A to INT8 costs only 0.004 AUC.
5. POWSM-CTC needs the `<eng>` token; `<unk>` (as on its model card) is much worse.
6. The non-commercial ZIPA-NS models are never clearly better than their CC BY twins, so they are
   dropped.

## Stage 2 plan
Retrain the GBDT v3 features (dev only) on: A-int8 (baseline), B, ZIPA-small, and B+ZIPA-small fused.
Run the full scorecard and the condition variants, and compare with the paired bootstrap.
