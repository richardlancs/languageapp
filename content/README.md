# content/

Owner: content lead. These are the sources of truth for what "correct" means. See `sections/content-and-curriculum.md`.

| File | What it is | Status |
|---|---|---|
| `phonemes.json` | The 39 CMU ARPAbet phones with GA IPA, UK RP notes, features, articulation tips | Proposed freeze v1.0.0, needs ML and backend sign-off |
| `skills.yaml` | Skill IDs tracked by the engine (`phone:`, `phone:X@ctx`, `contrast:`, `stress:`, `rhythm:`) | v1.0.0 |
| `lexicon.md` | Lexicon choice (CMUdict, Britfone for UK pending a licence check), US/UK acceptance policy, loader spec | Proposed |
| `l1_profiles/*.yaml` | Error profiles for zh, yue, ja, ko, vi, hi | Draft, `pending_teacher_review` |
| `l1_profiles/_sources.yaml` | Bibliography used by the profiles | Some entries still need a library check |
| `schema/l1_profile.schema.json` | JSON Schema for profiles | |
| `tools/validate.mjs` | Checks every phone, skill and citation reference | |

Validate:

```bash
cd content/tools && npm install && npm run validate
```
