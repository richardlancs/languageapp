# Section brief: Speech AI and models

**Owner:** ML lead / ML agents
**Read first:** `docs/02-system-architecture.md` (`ScoringResult` contract, latency budget), `sections/content-and-curriculum.md` (phoneme inventory, L1 profiles)

## Mission

Given audio and the text the learner meant to say, tell us, for each sound, whether it was produced as intended English, what was produced instead, and how sure we are. Later, do the same for stress, rhythm, intonation and free speech. Do it in Rust, in well under a second, for a few cents per learner per month.

## Ground rules

1. **Rust in the request path.** Models are trained/fine-tuned in Python (`ml/`), exported to ONNX, and served by the Rust `scoring` service through ONNX Runtime (`ort` crate). `candle` is the fallback if an op is unsupported. No Python process at serving time.
2. **Silence beats wrong feedback.** Every phone verdict carries a confidence. Below the threshold the UI shows no verdict. A false "you said it wrong" is worse than missing a real error.
3. **Every model is versioned.** `model_version` is stored with every result so we can re-score and compare.
4. **Licences checked before use.** Several speech datasets are research-only. P0-ML-1 records the licence of every model and dataset and whether it allows commercial use.

## The scoring pipeline (read-speech, Phase 1)

```
audio (16 kHz mono) ──► VAD trim ──► acoustic model (CTC phoneme posteriors per 20 ms frame)
target text ──► G2P (lexicon, then neural fallback) ──► expected phone sequence (+ L1 variants)
                                    │
            CTC forced alignment (Viterbi, in Rust) ──► phone boundaries
                                    │
   GOP features per phone (log-posterior ratio, duration, competing-phone posteriors)
                                    │
   Mispronunciation classifier (small GBDT/MLP, ONNX) with L1 prior ──► PhoneScore{error, score, confidence}
                                    │
                         word + utterance aggregation ──► ScoringResult
```

Why this design: one acoustic model gives both alignment and recognition, so there is no Kaldi/MFA dependency at runtime. Expanding the expected sequence with **L1-specific variants** (for example `TH → S` for Mandarin, `R → L` for Japanese) lets the aligner tell us *which* wrong sound was made, not only that the right one was missing.

## Model choices (candidates to confirm in the P0-ML-1 bake-off)

| Job | First choice | Alternatives to test | Runs where |
|---|---|---|---|
| Voice activity detection | Silero VAD (ONNX, MIT) | WebRTC VAD | CPU, in scoring service; also in browser for UX |
| Acoustic model / phoneme recognizer | wav2vec 2.0 or WavLM large, CTC head fine-tuned to our 39 ARPAbet phones (start from a public phoneme-CTC checkpoint such as `wav2vec2-lv-60-espeak-cv-ft` or `wav2vec2-xlsr-53-espeak-cv-ft`, then fine-tune on TIMIT + L2 data) | HuBERT large; a smaller distilled model for CPU | GPU (CUDA EP); CPU INT8 variant for dev and cost tests |
| Forced alignment | CTC Viterbi alignment over the acoustic model output, implemented in the `speech` crate | Montreal Forced Aligner (offline only, for annotation and benchmark ground truth) | Rust, CPU |
| G2P | CMUdict lexicon lookup (curated items are pre-phonemised and human-reviewed) + neural G2P fallback for out-of-vocabulary words, exported to ONNX | Rule-based fallback | Rust, CPU |
| Mispronunciation classifier | Gradient-boosted trees or a 2-layer MLP over GOP features + L1 one-hot, ONNX | Fine-tuned end-to-end MDD head on the acoustic model (Phase 2) | Rust, CPU |
| Pitch tracking (Phase 2) | pYIN or RAPT implemented in Rust | CREPE-tiny / FCPE (ONNX) | Rust, CPU |
| Stress / prosody classifier (Phase 2) | Features (F0, energy, duration per syllable from alignment) → small classifier | Learned prosody encoder | Rust, CPU |
| ASR for free speech (Phase 3) | Whisper large-v3-turbo through `whisper-rs` (whisper.cpp) or `candle` | Distil-Whisper; Parakeet/Canary (via ONNX) | GPU |
| TTS reference audio (offline batch) | High-quality open TTS with commercial licence (for example Kokoro) or a commercial TTS whose terms allow redistribution of generated audio; human voice actor recordings for minimal pairs | | Offline, results stored in object storage |
| TTS for conversation (Phase 3) | Streaming commercial TTS or self-hosted open TTS | | API or GPU |
| LLM coach (Phase 2) | Claude Haiku 5.5 (`claude-haiku-5-5`) for per-attempt tips: fast and cheap | Claude Sonnet 5.5 | API |
| LLM conversation partner + weekly reports (Phase 3) | Claude Sonnet 5.5 (`claude-sonnet-5-5`) | Claude Opus 5.5 for report quality if cost allows | API |
| Benchmark baseline only | A commercial pronunciation-assessment API (for example Azure Pronunciation Assessment) | | Eval only, not in product |

