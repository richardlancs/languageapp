# Conversation scenarios (P3-ENG-1)

One YAML file per scenario. The first block of fields is the frozen domain type
`clearspeak_domain::Scenario` (what the API and web read). The second block is
read only by `clearspeak-conversation` (`ScenarioExtras`) and drives the prompt
and the guardrails; other readers ignore it.

| Field | Used for |
|---|---|
| `persona` | who the partner is (`name`, `description`): system prompt |
| `setting` | one line of scene: system prompt |
| `goals` | steps the partner moves through, in order |
| `min_learner_turns` | the partner does not close before this many learner turns |
| `vocabulary` | target words per CEFR level (`a1` .. `c2`); the prompt uses the learner's level, or the nearest listed one. `target_words` is the B1 core list |
| `topic_words` | anchor words: a reply that is not closing must contain one of them (or a target word) to count as on scenario |
| `fallback_lines` | scripted partner lines used when the LLM fails the guardrails twice (rotated by turn) |
| `closing_line` | scripted closing when the last turn falls back |

Words in `target_words` and `vocabulary` are chosen to be rich in sounds the
L1 profiles flag (L/R, TH, final consonants, V/W, short/long vowels) and are
all in CMUdict, so the Kokoro voice says them from the lexicon.
