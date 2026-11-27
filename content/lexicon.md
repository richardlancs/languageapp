# Pronunciation lexicon and accent targets (P0-CON-1)

Status: proposed for freeze. Needs sign-off from the ML and backend owners. Licences were checked on the web on 2026-11-27. This is not legal advice: confirm with counsel before a commercial UK launch.

## Decision

| Target | Lexicon | Licence (as published) | Use |
|---|---|---|---|
| US (General American) | **CMUdict** ([cmusphinx/cmudict](https://github.com/cmusphinx/cmudict)), pinned to a release commit | 2-clause BSD. Commercial use is allowed with attribution. Vendor the LICENSE file with the data. | Primary lexicon from Phase 1. ~134k words, ARPAbet with stress digits, already in our symbol set. |
| UK (RP / Standard Southern British) | **Britfone** ([JoseLlarena/Britfone](https://github.com/JoseLlarena/Britfone)), plus rule-derived variants from CMUdict | MIT (copyright 2017 Jose Llarena), per the official repository. | UK target. Britfone has about 16k entries in IPA and covers the frequent vocabulary of the bank. Words it lacks get a UK variant derived from CMUdict by rule (below), and a human reviews every one used in an item. |
| UK, if more coverage is needed | Combilex RP ([Edinburgh Innovations](https://licensing.edinburgh-innovations.ed.ac.uk/product/combilex-rp)) | Commercial licence, paid | Only if Britfone plus rules proves too thin (decide in Phase 2 with the coverage report). |
| Not usable | Unisyn ([licence](https://www.cstr.ed.ac.uk/projects/unisyn/license.html)) | Non-commercial use only (co-owned by Nuance) | Do not use in the product. |
| Not usable | BEEP ([OpenSLR 14](https://openslr.org/14)) | Research and development only. Partly derived from OUP/MRC material. | Do not use in the product. |

Open question for the content lead: Britfone's README credits several upstream dictionaries. The MIT licence covers the file as published, but check the provenance before shipping a paid UK target.

## Accent acceptance policy

- Each learner picks a target, US or UK. Feedback wording, model answers and reference audio follow that target.
- Scoring accepts **both** standard variants wherever they differ, so a US-target learner who uses the RP form is not marked wrong. The learner may get an optional note ("that is the UK pronunciation"), never an error. The main cases are:
  - Post-vocalic R: rhotic or non-rhotic (car, bird, teacher).
  - Intervocalic T and D: flap or plain stop (water, ladder). A glottalised final T is also accepted.
  - LOT, THOUGHT and PALM: in US mode AA for AO is accepted (cot-caught merger). In UK mode AA covers both RP /ɒ/ and /ɑː/.
  - BATH words: AE or AA (bath, dance, ask).
  - GOAT: [oʊ] or [əʊ]. Yod after T, D, N: tune, new with or without Y.
  - Lexical variants: either, tomato, schedule and similar, wherever both lexicons list them.
- What is not accepted as a variant: features of neither GA nor RP, even when they are normal in a regional or contact variety (for example a retroflex T). The L1 profiles record those as distortions. The coach treats them as intelligibility targets, not "accent removal" (see `docs/00-vision-and-strategy.md`).
- The lexicon loader keeps all variants for a word, each tagged `us`, `uk` or `both`. The scoring service aligns against the variant that fits best within the learner's accepted set.

## How UK pronunciations are written in our 39 symbols

RP has phonemes that GA lacks. We keep one inventory and write UK variants with these rules. Both the Britfone IPA-to-ARPAbet table and the CMUdict-to-UK rules follow them.

| RP | Example | UK variant in ARPAbet | Note |
|---|---|---|---|
| /ɒ/ (LOT) | hot | `AA1` | Scorer accepts a rounded quality in UK mode |
| /ɑː/ (PALM, START, BATH) | car, bath | `AA1` | Non-rhotic, so no R in `car` |
| /ɔː/ (THOUGHT, NORTH, FORCE) | law, north | `AO1` | |
| /ɜː/ (NURSE) | bird | `ER1` | ER in UK mode means [ɜː], with no r-colour expected |
| /ə/ (lettER) | teacher | `AH0` | GA writes `ER0` |
| /ɪə/ (NEAR) | here | `IH1 AH0` | GA writes `IH1 R` |
| /eə/ (SQUARE) | care | `EH1 AH0` | A monophthong [ɛː] is accepted |
| /ʊə/ (CURE) | poor | `UH1 AH0`, plus `AO1` as a second variant | |
| /əʊ/ (GOAT) | go | `OW1` | |
| Non-rhotic R | card, more | R dropped before a consonant or pause | Linking R before a vowel is kept |

CMUdict-to-UK rules (Phase 1, `speech` crate): drop an R that follows a vowel and is not followed by a vowel; turn `ER0` into `AH0`; turn `IH R`, `EH R` and `UH R` before a consonant or pause into the centring forms above; add AA variants for a curated BATH word list; add Y after T, D, N before UW for a curated yod list. The rules only add variants and never delete the US form.

## Lexicon loader spec

Implemented in Phase 1 in the `speech` crate. This section fixes its inputs and outputs.

### Input formats
1. **CMUdict text.** `WORD  P1 P2 ...` (word, two spaces, phones). Alternates are `WORD(2)`, `WORD(3)`. Lines starting with `;;;` are comments. A trailing `# comment` is allowed (recent releases have it) and is stripped. Encoding is ASCII or UTF-8.
2. **Britfone CSV.** `WORD, IPA transcription`. Converted with `content/lexicon/ipa_to_arpabet.tsv` (Phase 1), which encodes the table above. An IPA symbol missing from the mapping fails the load.
3. **Project overrides.** `content/lexicon/overrides.tsv`, columns `word<TAB>accent(us|uk|both)<TAB>phones<TAB>note`. Overrides win over both sources, and item-level `phones:` in `items/*.yaml` wins over everything.

### Normalisation
- Keys are converted to Unicode NFC, then lowercased. Curly apostrophes (’) become `'`. Leading and trailing punctuation is stripped, and internal apostrophes are kept (don't). A hyphenated word is looked up whole first, then split on the hyphen.
- Phones are uppercased and split on whitespace. Each token must match the rule in `phonemes.json` → `stress_markers.token_rule`: a vowel with a digit 0, 1 or 2, or a consonant with no digit, and the bare symbol must be one of the 39. A violation fails the load and reports the file and line number. Nothing is silently dropped.
- Stress is stored separately from the phone: `(Phoneme, Option<Stress>)`.
- Numbers, abbreviations and symbols are expanded by the text normaliser before lookup (Phase 1), not by the lexicon.
- Duplicate entries (same word, accent and phones) are de-duplicated, and the first source is kept for provenance.

### Output
```text
Lexicon { entries: HashMap<String, Vec<Pronunciation>> }
Pronunciation {
  phones: Vec<(Phoneme, Option<Stress>)>,   // Stress = Primary | Secondary | Unstressed (vowels only)
  accent: Us | Uk | Both,
  source: Cmudict | Britfone | UkRule | Override | G2p { model_version, confidence: f32 },
}
```
A pronunciation identical in US and UK is stored once, as `Both`.

### Out-of-vocabulary (OOV) words
1. Look up the normalised key in overrides, then CMUdict and Britfone, then UK rule variants.
2. If the word is still missing, fall back to the G2P model chosen in P0-ML-1. Run it once per accent target, and tag the output `source: G2p` with its confidence.
3. Exercise items must never depend on G2P. The bank loader rejects any item word that has neither a lexicon entry nor an item-level `phones:` (P1-CON-1 "done" check).
4. In free speech (Phase 3), if G2P confidence for a word is below the scoring threshold, that word gets no phone-level verdict. The UI shows no verdict rather than a wrong one, as in the vision doc's confidence policy.
5. Every OOV lookup is logged (word, count) so the content lead can add frequent ones to `overrides.tsv`.

## Functional load

`functional_load` in `skills.yaml` is a provisional 1-5 priority for each skill. It is informed by Brown, A. (1988), "Functional load and the teaching of pronunciation", *TESOL Quarterly* 22(4), 593-606 (bibliographic details confirmed on the web on 2026-11-27). The content lead still has to review the values. The engine uses it for ordering from Phase 2.