Confirm current model IDs, pricing and licences during Phase 0; this table is the starting hypothesis.

## Data

| Dataset | Use | Licence note (verify in P0-ML-1) |
|---|---|---|
| speechocean762 | Phone/word/sentence scores from Mandarin-L1 speakers; core training + benchmark | Open (CC BY 4.0) |
| L2-ARCTIC | Annotated mispronunciations; L1s incl. Mandarin, Hindi, Korean, Vietnamese | Check commercial terms |
| TIMIT | Native phone-labelled reference for fine-tuning | LDC licence required |
| LibriSpeech, Common Voice (English, incl. accented contributors) | Robustness, native baseline | Open |
| ERJ (Japanese English read speech) and similar Japanese/Cantonese/Thai L2 corpora | Fill L1 gaps | Check availability and terms |
| Our own consented user audio (Phase 2+) | Fine-tuning on real learners | Opt-in consent only; see security doc |
| Our annotated benchmark (P0-QA-1) | The number we optimise | Owned |

---

## Phase 0

### P0-ML-1 Model bake-off
Evaluate 3 or more acoustic model candidates on the benchmark sets above for: phone error rate on native and L2 speech, mispronunciation detection F1, latency (GPU and CPU), memory, licence. Include the commercial baseline for reference.
**Deliverable:** `ml/reports/p0-bakeoff.md` with a recommendation and the decision recorded in the roadmap decision log.

### P0-ML-2 Rust inference spike
In a throwaway crate: load the chosen model's ONNX export with `ort`, run on a WAV, print per-frame phone posteriors, run CTC Viterbi alignment against a known phone sequence, print boundaries. Measure latency on the target GPU and on a laptop CPU.
**Done:** under 300 ms on target GPU for 4 s audio; alignment boundaries within 40 ms of MFA on 20 test files.

---

## Phase 1

### P1-ML-1 Scoring service v1
Build `crates/speech` (audio utils, G2P, CTC alignment, GOP) and `crates/inference` (ONNX session pool, model registry, warmup, batching) and the `crates/scoring` gRPC binary implementing `proto/scoring.proto`:
```
rpc ScoreReadSpeech(ScoreRequest{audio_ref | audio_bytes, target_text, expected_phones?, l1, accent}) returns (ScoringResult)
```
Dynamic micro-batching (collect up to N requests or 10 ms) on GPU. Health and readiness endpoints. Model hot-swap by version.
**Done:** meets latency budget; deterministic output for the same input and model version; load test 50 concurrent requests per GPU.

### P1-ML-2 Mispronunciation classifier
Train in `ml/` on GOP features from speechocean762 + L2-ARCTIC, with L1 as a feature. Calibrate probabilities (isotonic) so `confidence` means something. Export to ONNX. Choose the confidence threshold that keeps false-error rate under 10%.
**Done:** F1 ≥ 0.65 on benchmark v0; calibration curve in report.

---

## Phase 2

### P2-ML-1 Prosody scorer
From alignment: syllabify (using lexicon stress marks), compute per-syllable F0, energy and duration. Score lexical stress (correct syllable), sentence/nuclear stress for marked items, rhythm (normalised pairwise variability index vs. native reference), and intonation (contour shape vs. reference TTS/human). Return `ProsodyScore`.
**Done:** lexical stress accuracy ≥ 85% vs. annotators.

### P2-ML-2 Fine-tune on L2 data
Fine-tune the acoustic model on L2 corpora plus consented user audio with confident labels (and a human-labelled subset). Shadow-deploy new versions; promote only if the benchmark improves and no L1 group regresses.
**Done:** F1 +0.05 over P1 model; per-L1 breakdown shows no regression.

---

## Phase 3

### P3-ML-1 Free-speech pipeline
ASR gives the words the learner intended (Whisper tends to normalise accented speech toward intended words, which is what we want for a target). Align recognised words to audio, run the read-speech pipeline per segment, and mark low-ASR-confidence regions as "not scored."
**Done:** works on 60 s answers within 3 s of end-of-speech.

### P3-ML-2 Intelligibility score
Collect listener ratings (native and fluent listeners transcribe and rate clips). Fit a calibrated model from phone, prosody and fluency features to a 0–100 intelligibility score.
**Done:** Pearson r ≥ 0.7 with listener panel on held-out clips.

## Cost notes

A single modern inference GPU can serve the acoustic model for many thousands of sentence attempts per hour with micro-batching. The LLM coach is called only on attempts that have errors and its output is cached by `(L1, error pattern)`, which should keep LLM spend a small share of the per-learner cost target in the vision doc.
