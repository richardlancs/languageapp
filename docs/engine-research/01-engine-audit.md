# ClearSpeak engine audit (baseline before the engine rebuild)

Status: first pass, 2026-12-10, read from the code on `main` at `ae97896`. Numbers quoted here come
from earlier measured reports in the repo (each one cited); nothing in this file is newly measured.
The baseline re-run on Richard's Mac (where the models and data live) is the next step.

## 1. What ClearSpeak is

An English pronunciation coach for learners whose first language is Asian (zh, yue, ja, ko, vi, hi,
and others). The core product loop is **read-aloud scoring**: the learner reads a known item and the
engine says, sound by sound, whether it was native-like, accented ("close") or wrong. Secondary
features: **free speech** (answer a prompt; ASR finds the words, then the same phone scorer runs),
**prosody** (lexical stress, sentence stress, rhythm, intonation), **fluency measures** (from word
timings), an **intelligibility score**, an **LLM coach** that explains already-detected errors, an
**LLM conversation partner**, and weekly **reports**.

This matters for model choice: ClearSpeak is first a **phone-level mispronunciation detection (MDD)**
system and only second an ASR system. General ASR leaderboards measure the opposite skill (recover
the intended words despite accent), so they cannot pick the core model on their own.

## 2. Baseline pipeline

```
                         ┌──────────────── read-aloud (core) ─────────────────┐
 audio ─► decode/resample (symphonia, rubato, 16 kHz mono) ─► energy VAD trim, SNR, clipping
          │
          ├─► acoustic model A: facebook/wav2vec2-lv-60-espeak-cv-ft (ONNX, INT8 in dev)
          │      CTC posteriors over espeak IPA, 20 ms frames, mapped to 39 ARPAbet
          │
 target text ─► G2P (curated lexicon / CMUdict, neural fallback) ─► expected phones (+ L1 variants)
          │
          ├─► CTC Viterbi forced alignment (Rust)            ┐
          ├─► free CTC phone decode (greedy + phone-loop)   ├─► GOP + LR + free-phone features
          │                                                  ┘
          ├─► utterance check (matched / partial / off_target / no_speech)
          ├─► GBDT classifier v3 (two heads: p_accented, p_wrong), isotonic calibration
          │      thresholds per strictness (intelligible / clear / near_native)
          ├─► strict mapping (crates/strict): phone level → phone/word/overall scores
          ├─► prosody: pYIN-style F0 + energy + durations → linear stress model, nPVI rhythm
          └─► intelligibility: additive model + isotonic, fitted to so762 sentence "total"
                                                       │
                                                       ▼
                                  ScoringResult (proto/openapi) ─► engine (mastery) ─► UI
                                                       │
                     LLM coach (Claude, only explains findings; JSON; guard checks words/phones)

                         ┌──────────────── free speech ───────────────────────┐
 audio ─► energy VAD chunking (≤30 s) ─► Whisper large-v3-turbo (whisper.cpp, greedy, T=0,
          no_context, English forced, per-token probs) ─► word triage (no_speech / low ASR conf /
          OOV / audio quality / alignment failed) ─► runs of words scored as read speech ─►
          optional strict free-phone check ─► fluency metrics from word timings
```

## 3. Inventory of models and settings

| Stage | Model / algorithm | Where | Kind |
|---|---|---|---|
| Decode, resample | symphonia + rubato | `crates/audio` | deterministic |
| VAD (read + free) | adaptive energy threshold, 20 ms frames | `crates/audio/src/dsp.rs`, `crates/freespeech/src/vad.rs`, `crates/verify/src/vad.rs` | heuristic |
| SNR, clipping | percentile energy SNR, clipped-sample fraction | `crates/audio/src/dsp.rs` | measurement |
| Acoustic model | wav2vec2-lv-60-espeak-cv-ft (Apache-2.0), ONNX, INT8 dev | `crates/inference`, `ml/export` | ML |
| G2P | curated lexicon + CMUdict, neural fallback | `crates/speech/src/lexicon.rs` | lookup + ML |
| Alignment | CTC Viterbi | `crates/speech/src/align.rs` | deterministic over ML posteriors |
| Free decode | greedy + phone-loop beam with bigram prior | `crates/speech/src/recognise.rs` | deterministic over ML posteriors |
| Phone classifier | GBDT v3 (`ml/mdd/model/mdd-gbdt-v3.json`), two calibrated heads | `crates/mdd` | ML, trained on so762 + synthetic accents |
| Score mapping | strict mapping, graded overall fitted to so762 experts | `crates/strict` | fitted formula |
| Prosody | F0 track + linear stress model + nPVI | `crates/scoring/src/prosody.rs`, `crates/speech/src/pitch.rs` | measurement + small fitted model |
| Intelligibility | additive + isotonic, `intel-v0.1.0-so762` | `crates/intelligibility` | fitted to a proxy (so762 "total"), no listener panel |
| Free-speech ASR | Whisper large-v3-turbo ggml (MIT), greedy, T=0, `no_context` | `crates/asr` | ML |
| Fluency | WPM over first→last word span; articulation rate over span minus pauses ≥ 250 ms; syllables from spelling | `crates/freespeech/src/fluency.rs` | measurement on ASR timings |
| Coach | Claude (`LLM_MODEL`, Haiku-class), JSON reply, guard | `crates/llm`, `content/coach/system_prompt.md` | LLM, explains only |
| Conversation | Claude or Ollama, temperature 0.6, guard | `crates/conversation` | LLM |

