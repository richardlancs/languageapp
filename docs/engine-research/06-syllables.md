# Articulation rate: syllables from the lexicon (measured 2026-12-10)

`fluency::syllables` counted syllables from spelling. It now uses the lexicon the pipeline already
has (vowels of the first CMUdict pronunciation, via the scoring planner, so numbers and hyphenated
words work), with spelling as the fallback for unknown words. `fluency::compute` is unchanged;
the pipeline calls the new `compute_with`.

## Spelling heuristic vs CMUdict

| Word set | Exact | MAE | Total syllables, heuristic / CMU |
|---|---|---|---|
| Content bank text (token-weighted, 10,169 tokens) | 95.1% | 0.049 | 1.014 |
| LibriSpeech test-clean transcripts (51,744 tokens) | 93.8% | 0.063 | 1.017 |

Systematic errors: -ed/-es endings ("asked", "called", "times"), vowel runs ("going", "being",
"quiet"), compounds ("something", "sometimes"). CMUdict is a convention, not ground truth ("our",
"fire" have 2 vowels in the first entry; many speakers say 1).

## Effect on articulation_rate_sps (reference: vowels actually aligned per clip)

| Set | Spelling: mean error, MAE (syl/s) | Lexicon: mean error, MAE | Clips exact |
|---|---|---|---|
| so762, 983 clips | +0.063, 0.214 | +0.007, 0.115 | 62% → 79% |
| so762 60 s answers built as `freespeech_eval` does (25) | +1.93% mean, 13.1% max | +0.17% mean, 4.3% max | |

(LibriSpeech is circular because its reference phones come from CMUdict, so it is omitted.) Not
measured yet: Whisper-transcribed free speech, where OOV words (names, fragments) use the fallback.

Known limit: the planner reads "1990" as "one thousand nine hundred ninety" (8 syllables, spoken 4).

Checks (Mac): fmt, clippy `-D warnings`, freespeech 36 passed, scoring 55 passed.
