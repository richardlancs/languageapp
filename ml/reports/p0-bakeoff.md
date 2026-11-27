# P0-ML-1 Model bake-off

**Status:** the protocol and harness are ready, but **no measurements have been run**. Every result cell below marked PENDING still needs the downloads and installs listed at the end. The recommendation is provisional and rests only on published information and licences.

## Question

Which acoustic model gives us per-phone posteriors that are accurate on Asian-L1 accented English, fast enough for the 600 ms p95 budget (about 150 ms for recognition on a GPU), and licensed for commercial use?

## Candidates

| ID | Model | Job | Size | Licence | Notes |
|---|---|---|---|---|---|
| A | [facebook/wav2vec2-lv-60-espeak-cv-ft](https://huggingface.co/facebook/wav2vec2-lv-60-espeak-cv-ft) | Phoneme CTC | about 315 M params (large), about 1.26 GB | Apache-2.0 (model card metadata) | Pretrained on English LibriLight, fine-tuned for multilingual espeak phones on Common Voice. Xu, Baevski & Auli, [arXiv 2109.11680](https://arxiv.org/abs/2109.11680) |
| B | [facebook/wav2vec2-xlsr-53-espeak-cv-ft](https://huggingface.co/facebook/wav2vec2-xlsr-53-espeak-cv-ft) | Phoneme CTC | about 315 M params, about 1.26 GB | Apache-2.0 | Multilingual pretraining (XLSR-53). It may handle accented input better than A, which is what we will test |
| C | Allosaurus (universal phone recognizer, CMU) | Phone recognition | Small | **Not yet verified**: check the repository LICENSE before use | Language-independent phones. Useful as a low-cost CPU comparison point |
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

## Results

| Model | PER native | PER L2 | MDD F1 (L2-ARCTIC) | MDD F1 (so762) | GPU ms / 4 s | CPU ms / 4 s (INT8) | VRAM | Licence OK |
|---|---|---|---|---|---|---|---|---|
| A | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | Yes |
| B | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | Yes |
| C | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | Verify |
| D | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | PENDING | Yes |
| Azure | n/a | n/a | PENDING | PENDING | n/a | n/a | n/a | Eval only |

## Provisional recommendation

Start Phase 1 with **candidate A, `wav2vec2-lv-60-espeak-cv-ft`**, served through ONNX Runtime on a GPU, with its CTC head retrained on our 39 phones. Keep **D** as the CPU and low-cost path. Three reasons support this:

- It has a permissive licence.
- Its English pretraining should give the best native baseline.
- One CTC model provides both alignment and recognition, which is the pipeline in `sections/speech-ai-models.md`.

Change this to B if B's L2 MDD F1 is at least 0.03 higher. Change it to D if A cannot meet 150 ms on the target GPU.

**Proposed decision-log entry** for `docs/01-roadmap-and-phases.md` (it is not edited here because that file belongs to another owner): *"P0-ML-1: provisional acoustic model wav2vec2-lv-60-espeak-cv-ft (Apache-2.0), to be confirmed by measured bake-off results. L2-ARCTIC is evaluation-only (CC BY-NC)."*

## Needed to run this (requires Richard's approval)

| Item | Approximate size | Licence | Why |
|---|---|---|---|
| Python env: torch, torchaudio, transformers, onnxruntime, jiwer | about 2.5 GB | BSD / Apache | Harness and export |
| Model A and model B weights | about 1.3 GB each | Apache-2.0 | Candidates |
| Allosaurus model | about 100 to 400 MB (to be confirmed) | To be confirmed | Candidate C |
| speechocean762 | about 1 GB (to be confirmed) | CC BY 4.0 | L2 test |
| L2-ARCTIC | about 10 GB (to be confirmed), behind a download form | CC BY-NC 4.0 | MDD test |
| LibriSpeech test-clean | about 350 MB | CC BY 4.0 | Native PER |
| MFA plus its English model | about 1 GB | MIT | Alignment reference |
| TIMIT | | **Paid** LDC licence | Optional; LibriSpeech can stand in |
| Azure Speech | about $1 per hour of audio (unverified) | **Paid** API | Commercial baseline, optional |
| Rust toolchain (rustup) | about 1 GB | MIT / Apache | ort spike |
| GPU host | **Paid** | | GPU latency numbers |
