# clearspeak-verify

Utterance verification for Phase 5A (PA-ML-4, cause C5): did the learner say the target sentence?
`Verifier::check(target, evidence, samples, asr) -> UtteranceCheck` returns `matched`, `partial`,
`off_target` or `no_speech` (domain types `UtteranceCheck`, `UtteranceStatus`).

## API

```rust
let v = Verifier::new();                       // thresholds: VerifyConfig::default()
let check = v.check(&target_words, &evidence, &samples, asr_hint /* Option<&AsrHint> */);
let (check, signals) = v.check_with_signals(..); // signals: PER, coverage, LR, VAD, ...
```

- `TargetWord { text, phones: Vec<Phoneme>, start_ms, end_ms }`: from the forced alignment.
- `FreeEvidence { frame_ms, frames, phones: Vec<FreePhone>, free_logprob, forced_logprob, word_lr_per_frame }`:
  the input trait-free struct. It maps 1:1 from `clearspeak_speech::recognise` (PA-ML-3, PR #51); the table is
  in the crate docs (`src/lib.rs`). This crate does not depend on `clearspeak-speech`, the integration writes the adapter.
- `AsrHint { text }`: Whisper's text, optional, used only in the unsure band. This crate never calls Whisper.
- `VerifyConfig`: every threshold in one struct (serde).

## Signals and decision

1. **Weighted phone edit distance** (PER) between target and free phones. Substitutions cost 0.25 to 0.3 when an L1
   profile lists the pair (`content/l1_profiles/*.yaml`: substitutions, vowel mergers, all six L1s unioned, embedded
   at build time) or the phones share a broad class (vowel height/backness/round/tense; consonant manner/place/voice).
   Listed deletions and insertions are cheaper. Low-posterior free phones are cheaper.
2. **Word coverage** and **longest uncovered run**, from the same alignment (words weighted by phone count, max 4).
3. **Forced-vs-free likelihood ratio**: per target phone (utterance) and per word (`word_lr_per_frame`).
4. **VAD**: speech time and energy dynamic range (copied from `crates/freespeech/src/vad.rs`; steady noise has a flat
   contour, so it is `no_speech`).

`matched` needs PER <= 0.45, coverage >= 0.7, LR/phone >= -5, and at least 70% of the words acoustically present.
Otherwise `partial` (coverage >= 0.4) or `off_target`. Near a threshold the clip is "unsure"; with an `AsrHint`, a
word-sequence F1 (longest common subsequence, so wrong order scores low) of >= 0.8 settles it as matched and <= 0.4 as
not matched. The ASR path is unit-tested but not evaluated here (no Whisper output for these clips).
Cost: about 3 microseconds for the decision plus a 20 ms-frame energy pass over the samples (unit test bound: 30 ms).

## Evaluation

`cargo run --release -p clearspeak-verify --example verify_eval -- build|report --cache FILE` (see the file header;
`build` needs `MODEL_PATH`, `LEXICON_PATH`, and `LIBRI_WAV_DIR` with 16 kHz mono wavs of the LibriSpeech clips).
Free decode is a greedy CTC argmax over blank + the 41 phone tokens, computed in the example (not PA-ML-3's decoder).
Model: `A.int8.onnx`. Data: speechocean762 test (2,500 clips, 125 speakers), LibriSpeech test-clean (300 clips).
Dev and test halves split by speaker (alternating speaker rank); the thresholds were tuned on dev only
(coordinate ascent: maximise the macro catch rate with every guarded false-rejection rate <= 0.25% on dev; the guard
is tighter than the 2% gate because speaker-level variance makes test worse than dev).
"Strong accent" = so762 speakers in the bottom quartile by mean utterance accuracy (32 of 125; mean 5.9 vs 8.3).

Negatives (each built from every clip): its audio against another speaker's text (random, and length-matched by phone
count); its own words shuffled (3 or more words, order changed); own text with the second half of the audio cut, and
with the second half of the speech cut; plus 6 synthetic audio kinds per 8 clips against random texts: digital
silence, low hiss, steady white noise (two levels), pink noise, and 4 Hz amplitude-modulated "babble" noise that
passes an energy VAD.

### Test half (8,330 cases), default thresholds

| negative type | n | caught % |
|---|---|---|
| other clip's text (random) | 1240 | 99.3 |
| other clip's text (length matched) | 1240 | 97.8 |
| second half of audio cut | 1240 | 98.8 |
| second half of speech cut | 1240 | 98.1 |
| silence (digital and hiss) | 248 | 100.0 |
| steady noise (white, pink) | 372 | 100.0 |
| babble-like noise | 124 | 100.0 |
| words shuffled | 1236 | 79.3 |
| **all, pooled** | 6940 | **95.2** |
| all except shuffled words | 5704 | 98.7 |

| positives (right sentence) | n | wrongly rejected % |
|---|---|---|
| LibriSpeech test-clean (native) | 150 | 0.00 |
| so762 complete reads (all speakers) | 1235 | 0.65 |
| **so762 strong accent, complete reads** | 355 | **1.41** |

Dev half for comparison: pooled catch 95.4%, strong-accent false rejection 0.37%, all so762 0.24%.
Verdicts: most cut and other-text clips come out `partial` (some words match by chance), the rest `off_target`.

### Against the gates

- Strong accents wrongly rejected <= 2%: **met** (1.41% test, 355 clips, 16 speakers; speaker-level spread is large, so
  expect 1 to 2.5% on a different speaker set. Allowing 1.0% on dev gave 2.25% on test, over the gate).
- Off-target audio >= 97% caught: **met for every type except shuffled words**: silence, noise, other text, and cut
  audio are 97.8 to 100%. Pooled including shuffled words it is **95.2%, short of the gate**. Shuffled words are the
  same phones in the wrong order, and a strong-accent read of the right sentence overlaps them on every signal here;
  tightening to catch them costs strong-accent false rejections (the guard wins, per the plan). An order-aware ASR
  comparison (Whisper text, already in `AsrHint`) is the likely fix; it needs a run with Whisper on these negatives.
- Reads that so762's experts mark as incomplete (completeness < 10; 5 test clips) are excluded from the false-rejection
  rate on purpose (they are partial reads, and 60% are rejected). Without that exclusion the strong group's tail
  (a few clips with LR near -6, like noise) reads as 4% false rejection on dev.
- Latency: far under 30 ms (decision about 3 microseconds, VAD pass about 0.1 ms on 5 s).

### Caveats

- The LR thresholds (`lr_min`, `word_lr_present`) are in this example's units (forced minus greedy free, per frame of the
  word span). PA-ML-3's `lr_per_frame` divides by speech frames, so re-tune them on the cache built from its output.
- Negatives come from so762 and LibriSpeech audio only; there are no TTS negatives or other L1s here.
- Free decode here is greedy and has no insertion handling; PA-ML-3's Viterbi decode may shift PER.

### Re-running on the frozen PA-EVAL-1 benchmark

`report` reads a JSON array of `Case { kind, split, source, strong, complete, id, words, ev, speech, unalignable }`
(`kind` is `pos` or any `neg_*`; `split` is `dev` or `test`). Write a converter from the PA-EVAL-1 manifests that fills
`words` and `ev` with the real PA-ML-3 output (table in `src/lib.rs`) and `speech` with `vad::measure`; then
`verify_eval report --cache bench.json`. Set `MAX_FR` (percent) to change the dev false-rejection guard.
