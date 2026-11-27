# Pronunciation lexicon and accent targets (P0-CON-1)

Status: proposed for freeze. Needs sign-off from the ML and backend owners.

## Decision

| Target | Lexicon | Licence | Use |
|---|---|---|---|
| US (General American) | **CMUdict** (cmusphinx/cmudict, latest release) | BSD-style, commercial use allowed. Check the LICENSE in the release we vendor. | Primary lexicon from Phase 1 |
| UK (RP / Standard Southern British) | **Britfone**, as an interim option | MIT according to its repository. Entries draw on several dictionaries, so confirm upstream that commercial use is cleared before we ship a UK target. | UK target, after the licence check |
| UK, fallback | Combilex RP (University of Edinburgh) | Commercial licence, paid | Only if Britfone is not cleared |
| Not usable | Unisyn | Non-commercial research licence only | Do not use in the product |

Sources: [CMUdict](https://github.com/cmusphinx/cmudict), [Britfone](https://www.npmjs.com/package/britfone), [Unisyn licence](https://www.cstr.ed.ac.uk/projects/unisyn/license.html), [Combilex RP](https://licensing.edinburgh-innovations.ed.ac.uk/product/combilex-rp). These were checked on 2026-11-27. This is not legal advice.

Britfone uses IPA, so it needs a mapping to our 39 ARPAbet symbols. RP-only vowels collapse as follows: /ɒ/ maps to AA, /ɪə eə ʊə/ map to vowel plus ER0 sequences, and /ɜː/ maps to ER. The `uk_rp_note` field in `phonemes.json` records each case.

## Accent acceptance policy

- Each learner picks a target, US or UK. Feedback, model answers and reference audio follow that target.
- Scoring accepts **both** standard variants as correct wherever a word has more than one. Examples are rhotic and non-rhotic R after a vowel, flapped and plain T between vowels, the LOT and THOUGHT vowels, and `either`/`tomato`-type variants. A learner who aims for US and says the RP form is not marked wrong. They get an optional note instead: "that is the UK pronunciation".
- The lexicon loader therefore keeps **all** pronunciation variants for a word, each tagged `us`, `uk` or `both`. The scoring service aligns against the variant that fits best.

## Lexicon loader spec

The loader is implemented in Phase 1, in the `speech` crate. Its input and output are fixed here.

**Input formats**
1. CMUdict text: `WORD  P1 P2 ...` with variants written as `WORD(2)`. Lines starting with `;;;` are comments.
2. Britfone CSV: `WORD, IPA transcription`. A mapping table in `content/lexicon/ipa_to_arpabet.tsv` (Phase 1) converts it.
3. A project override file, `content/lexicon/overrides.tsv`, with columns `word  variant_tag(us|uk|both)  phones  note`. It wins over both sources. Item-level `phones:` in `items/*.yaml` wins over everything.

**Normalisation**
- Keys: Unicode NFC, then lowercase. Curly apostrophes become `'`. Surrounding punctuation is stripped. Internal hyphens are split into tokens unless the hyphenated form exists in the lexicon.
- Phones: uppercase. Every symbol, with any stress digit removed, must exist in `content/phonemes.json`. Vowels must carry a stress digit (0, 1 or 2), and consonants must not. A violation fails the load with the line number.
- Numbers and abbreviations are expanded before lookup by the text normaliser (Phase 1), not by the lexicon.

**Output**
`Lexicon { entries: HashMap<String, Vec<Pronunciation>> }`, where `Pronunciation { phones: Vec<(Phoneme, Option<Stress>)>, accent: Us | Uk | Both, source: Cmudict | Britfone | Override }`.

**Out-of-vocabulary words**
- Fall back to a G2P model. The ML owner chooses it in P0-ML-1. Output is tagged `source: G2p` with a confidence value.
- Exercise items must never depend on G2P. The bank loader rejects any item word that is not in the lexicon and has no item-level `phones:`.
- Free-speech words (Phase 3) that go through G2P below the confidence threshold get no phone-level verdict.

## Functional load

`functional_load` in `skills.yaml` is a provisional 1 to 5 priority for each skill. It is informed by Brown, A. (1988), "Functional load and the teaching of pronunciation", *TESOL Quarterly* 22(4), and still needs review by the content lead. The engine uses it for ordering in Phase 2 only.
