# content/

Owner: content lead. These files define what "correct" means and which errors we expect from each L1. See `sections/content-and-curriculum.md` (brief) and `docs/02-system-architecture.md` (contracts). Change them by PR only.

| File | What it is | Status |
|---|---|---|
| `phonemes.json` | The 39 CMU ARPAbet phones (AA AE AH AO AW AY B CH D DH EH ER EY F G HH IH IY JH K L M N NG OW OY P R S SH T TH UH UW V W Y Z ZH). Each has GA IPA, RP IPA and mapping notes, articulatory features, articulation tips, a mouth-diagram key and transcribed example words. The file also defines the stress-digit convention. | Proposed freeze v1.0.0. Needs ML and backend sign-off. |
| `skills.yaml` | Every skill ID the engine tracks, in the architecture doc's format (`phone:X`, `phone:X@ctx`, `contrast:A-B`, `stress:lexical`, `rhythm:sentence`), with display name, phonemes, functional load (1-5) and prerequisites | v1.1.0 |
| `lexicon.md` | Lexicon choice (CMUdict for US, Britfone plus rules for UK), the licence check, the US/UK acceptance policy, how RP is written in our 39 symbols, and the lexicon loader spec (inputs, normalisation, OOV via G2P) | Proposed |
| `l1_profiles/<l1>.yaml` | L1 error profiles for the six launch L1s | Draft, `pending_teacher_review` |
| `l1_profiles/_sources.yaml` | Shared bibliography. Each entry records how it was verified on the web. | |
| `schema/l1_profile.schema.json` | JSON Schema (2020-12) for profiles | |
| `tools/validate.mjs` | Cross-file checker (also validates the seed bank and, if present, the audio manifest) | |
| `bank/` | Seed exercise bank (P1-CON-1): `minimal_pairs.jsonl` (300), `words.jsonl` (300), `sentences.jsonl` (200), `schema/item.schema.json`, `lexicon_subset.json` (CMUdict entries used, BSD-2), `COVERAGE.md`. Generated, committed. | Seed. UK phones are rule-derived and `uk_needs_review`. |
| `tools/select_candidates.py`, `tools/build_bank.py`, `tools/bank_src/` | Reproduce the bank: `select_candidates.py` (needs `wordfreq`, macOS dict) picks pairs and words into `bank_src/*.json`; `build_bank.py` (needs `pyyaml`, CMUdict) writes `bank/`. Sentences are hand-written in `bank_src/sentences.txt`. Content IDs are derived from the text, so they stay stable when the selection changes. | |

## Launch L1s

The six launch L1s from the brief are Mandarin (`zh`), Cantonese (`yue`), Japanese (`ja`), Korean (`ko`), Vietnamese (`vi`) and Hindi (`hi`). The vision doc also names Thai and Tagalog. The brief lists those as "next", so they have no profile yet.

## Conventions

- **Phones.** Only the 39 symbols in `phonemes.json` are allowed. Transcriptions (lexicon, item `phones:`, examples) add a stress digit 0, 1 or 2 to every vowel and never to a consonant. Profiles, skills and model outputs use bare symbols. `AH0` is schwa and `ER0` is unstressed /ɚ/.
- **Skills.** Contexts in `phone:X@ctx` are limited to `onset`, `coda`, `cluster` and `unstressed`. `contrast:A-B` is unordered, and a reversed duplicate is rejected.
- **Profiles.** There are six sections: `substitutions`, `deletions`, `insertions`, `vowel_mergers`, `distortions` (the right phoneme realised non-natively, which is the scorer's `Distortion` error type) and `prosody`. Every entry has a `likelihood` (high, medium or low), a primary `skill`, an `evidence` type and a `citation`.
- **Citations.** A citation is a list of keys from `_sources.yaml`, optionally with a `locator` (for example the chapter in Swan & Smith). The literal `citation: TODO` means no source has been found yet. Never invent a source to fill a TODO.
- **Evidence.** The `evidence` field says what a citation can prove. `l1_phonology` means the error is predicted from the L1 sound system (for example a JIPA illustration) and has not been observed in an L2 study.

## Review status: what is not done

- **Teacher review (P0-CON-2 "done" criterion).** Not done. Every profile is `review_status: pending_teacher_review` with `reviewers: []`. Each L1 needs a review by at least one experienced teacher, who should:
  1. confirm or change each `likelihood`;
  2. check each cited claim against the source text (`_sources.yaml` records that only the bibliographic record was checked online, not the full text);
  3. resolve `citation: TODO` entries with a real source, or delete the entry.
- **Freeze and sign-off (P0-CON-1).** `phonemes.json` is `frozen-for-phase-1-pending-signoff`. It becomes frozen once the ML and backend owners approve.
- **Functional-load values** are provisional estimates informed by Brown (1988). They need review.

## Validate

```bash
cd content/tools && npm install && npm run validate
```

The checker needs Node 18 or later and two small dependencies (`yaml`, `ajv`). It checks:

- `phonemes.json` has exactly the 39 expected symbols with the right vowel/consonant type, and its example transcriptions are valid;
- skill IDs are well formed and unique, use known phones and contexts, have no reversed contrast duplicates, and have prerequisites that exist and form no cycles; every phone has a base `phone:X` skill;
- `_sources.yaml` entries are well formed, record their verification status, and are all cited;
- every profile parses, matches the JSON Schema and matches its file name, and every phone, skill and citation it references exists;
- all six launch profiles are present.

It prints the entry counts and the number of `citation: TODO` entries per L1.

## Seed bank and reference audio

```bash
# rebuild the bank (CMUDICT=path to cmudict.dict)
pip install pyyaml wordfreq
python3 content/tools/select_candidates.py && python3 content/tools/build_bank.py
# placeholder reference audio (macOS `say`, DEV ONLY), then validate everything including the audio manifest
python3 ml/tts/generate.py
node content/tools/validate.mjs --require-audio
# load Postgres and object storage
cargo run -p clearspeak-seed -- --database-url "$DATABASE_URL" --bank content/bank \
  --audio-manifest ml/tts/out/manifest.json --s3 --migrate
```

The `say` audio is a placeholder (`placeholder_not_for_release: true`). Kokoro-82M is implemented as a second
backend (`--backend kokoro`) but nothing has been downloaded. Every clip still needs a listener's QA.
