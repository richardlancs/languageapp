# Research snapshot: candidate models (2026-12-10)

Literature and provider figures only. Nothing here is verified on ClearSpeak data yet; each row is a
candidate for the tournament, not a conclusion. Provider claims are marked as such.

## A. Phone recognition / MDD (the core of the product)

| Candidate | What it is | Evidence | Status |
|---|---|---|---|
| wav2vec2-lv-60-espeak-cv-ft (model A, current) | wav2vec2 large, espeak phones | PRiSM: PFER on L2-ARCTIC perceived phones listed as W2V2P-LV60 | baseline |
| wav2vec2-xlsr-53-espeak-cv-ft (model B) | XLSR-53 pretraining | PRiSM L2-ARCTIC PFER 9.9 | candidate |
| ZIPA-CTC / ZIPA-CTC-NS | Efficient multilingual phone recognisers (ACL 2025) | PRiSM L2-ARCTIC PFER **9.7** (best), Speech Accent Archive 8.9 (NS) | candidate, check licence + ONNX export |
| POWSM / POWSM-CTC | Phonetic open Whisper-style foundation model (arXiv 2510.24992) | PRiSM L2-ARCTIC PFER 10.3 (CTC) | candidate |
| Gemini 2.5 Flash, Qwen3-Omni (audio LLMs) | Prompted zero-shot phone transcription | PRiSM PFER 12.7 / 11.9: worse than CTC phone models | evidence against using audio LLMs for phone verdicts |
| L1-aware MDD (MDD-LSSG, CAT-GCN-MDD) | XLSR encoder + L1 confusion graph | L2-ARCTIC detection F1 59.5 / 58.2 (arXiv 2606.05569) | research; no code. ClearSpeak already uses L1 variants |
| CROTTC-IF | Optimal-transport alignment + implicit mispronunciation LM | L2-ARCTIC F1 71.8 (arXiv 2604.22133) | research; check code |
| Azure Pronunciation Assessment | Commercial reference | Paid; MS forum threads report phoneme-level inaccuracies | reference only, needs budget |

Sources: [PRiSM](https://arxiv.org/html/2601.14046), [ZIPA](https://aclanthology.org/2025.acl-long.961/),
[POWSM](https://arxiv.org/html/2510.24992), [MDD-LSSG](https://arxiv.org/pdf/2606.05569),
[CROTTC-IF](https://pith.science/paper/2604.22133),
[Azure PA limitations](https://learn.microsoft.com/en-us/azure/foundry/responsible-ai/speech-service/pronunciation-assessment/characteristics-and-limitations-pronunciation-assessment).

Takeaway: the most promising cheap win is swapping or ensembling the CTC phone model (ZIPA, XLSR-53,
POWSM-CTC) under the existing GBDT, because the classifier is already built for posterior features.
PRiSM's PFER gaps are small (9.7 vs 9.9 vs 10.3), so only a test on our own scorecard decides.

## B. Free-speech ASR (verbatim, timestamps, accents)

| Candidate | Open ASR avg WER (provider / leaderboard) | Licence / price | Notes |
|---|---|---|---|
| Whisper large-v3-turbo (current) | v3: 7.84% | MIT, local | no verbatim switch; drops fillers; hallucinates on silence |
| Cohere Transcribe 2 (2B) / Nano (450M) | 4.39% / 5.22% (reported 2026-12-08) | Apache-2.0, local | verbatim mode keeps fillers and repetitions; word timestamps from encoder heads; 0% words on non-speech clips (HushBench) |
| Nemotron 3.5 Transcribe | 5.51% | NVIDIA open | check licence |
| Granite Speech 4.1 2B (+plus) | 5.33% | Apache-2.0 | plus: word timestamps |
| Canary-Qwen-2.5B | 5.63% | CC-BY-4.0 | English |
| Qwen3-ASR-1.7B | 5.76% | Apache-2.0 | separate forced aligner |
| Parakeet TDT 0.6B v3 | 6.32% | CC-BY-4.0 | fast, word timestamps |
| ElevenLabs Scribe v3 | provider: 27% fewer errors than v2 | $0.20/h API | US processing by default; zero retention enterprise only |
| AssemblyAI, Deepgram, Speechmatics, OpenAI, Google, Azure | see arXiv 2503.06924 for L2-ARCTIC MER | paid | AssemblyAI and Deepgram omit fillers by default |

Sources: [MarkTechPost open ASR survey](https://www.marktechpost.com/2026/07/23/best-open-speech-recognition-asr-models-in-2026-wer-languages-latency-and-license-compared/),
[Cohere Transcribe 2](https://neurohive.io/en/news/cohere-transcribe-2-open-weight-speech-recognition/),
[Non-native ASR and disfluency](https://arxiv.org/html/2503.06924v2),
[Scribe v3](https://datanorth.ai/news/elevenlabs-scribe-v3-claims-27-fewer-transcription-errors-than-v2).

Takeaway: leaderboard WER rewards recovering intended words. For ClearSpeak the relevant ASR tests are
(1) WER on L2 speech, (2) filler and repetition recall in verbatim mode, (3) words hallucinated on
silence and noise, (4) timestamp error, (5) how often an accented mispronunciation is "corrected" to
the intended word. A local Apache-2.0 model with a verbatim mode (Cohere Transcribe 2 / Nano) is the
first candidate to test against Whisper; paid APIs only with a budget.

## C. Reasoning models (coach, conversation, reports)

Their job is wording, not judging; the measurable criteria are grounding (no sound or word not in the
findings), guard pass rate, contradiction with on-screen verdicts, language correctness, length and
latency. To compare on a frozen set of findings with an existing guard as the automatic check, plus
a human-rated subset. Audio LLMs are not candidates for phone verdicts (section A).
