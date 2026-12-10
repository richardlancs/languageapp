# Engine rebuild plan

Goal: the most accurate, defensible pronunciation engine we can verify. Baseline: `main` at `ae97896`.

## Where work runs
- Models, data (so762, accent ladder) and Metal live on Richard's Mac; the full scorecard and the
  tournament run there.
- This cloud container has no GPU and cannot reach huggingface.co or openslr.org; it is used for code,
  docs and model-free tests.

## Stages
1. **Audit + baseline** (`01-engine-audit.md`): re-run the 5A scorecard on `ae97896`, add per-L1,
   per-condition and repeatability rows.
2. **Evaluation set v2**: add real non-zh L2 speech for evaluation only (L2-ARCTIC, CC BY-NC; Speech
   Accent Archive, CC BY-NC-SA), recording-condition variants (gain, noise, codec, distance-like
   reverb) of held-out clips, and free-speech clips with labelled fillers. Splits by speaker. The
   held-out test half stays frozen.
3. **Tournament, acoustic model**: A vs B (XLSR-53) vs ZIPA-CTC vs POWSM-CTC vs ensembles, each with
   the GBDT retrained on its own features (train split only). Metric: real-L2 non-native recall at
   fixed precision, per L1, plus native false flags.
4. **Tournament, free-speech ASR**: Whisper turbo vs Cohere Transcribe 2 / Nano vs Parakeet vs
   Granite; paid APIs only within an approved budget.
5. **Measurement fixes**: lexicon syllables, filler detection, VAD comparison (energy vs Silero),
   each with a before/after test.
6. **Held-out evaluation and paired bootstrap** on the frozen test half.
7. **Integrate** behind config flags, versioned results, schema changes coordinated with the UI thread.

## Budget decision (2026-12-10)
Richard chose **free and local models only**. Paid providers (Scribe, AssemblyAI, Deepgram, OpenAI,
Google, Azure, Speechmatics, paid LLM comparisons) appear only as literature figures, marked
unverified. No paid API call is made in this rebuild without a new decision.

## Acceptance gates (fixed before results)
- Real-L2 non-native phone recall +0.05 or more at equal or better precision, paired bootstrap 95% CI
  excluding 0, on the held-out half.
- No L1 subgroup with real speech regresses by more than 0.02 recall.
- Every "not too strict" guard in `docs/phase5a-accuracy-plan.md` §2 still passes.
- Read-aloud p95 latency at most 600 ms on the reference CPU config.
- Free speech: mispronounced words marked good goes down, WER on L2 read speech does not go up.
