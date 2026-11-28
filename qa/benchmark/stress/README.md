# stress-v0: lexical stress set for human annotation

Component: **P2-ML-1** (prosody scorer). Gate: lexical stress placement accuracy **>= 85% vs. annotators**.
Status: **items defined, annotation pending.** Nothing here is a human label yet. Until labels exist, P2-ML-1
reports accuracy against the speechocean762 expert word stress scores (`ml/prosody/README.md`).

## Files

| File | What |
|---|---|
| `items.jsonl` | 300 words to annotate (one JSON object per line), built by `build_set.py` (deterministic, seed 762). |
| `build_set.py` | Rebuilds `items.jsonl` from speechocean762 and `content/bank/words.jsonl`. |
| `labels.schema.json` | One label row per (item, annotator). |

## Strata

- **so762-test** (150): polysyllabic words in speechocean762 *test* utterances (Mandarin L1, CC BY 4.0). It has
  all 72 words the corpus experts scored as misplaced stress, plus 78 words they scored correct, with the same
  2- vs 3+-syllable mix. That oversamples errors on purpose: about 3% of test words are misplaced, so a random
  sample would hold almost no errors.
- **bank** (150): polysyllabic words from the content bank, half with 2 syllables and half with 3 or more.
  These have no audio yet. Consented beta learners record them (6 launch L1s), then they are annotated.

## What the annotator does

For each item the annotator hears the word in its utterance (the word's time span comes from the aligner and
is padded by 150 ms on each side) and answers one question:

> Which syllable did the speaker stress most? (1, 2, 3, ... or "can't tell")

The annotator sees the word and its syllables (for example `bis-cuit`), but not the lexicon stress, the
corpus score or the model's answer. They also give a confidence (1 = guess, 2 = fairly sure, 3 = sure).

- Annotators: at least 3 per item, with trained-listener background (same pool as `qa/annotation/recruitment.md`).
  Calibration: 20 practice words with known answers (native recordings) before the real set.
- Adjudication: the majority syllable. With no majority, or a "can't tell" majority, the item is excluded.
- Agreement: Fleiss' kappa over the syllable choices (`qa/annotation/kappa.py`).

## Metrics (computed by `ml/prosody/eval_stress.py --labels`)

A word's human verdict is *correct* when the adjudicated syllable is the lexicon primary
(`expected_syllable`, 0-based). The model's verdict is `StressScore.correct`.

- **Placement accuracy** = share of items where the model verdict equals the human verdict (the gate, >= 85%).
- Also reported: balanced accuracy, recall and precision of "misplaced", and the model's
  `detected_syllable == adjudicated syllable` rate. Results are given per stratum and per L1, since the
  so762 stratum is error-enriched.
- Only verdicts with `StressScore.confidence >= 0.5` are shown to learners; report coverage at that threshold.

Never tune on these items.
