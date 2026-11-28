# Roadmap and phases (Director view)

## Principle

A phase boundary exists only where work **cannot start** until infrastructure from the previous phase exists. Everything inside a phase runs in parallel, with one agent (or team) per component, coordinated only through the contracts defined in Phase 0.

Component IDs (for example `P1-BE-2`) are used across all section docs. The section doc named in the "Owner doc" column holds the full brief for that component.

The UI/UX overhaul (P5-UX-1 to P5-UX-11) runs alongside Phase 5 and lands before the P5-QA-2 usability sessions; its plan is [`docs/04-ui-ux-overhaul.md`](04-ui-ux-overhaul.md).

```
Phase 0  Foundations & contracts      ──►  everyone can build against stable interfaces
Phase 1  The core loop                ──►  speak → score → see feedback, end to end
Phase 2  The adaptive learner         ──►  the app decides what you practise, and you see progress
Phase 3  Open speech & public beta    ──►  free speaking, conversation, and launch readiness
Phase 4  Mobile (future, not planned in detail)
```

---

## Phase 0: Foundations and contracts

**Core idea:** Agree on every interface before anyone builds behind it, and pick the speech models with evidence. At the end of Phase 0 nobody has a working product, but every later agent can work alone without waiting on another.

**Why it is a phase:** All later work depends on the API contract, the database schema, the phoneme inventory and the chosen models. These are cheap to change now and expensive later.

| ID | Component | Owner doc | Done when |
|---|---|---|---|
| P0-ARCH-1 | Cargo workspace skeleton, crate boundaries, shared `domain` crate types | backend.md | `cargo build` and `cargo test` pass on an empty workspace with all crates stubbed |
| P0-ARCH-2 | OpenAPI 3.1 contract for v1 (auth, attempts, exercises, progress) and the WebSocket message schema | backend.md | Spec reviewed by frontend and engine owners; mock server generated from it |
| P0-BE-1 | Postgres schema v1 and migration tooling | backend.md | Migrations apply cleanly; ER diagram committed |
| P0-ML-1 | Model bake-off: phoneme recognizer, aligner, ASR on accented-English data | speech-ai-models.md | Written report with accuracy, latency and cost for each candidate; final choice recorded |
| P0-ML-2 | Rust inference spike: load chosen phoneme model through ONNX Runtime in Rust, score one file | speech-ai-models.md | CLI that prints per-phoneme posteriors for a WAV in under 300 ms on target hardware |
| P0-CON-1 | Canonical phoneme inventory (ARPAbet + IPA mapping) and pronunciation lexicon choice | content-and-curriculum.md | `phonemes.json` and lexicon loader spec committed; frozen for Phase 1 |
| P0-CON-2 | L1 error taxonomy for the six launch L1s | content-and-curriculum.md | `l1_profiles/*.yaml` with expected substitutions, deletions, insertions, prosody habits, each cited |
| P0-UX-1 | Design system, information architecture, key screen wireframes | frontend-uiux.md | Figma/HTML wireframes for onboarding, drill, results, dashboard; tokens file |
| P0-OPS-1 | Repo, CI (fmt, clippy, test, audit), environments plan, secrets handling | infrastructure-devops.md | CI green on every PR; `.env.example` committed |
| P0-SEC-1 | Data classification, consent model, retention policy | security-privacy.md | Policy doc approved; consent fields present in schema P0-BE-1 |
| P0-QA-1 | Evaluation benchmark design and annotation guidelines | qa-and-evaluation.md | Guidelines written; first 200 utterances annotated |

**Exit gate:** contracts frozen as `v1`, model choice signed off, CI green.

---

## Phase 1: The core loop

**Core idea:** A learner can pick a target sentence, record it in the browser, and within about a second see each sound marked correct, mispronounced or missing, with a short L1-aware explanation. This is the product's atom. Nothing adaptive yet.

**Why it is a phase:** Needs the Phase 0 API contract, schema, inventory and chosen models.

