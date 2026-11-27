# P0-ML-1 Model bake-off

**Status:** measured on 2026-11-27 on an Apple M5 Max (CPU only, 4 threads). The decision is recorded below. GPU latency and the L2-ARCTIC per-L1 MDD numbers are still open, as noted under "Not yet measured".

## Question

Which acoustic model gives us per-phone posteriors that are accurate on Asian-L1 accented English, fast enough for the 600 ms p95 budget (about 150 ms for recognition on a GPU), and licensed for commercial use?

## Candidates

| ID | Model | Job | Size | Licence | Notes |
|---|---|---|---|---|---|
| A | [facebook/wav2vec2-lv-60-espeak-cv-ft](https://huggingface.co/facebook/wav2vec2-lv-60-espeak-cv-ft) | Phoneme CTC | about 315 M params (large), about 1.26 GB | Apache-2.0 (model card metadata) | Pretrained on English LibriLight, fine-tuned for multilingual espeak phones on Common Voice. Xu, Baevski & Auli, [arXiv 2109.11680](https://arxiv.org/abs/2109.11680) |
| B | [facebook/wav2vec2-xlsr-53-espeak-cv-ft](https://huggingface.co/facebook/wav2vec2-xlsr-53-espeak-cv-ft) | Phoneme CTC | about 315 M params, about 1.26 GB | Apache-2.0 | Multilingual pretraining (XLSR-53). It may handle accented input better than A, which is what we will test |
| C | Allosaurus (universal phone recognizer, CMU) | Phone recognition | Small | GPL-3.0 (checked via GitHub API) | Language-independent phones. Useful as a low-cost CPU comparison point |
| D | Base-size phoneme CTC (wav2vec2-base, about 95 M params, fine-tuned by us on TIMIT plus speechocean762) | Phoneme CTC | about 360 MB fp32, about 95 MB INT8 | Apache-2.0 base | This is the CPU and cost candidate. It needs a short fine-tune, so it is measured last in Phase 0 |
| R | Montreal Forced Aligner | Alignment reference only | | MIT | Offline ground truth for boundary accuracy, never deployed |
| ASR | Whisper large-v3-turbo | Free-speech ASR (Phase 3) | about 809 M | MIT | Only tracked here; there is no Phase 1 decision to make |
| Baseline | Azure Pronunciation Assessment | Commercial reference | API | Paid | Microsoft docs say it [bills the same as speech to text](https://learn.microsoft.com/en-us/azure/ai-services/speech-service/how-to-pronunciation-assessment). A forum thread quotes about $1 per audio hour (unofficial). It runs only with Richard's approval |

A and B emit espeak IPA labels. [`ml/bakeoff/phone_map.py`](../bakeoff/phone_map.py) maps them onto our 39 ARPAbet phones, and the harness counts unmapped labels so we can see what the mapping loses. In Phase 1 the chosen model gets a CTC head retrained directly on the 39 phones.

## Data

| Set | Use | Licence | Commercial use |
|---|---|---|---|
| [speechocean762](https://www.openslr.org/101) (OpenSLR 101) | Mandarin-L1 adults and children, with phone-level human scores. Main L2 test set | CC BY 4.0 on OpenSLR (some mirrors say Apache-2.0) | Yes, with attribution |
| [L2-ARCTIC](https://psi.engr.tamu.edu/l2-arctic-corpus/) | 24 speakers whose L1s include Mandarin, Hindi, Korean and Vietnamese. 150 utterances per speaker carry phone-level mispronunciation annotations. Standard MDD test set | CC BY-NC 4.0 | **No**, unless we get permission from the authors. We may use it for evaluation, but not to train a product model without that permission |
| TIMIT | Native phone-labelled PER baseline | LDC licence, paid | Needs purchase |
| LibriSpeech test-clean | Native robustness check | CC BY 4.0 | Yes |
| benchmark-v0 (P0-QA-1) | Our own target number | Owned | Yes |

There is a gap: none of these sets covers Japanese or Cantonese L1 with phone labels. The QA benchmark has to fill it.

## Metrics and protocol

1. **PER** (phone error rate), measured separately on native speech (LibriSpeech or TIMIT) and on L2 speech (speechocean762 and L2-ARCTIC), and broken down by L1.
2. **MDD precision, recall and F1** using the standard L2-ARCTIC protocol: canonical, annotated and recognized sequences are aligned per canonical phone. Diagnosis accuracy (the right wrong phone) is reported as well. The code is in [`metrics.py`](../bakeoff/metrics.py) and has unit tests.
3. **Latency**, normalised to a 4 s clip, p50 and p95, on (a) a target GPU (an L4-class card, to be decided with infra) and (b) a laptop CPU in fp32 and in INT8.
4. **Memory** (peak RSS and VRAM) and **parameter count**.
5. **Licence** of the model and of every dataset it was trained on.
6. **Alignment** (P0-ML-2): boundary error against MFA on 20 files. The target is 40 ms or less.

Commands are in [`ml/bakeoff/README.md`](../bakeoff/README.md). Each run writes `runs/<model>_<set>.json`.

## Results (measured 2026-11-27)

Test sets:
- **speechocean762 test**: 2,500 utterances, 47,369 canonical phones, 1,412 of them human-labelled wrong (mean expert score below 0.5).
- **LibriSpeech test-clean**: 300 seeded-random utterances, with native reference phones from CMUdict.

The raw outputs are `ml/runs/*.json`, which are kept out of git. They can be reproduced with the commands in `ml/bakeoff/README.md`.

### 1. Mispronunciation detection: the product method (forced alignment + GOP)

This follows the pipeline in `sections/speech-ai-models.md`: CTC forced alignment of the canonical phones, then a per-phone GOP score. The threshold was picked on 500 train-split utterances and applied unchanged to the test split. The script is `ml/bakeoff/gop_eval.py`.

| Model | Test AUC | Precision | Recall | **F1** | Threshold |
|---|---|---|---|---|---|
| A lv-60 | **0.904** | 0.286 | 0.441 | 0.347 | -7.13 |
| B xlsr-53 | 0.900 | 0.283 | 0.489 | **0.359** | -6.01 |

### 2. Free phone recognition

| Model | PER native (LibriSpeech) | PER L2 (so762, utterances with no wrong phones) | MDD F1 (so762, free decoding) | Non-English labels emitted |
|---|---|---|---|---|
| A lv-60 | **8.6%** | **31.4%** | 0.159 | 3,655 |
| B xlsr-53 | 11.6% | 32.3% | 0.156 | 692 |
| C Allosaurus | 24.5% | 56.3% | 0.104 | 2,288 |

Most of the L2 PER on "correct" utterances comes from mismatches between dictionary forms and connected speech. For example, the model hears `to` as `T AH` where CMUdict has `T UW`. Free decoding therefore over-flags errors, and its precision is below 0.09. That is why the product scores against the expected phones with GOP and does not compare free transcripts. It is also why L1-variant expansion and a trained classifier (P1-ML-2) are needed on top of raw GOP.

### 3. Latency and size (CPU, 4 threads, normalised to a 4 s clip)

| Model / runtime | p50 | p95 | Size | Notes |
|---|---|---|---|---|
| A, PyTorch | 148 ms | 163 ms | 316 M params | Free decoding over all 2,500 utterances |
| A, PyTorch with forced alignment and GOP | 148 ms | | | From `gop_eval.py` |
| B, PyTorch | 146 ms | 162 ms | 316 M params | |
| C, Allosaurus | **42 ms** | 48 ms | small | Weak accuracy |
| **A, ONNX Runtime fp32** | 168 ms | 172 ms | 1.26 GB (external data) | Max abs difference from PyTorch logits is 1.4e-4; argmax agreement 100% |
| **A, ONNX Runtime INT8** (MatMul only) | 156 ms | 159 ms | 358 MB | Argmax agreement 99.0% |

The ONNX export works through `ml/export/export_onnx.py`. The INT8 copy quantises only the MatMuls, because the weight-normalised positional conv has no initializer weights.

## Decision

**Adopt candidate A, `facebook/wav2vec2-lv-60-espeak-cv-ft` (Apache-2.0), served as ONNX.**

- **Why not B:** B is only 0.012 ahead on GOP F1, which is below the 0.03 bar we set in advance. A has a better AUC and is clearly better on native speech (8.6% vs 11.6% PER). That native advantage matters, because a native-like learner must not be flagged.
- **Why not C:** Allosaurus is ruled out on accuracy. It is also GPL-3.0.
- **Latency:** A already runs a 4 s clip in about 150 to 170 ms on a laptop CPU through ONNX Runtime, which is at the 150 ms recognition budget before any GPU. The GPU target of under 300 ms total is therefore not at risk.
- **Starting point for Phase 1:** GOP F1 is 0.35 at AUC 0.90. P1-ML-2 must lift this to F1 ≥ 0.65 on benchmark v0. The plan is a 39-phone CTC head fine-tuned on the speechocean762 train split (CC BY 4.0), L1 variant expansion, and the GBDT classifier over GOP features.

**Decision-log entry** (added to `docs/01-roadmap-and-phases.md`): *"P0-ML-1: acoustic model wav2vec2-lv-60-espeak-cv-ft (Apache-2.0) via ONNX Runtime; L2-ARCTIC evaluation-only (CC BY-NC)."*

## Not yet measured

- **GPU latency:** there is no GPU host yet, and renting one costs money. CPU numbers already meet the budget.
- **L2-ARCTIC per-L1 MDD:** the corpus sits behind a request form and is CC BY-NC. QA's benchmark plan covers the request to its authors.
- **Japanese and Cantonese L1:** no public corpus with phone labels exists, so these need our own consented recordings (P0-QA-1).
- **Candidate D (small distilled model):** this needs a fine-tune and is deferred to Phase 1, since A meets CPU latency already.
- **Azure baseline:** this is a paid API and was skipped.
- **Rust ort spike on the real model: done on 2026-11-27.** `spikes/ort-spike` loaded `A.onnx` through `ort` 2.0.0-rc.13 on the M5 Max CPU. It ran a 3.36 s speechocean762 clip (000030012, "MARK IS GOING TO SEE ELEPHANT") in **135 ms**, steady state after warm-up; the first run took 176 ms. That is under the 300 ms target without a GPU. CTC Viterbi alignment of all 21 phones took 0.04 ms. The lowest-scoring phones were the R in "mark" and the vowel in "to", both plausible for a Mandarin-L1 speaker.
- **Alignment boundaries against MFA:** not measured yet. CTC posteriors are peaky, so the spike reports spike positions, roughly 20 to 40 ms per phone, not full phone spans. Phase 1 needs a boundary-expansion step before the 40 ms MFA comparison makes sense.

## What was downloaded (approved by Richard on 2026-11-27)

| Item | Size | Licence | Where |
|---|---|---|---|
| Python 3.12 environment: torch, transformers, onnxruntime, onnxscript, allosaurus | about 2.5 GB | BSD / Apache / GPL-3.0 (allosaurus, used for evaluation only) | `ml/.venv312` (gitignored) |
| Models A and B | about 1.3 GB each | Apache-2.0 | Hugging Face cache |
| Allosaurus pretrained model | small | GPL-3.0 | inside the environment |
| speechocean762 | 521 MB | CC BY 4.0 | `ml/data` (gitignored) |
| LibriSpeech test-clean | 346 MB | CC BY 4.0 | `ml/data` |
| CMUdict | 3.6 MB | BSD-2 | `ml/data` |
| ONNX exports of A (fp32 and INT8) | 1.6 GB | Apache-2.0 | `ml/models` (gitignored) |

Not downloaded:
- L2-ARCTIC: needs a request form, and its licence is CC BY-NC.
- TIMIT: needs a paid LDC licence.
- MFA: needs a conda install.
- Azure: paid API.
