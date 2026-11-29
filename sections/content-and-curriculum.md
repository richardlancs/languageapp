# Section brief: Content and curriculum

**Owner:** content lead (ideally a phonetician or experienced pronunciation teacher) / content agents
**Read first:** `docs/00-vision-and-strategy.md` (L1 errors), `docs/02-system-architecture.md` (skill IDs, inventory ownership)

## Mission

Define what "correct" means and what learners practise. The models and the engine are only as good as the inventory, the L1 error profiles and the exercise bank behind them.

## Launch L1s

Mandarin, Cantonese, Japanese, Korean, Vietnamese, Hindi. Next: Thai, Tagalog, Indonesian, Bengali, Tamil.

## Source formats (all in `/content`, plain text, reviewed by PR)

- `phonemes.json`: ARPAbet symbol, IPA, type (vowel/consonant), articulatory features (place, manner, voicing, height, backness, rounding), short articulation instructions, mouth-diagram reference.
- `skills.yaml`: every skill ID, display name, related phonemes, functional-load priority (1–5), prerequisites.
- `l1_profiles/<l1>.yaml`: expected substitutions (`TH: [S, F, D]`), deletions (`T@coda`), insertions (vowel epenthesis after codas), vowel mergers, prosody habits, with likelihood (high/medium/low) and a source citation for each.
- `items/*.yaml`: exercise items (see schema below).
- `articulation/`: short videos/animations per phoneme (Phase 2).

Item schema:
```yaml
id: mp-th-s-0001
type: minimal_pair | word | phrase | sentence | prompt | perception
text: "think / sink"
phones: "TH IH1 NG K / S IH1 NG K"   # human-reviewed, overrides G2P
skills: [contrast:TH-S, phone:TH]
primary_skill: contrast:TH-S
level: A2
l1_tags: [zh, yue, ja, ko, vi]
stress_marks: null                  # for sentence-stress items, Phase 2
reference_audio: { us: ..., uk: ... }
```

---

## Phase 0

### P0-CON-1 Phoneme inventory and lexicon
Freeze `phonemes.json` (39 ARPAbet phones for General American, with mapping notes for UK RP vowels) and pick the pronunciation lexicon (CMUdict for US; a licensed UK lexicon if we ship a UK target). Decide how we handle accent targets: learners choose US or UK, and both are accepted as correct where reasonable.
**Done:** inventory merged and frozen; ML and backend sign off.

### P0-CON-2 L1 error taxonomy
One YAML per launch L1 built from published contrastive-phonology literature and teacher experience. Include prosody (syllable timing, tone transfer, flat stress) not only segments.
**Done:** six profiles merged; each entry cited; reviewed by at least one teacher per L1.

---

## Phase 1

### P1-CON-1 Seed bank
300 minimal pairs, 300 words, 200 sentences, prioritised by the highest-likelihood errors across launch L1s. Perception items (listen and pick) for each minimal pair. Every item phonemised by hand and reviewed.
**Done:** loader validation passes (all phones in inventory, all skills exist); coverage report committed.

### P1-CON-2 Reference audio
Generate US and UK reference audio for every item with the chosen TTS (see models doc), plus a slow version. Human listener QA; re-record or replace bad items. Record minimal pairs with a human voice actor where TTS blurs the contrast.
**Done:** every item has approved audio; QA log committed.

---

## Phase 2

### P2-CON-1 Bank expansion
Grow to 3,000 items: every (phoneme or contrast) × L1 cell with ≥ 20 items across levels; lexical-stress words; sentence-stress and rhythm items with stress marks; connected-speech items (linking, reductions like "gonna", schwa). Use an LLM to draft candidate sentences, then human review; never ship unreviewed items.
**Done:** coverage report green; review log per item.

Also: articulation clips (mouth/tongue animation) for the 20 highest-priority phonemes.

---

## Phase 3

Scenario scripts for conversation mode (interview, workplace, travel, academic), with target vocabulary rich in each L1's weak sounds. Picture-description and open prompts for free speech. Translation of all learner-facing explanations into the launch L1 UI languages, with native-speaker review.

## Phase 5

### P5-CON-1 Human review of translations, content and voices
Machine translation and TTS got us to six UI locales and full reference audio; native speakers have not checked them. Build review packs: per locale, every UI string with screenshot context, every L1 tip and the launch item bank; per voice, every Kokoro clip with its text. A simple review page (or sheet) where a reviewer listens, approves or flags with a reason. Apply fixes by PR; remove items that cannot be fixed. Record reviewer, date and version in `content/`.
**Done:** every string in zh-Hans, zh-Hant, ja, ko, vi and hi, every launch item and every clip approved by a named native reviewer; flagged items fixed or removed.
**Needs Richard:** recruit and pay one native reviewer per locale and a phonetics reviewer for tips and items.
