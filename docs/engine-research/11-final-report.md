# Engine rebuild: final report (status 2026-12-12)

## What changed, and what it is worth

| change | status | measured effect | doc |
|---|---|---|---|
| Parity tests read `PARITY_MODEL_PATH` (fp32) | merged on branch | 2 false failures gone; INT8 guard test added (2.4% level flips, within limits) | 03 |
| Classifier source check reads the v3 `model` key, hash wins over name | on branch | misleading start-up errors fixed | 03 |
| Audio-quality gate v2 (`SCORING_QUALITY_GATE`) | on branch, opt-in | SNR 10: native false "wrong" flags 1.0% → 0.2% (significant); clean audio unchanged; unusable audio withheld instead of blamed on the speaker | 04, 05 |
| Lexicon syllable counts | on branch | so762 articulation-rate error 0.214 → 0.115 syllables/s | 06 |
| Paired speaker-bootstrap + McNemar tooling | on branch | every claim above carries a 95% CI | 07 |
| Acoustic-model tournament | done | B + ZIPA-small fusion: non-native recall +0.056\*, wrong recall +0.068\*, AUC +0.013\*, equal precision, fewer native false flags, twice the wrong-call precision at SNR 5 (Python) | 08, 09 |
| Fusion served in Rust (`SCORING_ACOUSTIC=fusion-b-zipa`) | built and tested, off by default | Rust = Python on 8,528 / 8,528 phones; test half pooled wrong recall 0.881 → 0.920\*, so762 wrong recall 0.689 → 0.791\*; p95 271 ms; off-target catch 0.973 → 0.955 still to fix | 10 |

\* = paired bootstrap 95% CI excludes 0, frozen test half.

## Architecture (with the fusion flag on)

```
audio ─► quality gate (SNR, reverb) ─┬─► B wav2vec2-xlsr-53-espeak (INT8) ─► CTC posteriors ─► Viterbi alignment ─► GOP + segment features ─┐
                                     └─► Kaldi fbank ─► ZIPA-small CR-CTC ─► unit posteriors on B's phone spans ─► ZIPA features ───────────┤
                                                                                                                                               ▼
                                                                  GBDT v3 fused (3 levels, 2 calibrated heads) ─► strictness ─► phone / word / overall
free speech ─► Whisper large-v3-turbo (unchanged) ─► word timings ─► fluency (lexicon syllables), prosody
LLM coach explains detected errors only; it never produces a score.
```

## Model and dependency manifest

| artefact | source | licence | use |
|---|---|---|---|
| wav2vec2-lv-60-espeak-cv-ft (A, current default) | Hugging Face | Apache-2.0 | serving |
| wav2vec2-xlsr-53-espeak (B) | Hugging Face | Apache-2.0 | serving behind flag |
| ZIPA-small CR-CTC 500k | Hugging Face | CC BY 4.0 (attribution required) | serving behind flag |
| ZIPA -ns variants, POWSM | Hugging Face | CC BY-NC-SA / CC BY 4.0 | evaluation only, dropped |
| Whisper large-v3-turbo via whisper.cpp | OpenAI / ggml | MIT | serving (free speech) |
| speechocean762 | OpenSLR | CC BY 4.0 | train / dev / test |
| LibriSpeech | OpenSLR | CC BY 4.0 | native negatives |

Weights are never committed; their sha256 values are pinned in the serving manifest and checked at
start-up. No new Rust crates were added for the fusion.

ZIPA attribution to ship with the fusion: "ZIPA: A family of efficient models for multilingual phone
recognition (Zhu et al., ACL 2025), CC BY 4.0."

## Privacy
No learner audio, transcripts or keys were uploaded anywhere or passed to any MCP server. All
evaluation audio is public corpora or synthetic. Per-clip dumps stay on the Mac. No paid API was
called (budget decision 2026-12-10).

## Limitations
- **Real L2 coverage is narrow.** so762 is Mandarin-L1 only; other L1s are synthetic accents.
  L2-ARCTIC (Arabic, Hindi, Korean, Spanish, Vietnamese, Mandarin) needs Richard's form submission.
- **Reverb is unsolved.** Every model blames room echo on the speaker; the gate detects it but has no
  good correction.
- **Free-speech ASR was not re-tournamented.** Whisper turbo is unchanged; the Cohere Transcribe /
  Parakeet / Whisper large-v3 comparison and filler recall need labelled L2 free speech.
- **The intelligibility score is still fitted to so762 "total"**, a proxy, not listener judgements.
- **Retrain noise is about as large as single-model effects**, so every future candidate must be
  compared against a retrained control, never against the shipped classifier file.

## How to evaluate a future model
1. Export to ONNX, record its sha256 and licence in the serving manifest.
2. Stage 1: GOP-only features through `ml/tournament/bench.py` on the dev half.
3. Stage 2: retrain GBDT v3 on train only, tune `clear` thresholds on dev, score the frozen test half
   once, compare with `ml/accuracy/compare.py` against a retrained control (three seeds).
4. Recording conditions: `ml/accuracy/conditions.py --half test`, gate on.
5. Serve behind a flag, prove Rust-vs-Python parity, run `scoring accuracy-eval`, check every gate
   in `00-plan.md` and latency before turning the flag on.

## Still open
- Fusion: off-target catch regression (0.955 vs 0.973) before the flag is turned on; rerun the 108 database tests with Postgres up.
- L2-ARCTIC evaluation (Richard's form).
- Free-speech ASR tournament and filler detection.
- Reverb robustness.
