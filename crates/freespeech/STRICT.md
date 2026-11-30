# Strict free speech (PA-ML-6)

Code: `crates/freespeech/src/strict.rs` (the check), `crates/freespeech/src/pipeline.rs` (wiring),
`crates/asr/src/order.rs` (word-order second opinion), `crates/asr/src/whisper.rs` (Whisper settings).
Evaluation: `crates/freespeech/examples/strict_eval.rs` (`gate`, `order`, `features`) and
`crates/freespeech/examples/freespeech_eval.rs` (`--before`, `--seed`, `--full`).
Data: the frozen PA-EVAL-1 manifests (`git show origin/phase5a/eval:qa/accuracy/manifests/<name>.jsonl`), audio in
`~/clearspeak-data/accuracy`, so762 in place. Apple M5 Max, Whisper large-v3-turbo on Metal, model A int8, committed
classifier. Thresholds were chosen on the **dev** half; every number below marked "test" was measured once on the test half.

## What changed

1. **Whisper does not condition on earlier text.** `no_context` was already on inside whisper.cpp, but the pipeline fed each
   chunk's transcript to the next chunk as the prompt. That is off now (`Pipeline::with_previous_text_prompt(false)`, the
   default; the request hint is still the prompt) and so is whisper.cpp's temperature fallback (`WhisperAsr::with_temperature_fallback`).
   Per-token probabilities are kept: `Asr::transcribe_detailed_at` returns them per word (`AsrDetailed::token_probs`), and
   the pipeline carries each word's lowest token probability.