| ID | Component | Owner doc | Done when |
|---|---|---|---|
| P1-BE-1 | Auth and user profile (incl. L1, goals, consent) | backend.md | Email + OAuth login; profile endpoints match spec |
| P1-BE-2 | Audio ingest: upload/stream, validation, normalisation to 16 kHz mono, object storage | backend.md | Accepts WebM/Opus and WAV; rejects silence/clipping with clear error codes |
| P1-BE-3 | Attempt orchestration: create attempt, call scoring service, persist results, push via WebSocket | backend.md | Attempt lifecycle states tested; p95 orchestration overhead < 100 ms |
| P1-ML-1 | Scoring service v1: G2P → forced alignment → phoneme recognition → GOP scores per phone | speech-ai-models.md | gRPC service returns `ScoringResult` per contract; meets Phase 0 latency target |
| P1-ML-2 | Mispronunciation classifier: map scores + recognized phones to error type (substitution, deletion, insertion) using L1 priors | speech-ai-models.md | F1 ≥ 0.65 on benchmark v0 |
| P1-ENG-1 | Feedback composer v1 (rule-based): turn a `ScoringResult` + L1 profile into learner-facing tips | learning-engine.md | Every error type in the taxonomy has a template; snapshot tests |
| P1-CON-1 | Seed exercise bank: 300 minimal pairs, 300 words, 200 sentences tagged by target phoneme and L1 | content-and-curriculum.md | Bank loads into DB; every item has reference audio |
| P1-CON-2 | Reference audio generation (TTS, two voices, US and UK) | content-and-curriculum.md | Audio for every seed item, QA'd by a listener |
| P1-FE-1 | Web app shell, auth screens, onboarding (L1 picker, mic check, consent) | frontend-uiux.md | Works in Chrome, Safari, Firefox, Edge on desktop and mobile browser |
| P1-FE-2 | Recorder + results view: waveform, per-phoneme colouring, tap-to-hear reference vs. yours | frontend-uiux.md | Usability test with 5 learners passes |
| P1-OPS-1 | Dev and staging environments, GPU/CPU inference host, object storage, Postgres | infrastructure-devops.md | One-command staging deploy (not to production) |
| P1-QA-1 | Contract tests, end-to-end test of the core loop, scoring regression suite | qa-and-evaluation.md | Runs in CI on every PR |

**Exit gate:** internal alpha. Ten testers complete 20 attempts each with no blocking bugs; feedback latency target met.

---

## Phase 2: The adaptive learner

**Core idea:** The app now remembers. Every attempt updates a model of what this learner can and cannot say. The engine chooses the next exercise, schedules reviews before skills decay, and shows the learner their progress. An LLM coach turns raw scores into natural, encouraging explanations. Stress and rhythm join sound-level scoring.

**Why it is a phase:** The learner model needs real scored attempts (Phase 1) to train and validate. The prosody scorer reuses the Phase 1 aligner. The dashboard needs the attempt history to exist.

| ID | Component | Owner doc | Done when |
|---|---|---|---|
| P2-ENG-1 | Learner model: per-phoneme (and per-context) mastery estimate with uncertainty | learning-engine.md | Predicts next-attempt correctness with AUC ≥ 0.75 on held-out Phase 1 data |
| P2-ENG-2 | Scheduler: spaced repetition (FSRS) over skills, not cards | learning-engine.md | Simulation shows review load stays under daily budget |
| P2-ENG-3 | Exercise selector: picks the item maximising expected learning gain within session goals | learning-engine.md | Offline replay beats random and fixed-curriculum baselines |
| P2-ENG-4 | Placement diagnostic: 3-minute test that initialises the learner model | learning-engine.md | Estimates converge within 15 items in simulation |
| P2-ENG-5 | LLM coach: natural-language feedback and articulation tips, grounded in scores | learning-engine.md | Human raters prefer it to P1-ENG-1 templates ≥ 70% of the time; no hallucinated errors |
| P2-ML-1 | Prosody scorer: lexical stress, sentence stress, rhythm (nPVI), intonation contour | speech-ai-models.md | Stress placement accuracy ≥ 85% vs. annotators |
| P2-ML-2 | Fine-tune phoneme recognizer on L2-accented data (from P0 corpora + consented user data) | speech-ai-models.md | Benchmark F1 improves by ≥ 0.05 over P1 model |
| P2-BE-1 | Engine API endpoints: next exercise, session plan, progress queries | backend.md | Endpoints match spec v1.1; load-tested |
| P2-BE-2 | Event pipeline: attempt events → learner model updates → analytics store | backend.md | At-least-once delivery; idempotent updates |
| P2-CON-1 | Expand bank to 3,000 items; add stress/rhythm drills and connected-speech items | content-and-curriculum.md | Coverage report: every phoneme × L1 cell has ≥ 20 items |
| P2-FE-1 | Session flow driven by engine; progress dashboard; streaks | frontend-uiux.md | Learner can complete a 10-minute guided session end to end |
| P2-FE-2 | Prosody visuals: stress dots, pitch contour overlay | frontend-uiux.md | Usability test passes |
| P2-QA-1 | Engine simulation harness (synthetic learners) and A/B framework | qa-and-evaluation.md | Engine changes can be compared offline before shipping |

