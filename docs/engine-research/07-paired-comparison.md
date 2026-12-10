# Paired comparison tool (`ml/accuracy/compare.py`)

Compares two `ACCURACY_DUMP` runs on the same manifest: every gate metric for A and B, B − A, and a
**speaker-cluster paired bootstrap** 95% CI (2,000 resamples, seed 5762; clusters = so762 speaker,
LibriSpeech speaker, TTS voice). Significant only when the CI excludes 0. Exact McNemar on per-phone
so762 verdict correctness as a secondary check. Validated: all 14 values the Rust scorecard also
reports match exactly on the full test half (1,679 clips); A vs A gives 0 with CI [0, 0];
`test_compare.py` 6/6 (runs with or without pytest).

## First use: quality gate off vs on

**Clean audio:** no so762 verdict changes (McNemar 0/0); nothing significant.

**Noise SNR 5 (test half, 79 speaker clusters):**

| metric | off | on | on − off | 95% CI | |
|---|---|---|---|---|---|
| so762 non-native recall | 0.570 | 0.060 | −0.510 | [−0.557, −0.453] | * |
| so762 non-native precision | 0.244 | 0.564 | +0.320 | [+0.125, +0.474] | * |
| so762 wrong F1 | 0.252 | 0.192 | −0.059 | [−0.154, +0.039] | |
| native false flag, wrong | 0.028 | 0.002 | −0.027 | [−0.043, −0.015] | * |
| native false flag, accented | 0.032 | 0.000 | −0.032 | [−0.043, −0.021] | * |
| native clips < 80 | 0.333 | 0.091 | −0.242 | [−0.328, −0.157] | * |
| median overall, strong accent | 43 | **73.5** | +30.5 | [+25, +35] | * |

**Problem found:** with the gate on, strong-accent speakers score **73.5 in heavy noise vs 61 on
clean audio**, because the overall score drops gated phones instead of treating them as missing
evidence. That is a validity and gaming risk; it must be fixed before the gate is turned on.
