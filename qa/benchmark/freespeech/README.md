# Free-speech benchmark (P3-ML-1)

Runner: `crates/freespeech/examples/freespeech_eval.rs`.

```sh
ML=/Users/richardlan/languageapp-phase0-speech-ai/ml
MODEL_PATH=$ML/models/A.onnx LEXICON_PATH=$ML/data/cmudict.dict \
cargo run --release -p clearspeak-freespeech --example freespeech_eval -- \
  --data $ML/data/speechocean762 --n 200 --answers 5 --asr oracle \
  --out qa/benchmark/freespeech/oracle-summary.json
# Real Whisper (needs cmake to build and the model file):
#   ASR_PROVIDER=whisper WHISPER_MODEL_PATH=~/clearspeak-models/whisper/ggml-large-v3-turbo.bin \
#   cargo run --release -p clearspeak-freespeech --features whisper --example freespeech_eval -- ... --asr whisper
```

* `--asr oracle`: the ASR returns the prompt words at the read-speech alignment times
  (confidence 0.9). Measures the free-speech machinery only (VAD chunks, segments, per-run
  slicing, merge), not recognition.
* `--asr whisper`: the prompt is ignored; Whisper transcribes and words are matched to the prompt
  by LCS. **Not run yet: the Whisper model file is not on this Mac.**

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
chunk rate. Whisper time is not included anywhere above.