**Exit gate:** closed beta with 200 learners; engine beats fixed curriculum on 2-week improvement.

---

## Phase 3: Open speech and public beta

**Core idea:** Move beyond reading prompts. Learners speak freely (describe a picture, answer interview questions, hold a short conversation with an AI partner), and we score intelligibility in spontaneous speech. In parallel, the platform is hardened for paying users.

**Why it is a phase:** Free-speech scoring needs ASR plus the Phase 2 prosody scorer and learner model; conversation needs the LLM coach; billing needs a stable product to charge for.

| ID | Component | Owner doc | Done when |
|---|---|---|---|
| P3-ML-1 | Free-speech pipeline: ASR transcript → alignment to recognized words → phoneme + prosody scoring with confidence | speech-ai-models.md | Works on 60 s answers; flags low-confidence regions instead of guessing |
| P3-ML-2 | Intelligibility score model: one 0–100 number calibrated against listener ratings | speech-ai-models.md | Correlation ≥ 0.7 with listener panel |
| P3-ENG-1 | Conversation partner: LLM role-play (interview, small talk, presentation Q&A) with TTS voice | learning-engine.md | Turn latency < 2.5 s; stays on scenario |
| P3-ENG-2 | Weekly report generator and goal tracking | learning-engine.md | Emailed/in-app report with trends and next focus |
| P3-BE-1 | Billing and plans (Stripe), entitlements, usage limits | backend.md | Test-mode purchase flow passes end to end |
| P3-BE-2 | Streaming audio over WebSocket for long answers, partial results | backend.md | 60 s answer streams with partial feedback |
| P3-FE-1 | Free-speech and conversation UI | frontend-uiux.md | Usability test passes |
| P3-FE-2 | Marketing site, pricing, i18n of UI into launch L1s | frontend-uiux.md | UI available in zh-Hans, zh-Hant, ja, ko, vi, hi |
| P3-OPS-1 | Production environment, autoscaling inference, observability, on-call | infrastructure-devops.md | Load test at 5× expected launch traffic passes |
| P3-SEC-1 | Security review, pen test, data export/delete tooling, regional compliance | security-privacy.md | No open high findings; DSAR flow works |
| P3-QA-1 | Launch test plan, accessibility audit, cross-browser matrix | qa-and-evaluation.md | WCAG 2.1 AA; all P0/P1 bugs closed |

**Exit gate:** public beta launch decision (a CEO call, not automatic).

---

## Phase 4: Mobile (future)

**Core idea:** Bring the same engine to iOS and Android, with offline drills and on-device first-pass scoring. Not planned in detail yet; see `sections/mobile-future.md` for what we keep mobile-ready now.

---

## Parallelism summary

| Phase | Parallel components | Max useful agents at once |
|---|---|---|
| 0 | 11 | 8 to 11 |
| 1 | 12 | 8 to 12 |
| 2 | 13 | 8 to 13 |
| 3 | 11 | 8 to 11 |

## Decision log (to be maintained)

| Date | Decision | Why |
|---|---|---|
| 2026-11-27 | Rust for all request-path services; Python only for offline training/eval | Speed, memory safety, single-binary deploys; ML ecosystem gap handled with ONNX |
| 2026-11-27 | Web first, API designed mobile-ready | Fastest path to validation |
| 2026-11-27 | P0-ML-1: acoustic model `wav2vec2-lv-60-espeak-cv-ft` (Apache-2.0) served via ONNX Runtime; L2-ARCTIC evaluation-only (CC BY-NC) | Best AUC and native PER, B's F1 edge under the 0.03 bar, ~160 ms per 4 s clip on CPU; see `ml/reports/p0-bakeoff.md` |
| 2026-11-27 | Self-host speech models; use a hosted LLM for coaching | Speech is high volume and latency-critical; coaching text is low volume and benefits from frontier quality |
