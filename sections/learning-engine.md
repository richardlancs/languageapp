# Section brief: Learning engine

**Owner:** engine lead / engine agents
**Read first:** `docs/02-system-architecture.md` (skill IDs, events, `ScoringResult`), `sections/content-and-curriculum.md` (skills, items, L1 profiles)

## Mission

Turn scores into learning. Know what each learner can and cannot say, decide what they practise next, schedule reviews before skills fade, explain errors in a way that helps, and prove progress.

The engine is a Rust library crate (`crates/engine`) with pure, deterministic functions wherever possible, plus a NATS consumer that applies updates. Pure functions make offline replay and simulation (P2-QA-1) trivial.

## Core concepts

- **Skill:** what we track (see skill IDs in the architecture doc). Example: `phone:TH`, `phone:T@coda`, `contrast:L-R`, `stress:lexical`.
- **Item:** something the learner says (minimal pair, word, phrase, sentence, prompt). Each item exercises one or more skills, with a primary target.
- **Evidence:** each `PhoneScore` in a result is evidence about one or more skills.
- **Mastery state per (user, skill):** probability of correct production, uncertainty, FSRS memory state (stability, difficulty), last practised.
- **Priority of a skill:** how much fixing it helps intelligibility. Use **functional load** (how many English words the contrast distinguishes) times L1 likelihood. High functional load: /l/–/r/, /n/–/l/, final consonants, /iː/–/ɪ/. Lower: /θ/–/s/ (still noticeable, lower confusion cost). The priority table lives in `content/skills.yaml`.

---

## Phase 1

### P1-ENG-1 Feedback composer v1 (rules)
`fn compose_feedback(result: &ScoringResult, l1: L1, profile: &L1Profile) -> Feedback`
- Pick at most **two** errors to talk about (highest priority × confidence). Learners who get ten corrections at once learn nothing.
- For each: what happened ("You said /s/ instead of /θ/ in *think*"), why ("Mandarin has no /θ/, so it is often replaced by /s/"), how ("Put the tip of your tongue lightly between your teeth and blow air"), and a link to the articulation clip and a 3-item micro-drill.
- Praise one thing done well.
- Templates per error type × phoneme, localised strings keyed for i18n (Phase 3 translates them).
**Done:** every (error type, phoneme) in the L1 taxonomy has a template; snapshot tests over 100 recorded results.

---

## Phase 2

### P2-ENG-1 Learner model
**Starting model (ship first):** per (user, skill) Beta-Bernoulli estimate where each phone verdict above the confidence threshold is weighted evidence (weight = confidence; continuous score mapped to [0,1]). Priors come from the learner's L1 profile (for example a Japanese learner starts with low prior on `contrast:L-R`), updated by the placement test. Recency decay so old evidence counts less.
**Upgrade path (only if it beats the baseline offline):** a logistic performance-factors model or knowledge-tracing model trained across users, with item difficulty and phonetic context features.
Outputs `MasteryState { p_mastery, ci_low, ci_high, n_evidence, trend_7d }` and publishes `mastery.updated`.
**Done:** next-attempt correctness AUC ≥ 0.75 on held-out Phase 1 data; updates idempotent per attempt_id.

### P2-ENG-2 Scheduler
Spaced repetition over **skills**, using FSRS (the `fsrs` Rust crate from the open-spaced-repetition project). Map an attempt's skill score to an FSRS rating (Again / Hard / Good / Easy). A skill becomes "due" when predicted retrievability drops below target (default 0.85). Daily review budget caps load.
**Done:** simulation with synthetic learners shows due reviews stay under budget and mastery does not decay.

### P2-ENG-3 Exercise selector
`fn next_item(state: &LearnerState, session: &SessionPlan, bank: &ItemBank) -> ItemChoice`
Score each candidate item:
`gain = Σ_skills priority(skill) × (1 − p_mastery) × learnability(skill) × due_boost(skill)`
with constraints:
- Target a success rate of about 70–85% (pick difficulty so the learner mostly succeeds).
- Progression within a skill: perception (listen and choose) → isolated word → minimal pair → phrase → sentence → free speech.
- Variety: no more than 3 items in a row on the same skill; interleave 1 review per 3 new.
- Never repeat the exact item within a session unless it is a retry.
Returns the item and a short "why this" string for the UI.
**Done:** offline replay against Phase 1 data plus simulation beats random and fixed curriculum on predicted mastery gain.

### P2-ENG-4 Placement diagnostic
Adaptive test, about 3 minutes, 12–20 items chosen to maximise information about high-priority skills for the learner's L1. Initialises mastery states and sets the first learning plan ("Your top 3 focus sounds").
**Done:** estimates converge within 15 items in simulation; test–retest agreement on 20 real learners.

### P2-ENG-5 LLM coach
Calls Claude Haiku 5.5 (see models doc) with a **structured** input: the top errors (already selected by P1-ENG-1 logic), L1, level, recent history for that skill. The model writes only the explanation and encouragement; it never decides what the errors are.
Guardrails:
- Output is JSON validated against a schema; any phoneme or word mentioned must appear in the input. Otherwise fall back to rule templates.
- Stream to the client after scores are shown (`coach.delta` messages).
- Cache by `(L1, error pattern, level)`; most attempts hit cache.
- Learner's UI language for the explanation, English for the target words.
**Done:** human raters prefer coach output to templates ≥ 70%; zero hallucinated errors in a 500-sample audit.

---

## Phase 3

### P3-ENG-1 Conversation partner
Scenario-based role-play (job interview, ordering food, presentation Q&A, small talk). LLM (Claude Sonnet 5.5) plays the partner with a system prompt per scenario; replies are spoken by TTS. After each learner turn, the free-speech pipeline scores it; the engine logs evidence at lower weight (spontaneous speech is noisier) and the partner gently recasts mispronounced key words. End-of-conversation summary uses the same coach guardrails.
**Done:** median turn latency < 2.5 s; stays in scenario across 20 turns in tests.

### P3-ENG-2 Weekly report and goals
Weekly summary: sounds improved, sounds to focus on, practice time, intelligibility trend, one concrete goal for next week. Generated from data, written up by LLM with the same grounding rules.
**Done:** report numbers match the analytics store exactly; delivered in-app and by email (only with consent).

## Phase 6

### P6-ENG-1 Re-fit on real learners
The engine was tuned on synthetic learners only. Re-fit the learner model and the selector's gain estimates on real attempt histories, replay in the simulation harness, then A/B the new engine against the current one with pre-registered metrics (2-week improvement on top-3 weak sounds, review load, day-7 retention).
**Done:** AUC at least 0.75 on real held-out attempts; the A/B shows equal or better 2-week improvement with no retention drop.
**Needs Richard:** approve the experiment.


## Interfaces

- Consumes `attempt.scored`; publishes `mastery.updated`.
- Called by backend: `compose_feedback`, `next_item`, `placement_next`, `progress_summary`.
- Reads item bank and skill table loaded from `content/` at startup (hot reload in dev).
