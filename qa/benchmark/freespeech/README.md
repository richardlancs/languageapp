# Free-speech benchmark (P3-ML-1)

Runner: `crates/freespeech/examples/freespeech_eval.rs`.

```sh
ML=/Users/richardlan/languageapp-phase0-speech-ai/ml
MODEL_PATH=$ML/models/A.onnx LEXICON_PATH=$ML/data/cmudict.dict \
cargo run --release -p clearspeak-freespeech --example freespeech_eval -- \
  --data $ML/data/speechocean762 --n 200 --answers 5 --asr oracle \
  --out qa/benchmark/freespeech/oracle-summary.json
```

Real Whisper (needs `cmake` on PATH to build, and the ggml model; `--features metal` for the Apple
GPU, `--features whisper` for CPU/BLAS). Progress is printed to stderr per clip:

```sh
set -a; source .env; set +a   # WHISPER_MODEL_PATH, MODEL_PATH, LEXICON_PATH, CLEARSPEAK_ML_DIR
ASR_PROVIDER=whisper cargo run --release -p clearspeak-freespeech --features metal \
  --example freespeech_eval -- --data $CLEARSPEAK_ML_DIR/data/speechocean762 \
  --n 199 --answers 5 --asr whisper --out qa/benchmark/freespeech/whisper-metal-summary.json
```

* `--asr oracle`: the ASR returns the prompt words at the read-speech alignment times
  (confidence 0.9). Measures the free-speech machinery only (VAD chunks, segments, per-run
  slicing, merge), not recognition.
* `--asr whisper`: the prompt is ignored; Whisper transcribes and words are matched to the prompt
  by LCS. Results below.

## Results, real Whisper (2026-11-28, Apple M5 Max, 128 GB, macOS, Metal backend)

`ggml-large-v3-turbo.bin` (whisper.cpp via whisper-rs 0.16, greedy, English forced, no hint, 4
threads), scorer `A.int8.onnx` + `mdd-gbdt-p1-v2`. 198 of the 199 clips were scorable by the
read-speech scorer (the one it rejects is skipped). Raw output: `whisper-metal-summary.json`.

| measure | value |
|---|---|
| word error rate vs prompt transcript (912 prompt words; plain lower-case, punctuation-stripped edit distance, no number or contraction normalisation) | 37.5 % |
| prompt words matched by LCS / scored | 616 (67.5 %) / 474 (52.0 %) |
| unscored words by reason | AsrConfidence 148, NoSpeech 98, AlignmentFailed 37, OutOfVocabulary 8 |
| word score Pearson, free vs read speech | 0.364 |
| phone verdict agreement, free vs read (1 519 phones) | 96.1 % |
| free-speech flags vs read-speech flags (P / R / F1) | 0.125 / 0.727 / 0.213 |
| vs human labels (1 136 phones): free speech and read speech | both 0 / 0 / 0 (no true positives) |

Latency per clip (198 clips, mean 3.4 s of audio; `score_answer` incl. VAD, Whisper and scoring):

| backend | clips | p50 | p95 | max | real-time factor |
|---|---|---|---|---|---|
| Metal (full run) | 198 | 456 ms | 754 ms | 1 288 ms | 0.14 |
| Metal (first 30) | 30 | 426 ms | 510 ms | 651 ms | 0.14 |
| CPU/BLAS (first 30) | 30 | 2 736 ms | 6 252 ms | 7 792 ms | 0.99 |

Metal is about 6.4x faster than CPU on this Mac and is the backend used for the full run. The full
Metal run takes about 95 s for the clips (plus about 5 min to load the model and score every clip
with the read-speech scorer first).

Five synthetic 60 s answers (Whisper transcribes the audio; the oracle words are unused):

| measure | value |
|---|---|
| batch `score_answer` wall time (whole 60 s) | p50 4 174 ms, max 6 054 ms (real-time factor 0.07) |
| streaming: final result after end of speech | p50 0.08 ms, max 668 ms (budget 3 000 ms) |
| streaming: processing per closed chunk | p50 758 ms, p95 1 130 ms |
| stream final == batch result | 5 / 5 |

Notes. Accuracy is poor for this corpus (non-native speakers, 2-3 s read utterances, many
single-word prompts): a third of the words are mis-recognised or dropped, and 148 words are left
unscored by the ASR-confidence gate, so the free-vs-read score correlation falls from 0.93 (oracle)
to 0.36. The vs-human-label rows are not comparable with the oracle table below: that run used
`A.onnx`, this one `A.int8.onnx` (the model in `.env`), and with real ASR neither pipeline flags
any phone that human experts marked wrong on the compared subset. The 60 s batch time is over the
3 s final-result budget, but streaming meets it (the work is done per chunk while the user speaks).
Pure digital silence makes Whisper emit "Thank you."; the pipeline's VAD keeps silence from it.
The CPU number is from the first 30 clips only (a full CPU run would take about 11 min).

## Results, oracle ASR (2026-11-28, M-series Mac, machine loaded by an ML training job)

199 speechocean762 test utterances as free speech, `A.onnx` + `mdd-gbdt-p1-v2`:

| measure | value |
|---|---|
| prompt words scored | 916 / 916 |
| word score Pearson, free vs read speech | 0.926 |
| phone verdict agreement, free vs read (2 893 phones, same expected phones) | 98.9 % |
| free-speech flags vs read-speech flags (P / R / F1) | 0.77 / 0.74 / 0.75 |
| vs human labels, 2 214 phones where lexicon = corpus phones (P / R / F1): free speech | 0.05 / 0.12 / 0.07 |
| same phones, read speech | 0.10 / 0.24 / 0.14 |

Five synthetic 60 s answers (test utterances joined with 600 ms pauses):

| measure | value |
|---|---|
| batch `score_answer` wall time (whole 60 s, from start) | p50 2 647 ms, max 3 208 ms |
| streaming: final result after end of speech | p50 0.1 ms, max 146 ms (budget 3 000 ms) |
| streaming: processing per closed chunk (about 6 s of audio) | p50 352 ms, p95 526 ms |
| stream final == batch result | 5 / 5 |

Notes. Phone labels in speechocean762 are rarely "wrong" on the phones where the lexicon matches
the corpus, so both F1 values are small and noisy; the free-speech pipeline loses about half of the
read-speech recall because each run is scored on a short slice (less context for the classifier's
segment features). The streaming final is fast because the tail after the last pause is short;
the worst case is a tail of `chunk_max_ms` (20 s) of unbroken speech, about 1.2 s at the measured
chunk rate. Whisper time is not included in the oracle numbers.