The engine already follows the brief's key rule: **no LLM produces a number**. Every score and verdict
comes from the acoustic model, alignment, the classifier or a fitted formula. The LLM coach is told
to talk only about listed findings and a guard checks the words and phones it mentions.

## 4. Measured state (from existing reports, not re-run yet)

Source: `docs/phase5a-results.md`, scorecard `qa/accuracy/int/v3-graded-clear.json`, accent-ladder
benchmark (3,384 clips: so762, synthetic Kokoro accents, LibriSpeech native, negatives).

| Measure | Value | Note |
|---|---|---|
| Non-native phones caught, **real L2 speech (so762)**, recall / precision | **0.55 / 0.53** | the real weak point |
| Wrong phones caught, real L2 speech | 0.73 / 0.43 | |
| Same, pooled with synthetic accents | 0.81 / 0.83 | inflated: synthetic accents are easy |
| Native phones flagged wrong / accented | 0.6% / 0.3% | good |
| Off-target audio caught | 97.3% | shuffled words 85% |
| Free speech: mispronounced words marked good | 33% | gate 15% |
| so762 bottom-quartile speakers, median overall | 61 (experts 58) | |
| Latency p95, CPU 4 threads | 282 ms | |
| Whisper WER vs prompt, read clips | 37.5% | unsplit (normalisation vs misrecognition), P5-ML-1 open |
| Stress verdicts | hidden (recall 0) | |
| Per-L1 | only zh is real speech | hi/ja/ko/vi/yue numbers are synthetic |

## 5. Weaknesses found (ranked by expected effect on accuracy)

1. **Acoustic evidence is the ceiling.** Model A (2021) is the only acoustic model in production.
   Real-L2 recall/precision near 0.55 is classifier-limited by the posteriors it gets. Newer phone
   recognisers (ZIPA-CTC, POWSM-CTC, XLSR-53; see `02-research-snapshot.md`) report lower phone
   feature error on L2-ARCTIC than LV-60, and no product-side test exists yet. Model B and
   L2-ARCTIC were blocked on decision D-A.3.
2. **Real-speech evaluation covers one L1.** Every real-speech number is Mandarin (so762, half
   children). L2-ARCTIC (hi, ko, vi, zh, ar; CC BY-NC, evaluation only) and Speech Accent Archive
   would add real non-zh speakers for evaluation.
3. **Free speech scores what Whisper thinks was meant.** Whisper normalises accented speech toward
   the intended word (C7 in the 5A plan); the strict free-phone check recovers part of it (57% → 33%
   missed). A verbatim, timestamped ASR with low hallucination may change both the miss rate and the
   37.5% WER.
4. **Filled pauses are probably undercounted.** `filled_pause_count` counts "um/uh" only when Whisper
   writes them, and Whisper usually drops fillers (Whisper has no verbatim switch; see arXiv
   2503.06924). Hypothesis, to be measured on clips with labelled fillers.
5. **Syllables for articulation rate come from spelling** (`fluency::syllables`), not from the
   lexicon the engine already has. Cheap to fix and testable against CMUdict counts.
6. **VAD is energy-based everywhere.** The plan named Silero VAD; the code uses an adaptive energy
   threshold. Noise robustness of VAD-dependent decisions (no_speech, trimming, pauses) is unmeasured.
7. **Intelligibility is fitted to a proxy.** so762's sentence "total" is not listener intelligibility;
   the report says so. The UI should not present it as intelligibility until a listener panel exists.
8. **Stress verdicts have recall 0** and are hidden; prosody accuracy is unvalidated on non-zh speech.
9. **Repeatability, recording-condition bias (mic distance, gain, noise) and accent subgroup bias**
   are not part of the scorecard.

## 6. What is measured, what is heuristic, what is LLM

- Measured: SNR, clipping, durations, F0, energy, pauses, word/phone timings.
- ML: acoustic posteriors, ASR words, G2P fallback, classifier probabilities.
- Heuristic or fitted formula: VAD thresholds, triage rules, score mapping, strictness thresholds,
  intelligibility, rhythm score, syllable counting.
- LLM: coach wording and conversation replies only. No LLM-generated numbers.

## 7. Baseline preservation

The baseline is `main` at `ae97896`. Its scorecards are committed in `qa/accuracy/int/` and
`qa/accuracy/baseline-main.json`. Every engine change in this rebuild is reported as a scorecard
diff against a fresh re-run of `ae97896` on the same machine.