2. **Strict phone check** (`StrictConfig`, `Pipeline::with_phone_source`). For each scored word the acoustic model gives a
   `WordProbe` (forced alignment of the run's words, free decode `recognise`, `forced_vs_free`): the forced-vs-free
   log-likelihood ratio per frame, the free phones of the word's region and the detected insertions. A word is
   * `Wrong` when ratio <= -1.0 and the weighted phone edit distance (normalised by phone count) is >= 0.15;
   * `Accented` when ratio <= -0.3, distance >= 0.1 and the alignment found a clear substitution, or when an insertion
     with posterior >= 0.5 follows one of its phones;
   * otherwise untouched.

   The edit costs are accent tolerant: neighbouring vowels 0.3, other vowel pairs 0.6, voicing/nasal consonant pairs 0.8,
   unrelated 1.0, deleted phone 0.8, inserted 0.6. Phone verdicts (`PhoneScore.level`, `p_wrong`, `p_accented`) are set
   only on flagged words: a clearly substituted phone of a `Wrong` word is `Wrong` (with `error = Substitution`,
   `recognized`, score <= 35); a near-class substitution, any substitution in an `Accented` word and an insertion host are
   `Accented` (score <= 75). A deleted phone is never marked by itself (the free decode drops about one phone in ten of
   native speech; as a verdict it was right 11 times in 92 on dev). If a flagged word has no phone evidence its lowest-scored
   phone is marked `Accented`. Phones the scorer already judged are left alone. The word score drops to
   `0.7 * min + 0.3 * mean` of its phone scores when that is lower.
3. **Word order** (`clearspeak_asr::asr_word_order_check`), see below.
4. **`freespeech_eval` sampling**: `--n` clips are now drawn round robin across all 125 test speakers (seeded, `--seed`),
   `--full` scores the whole split, and every F1 prints the number of wrong phones behind it (`wrong_phones`, `flagged`).
   The old "first 199 clips" came from 10 speakers with 0.7% wrong phones, so human-label F1 read 0.

## Free-speech WER (must not get worse)

`freespeech_eval --asr whisper --n 150 --answers 3 --seed 1` (149 clips from all 125 test speakers, 959 prompt words; three
60 s answers of 265 words made of the same clips with 600 ms pauses). Word error rate against the prompt text with
`normalise_word` only (no number or contraction normaliser, so it is higher than the P5-ML-1 normalised figure).

| | Old (previous transcript as prompt, temperature fallback) | New defaults |
|---|---|---|
| Single clips (one chunk each, so only the fallback differs) | 15.85% (152 errors) | 16.06% (154 errors) |
| 60 s answers (several chunks) | 18.11% | **17.36%** |

The single-clip difference is two words of 959 (noise); the long answers, where the previous-text prompt matters, improve.
Not worse.

## Mispronounced words marked good (the free-speech gate)

`strict_eval gate`: Whisper transcribes Kokoro reads of the synthetic accent set (no hint), the pipeline scores them
with and without the strict check, and each manifest word is paired to the Whisper word by word edit alignment.
A word is mispronounced when a manifest label on one of its phones is `sub` or `del`. "Marked good" = no phone of the
paired word shows a wrong or accented verdict at confidence >= 0.5. 300 clips of the **test** half (225 substitution
clips, 75 native), seed 1; the same 300 so762 test clips for the human guard.

| Mispronounced words (411) | Baseline (main) | Strict check |
|---|---|---|
| Not recognised at all (Whisper dropped the word) | 26 | 26 |
| Recognised but not scored (low ASR confidence, out of vocabulary, alignment failed) | 146 | 146 |
| Scored | 239 | 239 |
| of which Whisper wrote a different word | 74 | 74 |
| of which Whisper wrote the intended word | 165 | 165 |
| **Marked good, of all 411** | **57%** | **33%** |
| Marked good, of the 239 scored | 99% | 57% |
| **Marked good, of the 165 where Whisper wrote the intended word** | **99%** | **52%** |
| Not marked wrong (accented counts as good), of those 165 | 99% | 83% |

**The gate (<= 15% marked good) is not met.** The check roughly halves what main marks good, but about half of the
words Whisper recovers are still marked good. Why: on these clips 27% of the mispronounced words have a forced-vs-free ratio
above -0.2, meaning the acoustic model hears them exactly as the target (Kokoro may not render the edit audibly, or the
model is lenient about it). No threshold on this signal recovers them: loosening to ratio <= -0.7 moved the
recovered-word figure from 53% to 51% on dev and raised the false flags. The remaining gap has to come from the classifier
(PA-ML-2/PA-SCORE-1: its own flags are added to these) or a more discriminative acoustic model (PA-ML-5). Words Whisper
rewrote (74) or did not score (146 + 26) are not visible to a phone check by construction: in free speech there is no
target to compare the rewritten word with.

Guards (same run):

| Guard | Result | Limit |
|---|---|---|
| Native TTS words flagged wrong | 0.4% of words (4 of 3,090 phones = 0.13%) | phones wrong <= 3% |
| Native TTS words flagged wrong or accented | 4.2% of words (42 of 3,090 phones = 1.4%) | phones accented <= 8% |
| so762 test, top-quartile (mild) speakers: wrong verdict on a phone the experts call native or accented | 13 of 661 phones = 2.0% (baseline main: 7 = 1.1%) | <= 5% |
| Phones the strict check set to wrong that the manifest labels sub or del | 23 of 36 = 64% | - |
| so762 test, strong speakers, words with an expert accuracy < 0.5 (24 scored): marked good | 96% -> 17% (of the 9 where Whisper wrote the intended word: 89% -> 11%) | - |

On strong so762 speakers the check also puts a wrong verdict on 22% of words whose phones the experts called native
(mild: 5%, moderate: 14%): their accent is audible to the model even where the experts' mean accuracy is 1.5 or more.
That is the intended direction ("a strong accent always hears about it"), but it is the figure to watch if the guard
for strong speakers is ever defined. Phone localisation is weaker than the word verdict: phones set to accented are a labelled
substitution, deletion or insertion host about 16% of the time (37 of 227 on the synthetic set). Use the word verdict first, the phone second.

Whisper's token probability gave no extra signal: relaxing the thresholds for words whose lowest token probability was
below 0.5 (`unsure_factor` 0.6) changed nothing, because low-probability words are already dropped by the ASR
confidence triage. `unsure_factor` stays 1.0 (off).

## Word-order second opinion

```rust
pub fn asr_word_order_check(target_text: &str, whisper_text: &str) -> Option<OrderVerdict>
pub struct OrderVerdict { pub matched_in_order: bool, pub coverage: f32 }
// also: asr_word_order_check_with(target, whisper, min_ordered_share), DEFAULT_MIN_ORDERED_SHARE = 0.9, MIN_MATCHED_WORDS = 3
```

`coverage` is the share of target words Whisper wrote at all (a one-to-one match in any order, accent tolerant:
one edit in a 4-7 letter word, two in a longer one, digits spelled out). `matched_in_order` is the share of those matched
words that keep the target's order (longest common subsequence) being >= 0.9; with fewer than 3 matched words nothing is
judged (`true`). `None` when either text has no words. Judging order only on the words that matched is what keeps a
strong accent from being rejected: a first version that used LCS over *all* target words rejected 41% of strong-accent
reads (Whisper writes other words for them and "corrects" the odd so762 prompts), and numbers ("two six four eight" against
"2648") rejected more.

Call it with Whisper run **without** the target as a prompt (a target hint would make Whisper write the target's order).

so762 (1,000 clips, 8 per speaker over all 125 test speakers, frozen manifest): each clip scored against its real text and
against a seeded shuffle of its words (sentences of at least 3 words). Synthetic: the 96 `shuffled_words` clips
(audio is shuffled, target is the real text) and the 360 native TTS reads (right text).

| Test half, threshold 0.9 | Right text rejected | Shuffled caught |
|---|---|---|
| so762, all speakers (488 clips) | 0.2% | 89.3% |
| so762, mild (120) / moderate (240) | 0.0% / 0.0% | 96.7% / 89.2% |
| **so762, strong accent = bottom quartile (128)** | **0.8%** (gate <= 2%) | 82.8% |
| Native TTS, right text (180) | 0.0% | - |
| TTS shuffled reads (48) | - | 94.8% |

Dev half: 0.2% rejected, 89.0% caught (strong: 0.0% / 80.5%). Thresholds 0.8 to 0.99 give the same figures; below 0.8 the
catch rate drops (0.7: 76.8%, 0.5: 27.9% on so762 test). The shuffles that get through are short sentences, where a
shuffle often leaves most words in place or fewer than 3 matched words: missed at 0.9 by sentence length on so762, 3 words 50%,
4 words 33%, 5 words 14%, 6 words 8%, 7 words 4%, 8 or more under 1%. The sentence checker misses 21% of shuffled reads today; this check catches 89-95% of them on its own, so
combined (an `AsrHint` that rejects when `matched_in_order` is false) the miss rate falls well under that.

## What the lead has to wire (outside this crate's files)

* `FreePhoneSource::probe(samples, words) -> Option<Vec<WordProbe>>` (in `strict.rs`) needs an implementation in
  `crates/scoring` (the `ReadSpeech` adapter). `strict_eval.rs` has a working one over `AcousticModel` + `Lexicon`
  (`ModelPhones`): `align_utterance`, `recognise`, `forced_vs_free`. It runs the model a second time over each run. To avoid
  that, add a method on `Scorer` that returns the `Emission` (or the three results) it already computed in `score_detailed`,
  and implement `probe` on it. Without it the strict check costs one more acoustic pass per run.
* Build the pipeline with `.with_phone_source(Some(source), StrictConfig::default())`. Off by default.
* Feed `asr_word_order_check(target, whisper_text)` into `AsrHint` of the sentence checker (PA-ML-4); Whisper on the read
  speech must run without the target as hint.
* `Cargo.lock` gained two lines (`clearspeak-inference`, `serde` as dev-dependencies of `clearspeak-freespeech`, used by the
  examples only).

## Reproduce

```bash
export PATH=$HOME/.cargo/bin:$PATH; set -a; . ~/languageapp/.env; set +a
M=origin/phase5a/eval:qa/accuracy/manifests; for f in synth so762 negatives; do git show $M/$f.jsonl > /tmp/$f.jsonl; done
E="cargo run --release -p clearspeak-freespeech --features metal --example strict_eval --"
$E gate  --manifest /tmp/synth.jsonl --half test --max 300 --configs '-1.0/-0.3' --cache /tmp/asr.tsv --out gate.json
$E gate  --manifest /tmp/so762.jsonl --half test --max 300 --configs '-1.0/-0.3' --cache /tmp/asr.tsv --out gate-so762.json
$E order --so762 /tmp/so762.jsonl --neg /tmp/negatives.jsonl --synth /tmp/synth.jsonl --half all --cache /tmp/asr.tsv --out order.json
cargo run --release -p clearspeak-freespeech --features metal --example freespeech_eval -- \
  --data $ML/data/speechocean762 --n 150 --answers 3 --seed 1 --asr whisper [--before] --out wer.json
```
