# Roadmap and phases (Director view)

## Principle

A phase boundary exists only where work **cannot start** until infrastructure from the previous phase exists. Everything inside a phase runs in parallel, with one agent (or team) per component, coordinated only through the contracts defined in Phase 0.

Component IDs (for example `P1-BE-2`) are used across all section docs. The section doc named in the "Owner doc" column holds the full brief for that component.

The UI/UX overhaul (P5-UX-1 to P5-UX-11) runs alongside Phase 5 and lands before the P5-QA-2 usability sessions; its plan is [`docs/04-ui-ux-overhaul.md`](04-ui-ux-overhaul.md).

```
Phase 0  Foundations & contracts      ──►  everyone can build against stable interfaces
Phase 1  The core loop                ──►  speak → score → see feedback, end to end
Phase 2  The adaptive learner         ──►  the app decides what you practice, and you see progress
Phase 3  Open speech & public beta    ──►  free speaking, conversation, and launch readiness
Phase 4  Mobile                       ──►  PWA, offline drills, reminders, native shells, Rust mobile core
Phase 5  Release candidate            ──►  real phones, real credentials, real people checking our work
Phase 6  Learn from real learners     ──►  consented learner data replaces synthetic learners and public corpora
Phase 7  Classrooms (future, not planned in detail)
```

Phases 0 to 4 are built and merged (see `STATUS.md`). Phases 5 to 7 are the plan from here. From Phase 5 on, many components cannot be finished by agents alone. Each table has a **Needs Richard** column, and the full list, ordered by lead time, is at the end of this document under "What only Richard can do".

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

## Phase 4: Mobile (built)

**Core idea:** Bring the same engine to phones, with offline drills, review reminders and on-device first-pass scoring that the server re-scores when online. The build plan is `docs/phase4-plan.md`; the brief is `sections/mobile-future.md`.

**What was built (PR #30, merged):** drill packs and offline batch attempts, device registration and Web Push reminders, Apple sign-in on the server, an installable PWA with an offline queue, Capacitor iOS and Android shells (generated, never compiled), and the Rust mobile core with UniFFI bindings, which matches the server scorer exactly on 761 phones.

**What it left open, and where it goes now:**

| Open item | Goes to |
|---|---|
| Native shells never compiled, signed or run (no Xcode or Android Studio on the Mac) | P5-MOB-2, P5-MOB-3 |
| Bundled shells cannot reach the API (no configurable server address, no credentialed CORS) | P5-MOB-1 |
| APNs and FCM are fakes behind ports | P5-BE-1 |
| On-device model A INT8 is 358 MB with about 1 GB peak memory, too big for a phone | P5-ML-3, P6-ML-3 |
| Real-Whisper free-speech WER against the prompt is 37.5% | P5-ML-1 |
| Scorer F1 against human labels reads 0 with `A.int8.onnx` | P5-ML-2 |

---

## Phase 5A: Strict, trustworthy scoring

**Core idea:** Strong accents are still scored as acceptable, so the app's main feedback is not useful yet. Phase 5A makes the scorer catch accented and wrong sounds (a three-level verdict: native, accented, wrong), refuse to score audio that is not the target sentence, and serve exactly the stack we evaluated, with guards so native and mildly accented speakers are not punished. It absorbs P5-ML-2. Plan, causes, gates and the ten parallel streams: `docs/phase5a-accuracy-plan.md`. Decisions D-A.1 to D-A.5 await Richard.

## Phase 5: Release candidate

**Core idea:** The product works on a laptop. Phase 5 makes it something a stranger can install from an app store, pay for, and trust with their voice. That means real iPhones and Android phones, live payment and sign-in credentials, a production environment, and real people checking the work we have so far only checked ourselves: native speakers reviewing translations and voices, annotators labelling the benchmark, learners using the app, a penetration tester attacking it and a lawyer reading it. We also fix the two numbers that would embarrass us at launch, the free-speech word error rate and the scorer's agreement with human labels, and start the small on-device model.

**Why it is a phase:** Every component needs something Phase 4 or Phase 3 built: the native shells and mobile core (MOB, ML-3), the push and Apple sign-in ports (BE-1), Stripe billing and the production design (BE-2, OPS-1), the real-Whisper pipeline (ML-1), the full feature set that testers, reviewers, the pen tester and the lawyer look at (CON, QA, SEC). Phase 5 is also where most of the work stops being agent-only, so it is planned around Richard's lead times.

**Ordering inside the phase:** all components start at once. Three have a soft order inside the phase, and the "Done when" says so: the mobile beta cohort in P5-QA-2 joins when P5-MOB-2 and P5-MOB-3 land (the web cohort starts on day one), the pen test in P5-SEC-1 runs once P5-OPS-1 gives it a staging copy of production, and P5-OPS-2 automates what P5-MOB-2 and P5-MOB-3 first do by hand.

| ID | Component | Owner doc | Done when | Needs Richard |
|---|---|---|---|---|
| P5-MOB-1 | Server address for native shells: API base set per build environment, bearer-token auth in the shells, credentialed CORS for the shell origins, hidden override in debug builds only | mobile-future.md | A bundled iOS and Android build signs in, records, scores and works offline against staging, with no hosted-mode workaround | — (D-5.1 decided) |
| P5-MOB-2 | iOS app: compile, sign, run on simulator and one real iPhone; native mic, local notifications, native Sign in with Apple sheet, APNs registration; TestFlight internal build | mobile-future.md | Core loop, offline drills and a reminder work on a real iPhone; build is on TestFlight | **Install Xcode; Apple Developer Program; bundle id, Services ID, Apple sign-in key, APNs key** |
| P5-MOB-3 | Android app: compile, sign, run on emulator and one real phone; FCM registration; Play internal testing track | mobile-future.md | Same as P5-MOB-2 on a real Android phone; build is on the internal track | **Install Android Studio; Google Play Console; Firebase project** |
| P5-MOB-4 | Store billing: StoreKit 2 and Google Play Billing subscriptions, verified on the server and mapped to the same entitlements as Stripe | mobile-future.md | Sandbox purchase, renewal, cancel and refund on both stores change entitlements correctly; a web subscriber is recognised in the app | **Create store products, sign paid-app agreements, tax and banking** (D-5.4 decided) |
| P5-BE-1 | Real push senders: APNs (token-based) and FCM HTTP v1 behind the existing ports, retries, dead-token cleanup | backend.md | A real reminder arrives on a real iPhone and Android phone; invalid tokens are removed | **APNs key and FCM service account into the secret manager** |
| P5-BE-2 | Live credentials cutover: Stripe live mode with regional prices and tax, Google sign-in production client, Apple web sign-in; startup check that refuses mixed test and live keys | backend.md | Staging runs on test keys, production on live keys, and a misconfigured mix fails at startup with a clear error | **Activate Stripe (business and bank details); Google OAuth client and consent-screen verification; enter the live secrets in person** |
| P5-ML-1 | Free-speech WER audit: split the 37.5% into normalisation (numbers, contractions, casing), learner deviation from the prompt, and real misrecognition; add an English text normaliser; per-L1 breakdown | speech-ai-models.md | Report in `ml/reports/` with the breakdown; normalised read-speech WER at most 15%, or a documented reason and a mitigation | — |
| P5-ML-2 | Scorer agreement with human labels: find why F1 against human labels reads 0 with `A.int8.onnx` (label mapping, thresholds or config), fix, re-run on read and free speech | speech-ai-models.md | Human-label F1 reproduces the dev-set figure (0.562) within 0.02, or the cause is documented and fixed | — (D-5.3 decided) |
| P5-ML-3 | Phone-sized student model: distil model A into a small CTC model per `ml/mobile/report.md`, retrain the classifier on its features | speech-ai-models.md | Host gates 1 to 4 in `ml/mobile/report.md` pass: F1 within 0.03 of A, precision at or above A's, native PER within 2 points, at most 40 MB and 150 MB peak memory | **Approve training compute and the LibriSpeech download** |
| P5-CON-1 | Human review of translations, content and voices: review packs per locale (UI strings, L1 tips, item bank) and per voice (Kokoro audio), with listen, approve and flag; apply the fixes | content-and-curriculum.md | Every string in zh-Hans, zh-Hant, ja, ko, vi and hi and every launch item and clip approved by a named native reviewer; flagged items fixed or removed | **Recruit and pay one native reviewer per locale and a phonetics reviewer** |
| P5-QA-1 | Human labels: annotate benchmark v0 (300 clips per L1) and run the listener panel for the intelligibility score | qa-and-evaluation.md | Benchmark v0 frozen with kappa reported; intelligibility correlation measured on panel ratings | **Recruit and pay annotators and listeners** |
| P5-QA-2 | User testing and closed beta: 5 moderated usability sessions per primary L1, then a 2-week closed beta of 50 to 200 learners on web, then iPhone and Android | qa-and-evaluation.md | Usability findings fixed or ticketed; beta runs 2 weeks with no open P0 or P1; day-7 retention and improvement measured | **Recruit testers; run or approve the sessions; sign off consent forms** |
| P5-SEC-1 | External penetration test against a staging copy of production, the native apps and native sign-in, per `docs/security/pentest-scope.md`; fix findings | security-privacy.md | Vendor report received; no open high or critical findings; re-test passes | **Choose, contract and pay the vendor; sign the test authorisation** |
| P5-SEC-2 | Legal review packet: privacy policy, terms, consent copy, store privacy labels, voice and biometric law, China cross-border plan, subscription disclosures | security-privacy.md | Counsel's written sign-off; store privacy labels match what the code collects | **Engage counsel; final sign-off** |
| P5-OPS-1 | Production environment for real: provision the Phase 3 design in the cloud, GPU scoring with enough sessions to pass the 5× load test, backups, alerts, domains | infrastructure-devops.md | 5× load test and restore drill pass in the cloud; on-call runbooks point at real dashboards | **Cloud account, region, budget and domain; approve the first apply** |
| P5-OPS-2 | Mobile release pipeline: CI builds and signs both apps, bumps versions, uploads to TestFlight and the Play internal track | infrastructure-devops.md | A tagged commit produces both store builds with no manual step | **Put signing certificates and store API keys into CI secrets** |
| P5-BIZ-1 | Store listings and launch materials: listings, screenshots and keywords in English plus six locales, age rating, support page, pricing table per region | launch-and-business.md | Both listings submitted for review and approved | **Approve copy and prices; submit** |

**Exit gate:** a release candidate. iOS on TestFlight and Android on the internal track, both pointed at production; the closed beta ran 2 weeks with no open P0 or P1; the pen test has no open high finding; counsel signed off; every locale and voice reviewed. Then Richard makes the public launch call. It is a CEO decision, not automatic.

---

## Phase 6: Learn from real learners

**Core idea:** Until now every model and every engine setting was tuned on public corpora and synthetic learners. After launch we have something better: real learners who opted in to model improvement, human labels, and a field signal on every attempt. Phase 6 turns that into a flywheel. The scorer gets fine-tuned on real accented speech to close the F1 gap, stress feedback comes back on, the engine is re-fitted on real learning curves, the small model goes onto phones, and every "this feedback was wrong" tap becomes a test case.

**Why it is a phase:** It needs production with real users and consent records (P5-OPS-1, the Phase 3 training-data filter), the human-labelled benchmark (P5-QA-1), real phones in the field (P5-MOB-2, P5-MOB-3), the student model (P5-ML-3) and live billing (P5-BE-2). None of it can start on synthetic data.

| ID | Component | Owner doc | Done when | Needs Richard |
|---|---|---|---|---|
| P6-ML-1 | Fine-tune the acoustic model and classifier on opt-in learner audio plus the human-labelled subset; shadow-deploy, promote by gate | speech-ai-models.md | MDD F1 at least 0.65 on benchmark v0 (today 0.562); no L1 regresses | Approve training compute |
| P6-ML-2 | Stress verdicts back on: retrain lexical stress on annotated learner data | speech-ai-models.md | Stress recall at least 0.6 at precision at least 0.8 vs. annotators; verdicts shown only when the gate passes | — |
| P6-ML-3 | Ship the student model on device: on-demand asset pack, device gates on real phones, field agreement from `apply_server_result`, remote kill switch in `/v1/config` | mobile-future.md | Gate 5 in `ml/mobile/report.md` passes on a mid-range phone; at least 90% of phones agree with the server re-score in the field | Approve the release |
| P6-ML-4 | Intelligibility score v1 calibrated on the listener panel and real learners | speech-ai-models.md | Pearson r at least 0.7 on held-out panel clips | — |
| P6-ENG-1 | Re-fit the learner model and selector on real learners; A/B against the current engine | learning-engine.md | AUC at least 0.75 on real held-out attempts; A/B shows equal or better 2-week improvement | Approve the experiment |
| P6-BE-1 | Pricing and paywall experiments by region across Stripe and both stores | backend.md | Two pre-registered experiments read out on conversion, refunds and retention | **Approve prices and experiment design** |
| P6-FE-1 | "This feedback was wrong" button and in-app feedback, plus the UX fixes the beta found | frontend-uiux.md | Reports reach the triage queue with attempt id and model version; top beta findings shipped | — |
| P6-QA-1 | Field quality loop: triage wrong-feedback reports, label them, grow a regression set the scorer must pass | qa-and-evaluation.md | Weekly triage; the regression set runs in CI | — |
| P6-OPS-1 | Unit cost at real traffic: per-learner inference and LLM cost, batching and autoscaling tuned | infrastructure-devops.md | Cost per active learner per month under $0.40 on a month of real traffic | — |
| P6-SEC-1 | Production privacy audit: retention deletes really run, only opt-in audio reaches training, staff audio access log reviewed | security-privacy.md | Audit report; any gap fixed within a week | — |

**Exit gate:** the success metrics in `docs/00-vision-and-strategy.md` measured on real learners (day-7 retention at least 35%, at least 60% improve on their top-3 weak sounds in 2 weeks, cost under $0.40). The vision's F1 target of 0.75 stays the long-run bar; Phase 6 commits to 0.65.

---

## Phase 7: Classrooms (future)

**Core idea:** Schools and tutoring centres buy seats; teachers see where their students struggle by sound and by L1. Not planned in detail yet. It needs organisations, seat billing, teacher dashboards, school sign-in (SSO) and, if schools serve under-18s, a children's-privacy plan we do not have. It becomes a phase only once Phase 6 shows the consumer product retains learners, because a classroom product built on an unproven engine sells the wrong thing.

---

## What only Richard can do

Ordered by lead time, longest first, so the slow ones start now. Agents prepare everything around each item, such as drafts, scope documents, checklists and review tools, but cannot finish them.

**Decisions (Richard approved all five as recommended on 2026-11-28 and 2026-11-29, in the project chat and this thread):**

| ID | Decision | Approved | Unblocks |
|---|---|---|---|
| D-5.1 | How the phone apps find the server | Bake the API address into each build per environment (staging, production); no user-facing setting; a hidden override in debug builds only | P5-MOB-1, and so every native component |
| D-5.2 | What the phone apps do offline without a phone-sized model | Ship v1 with offline recording, reference audio and a queue that the server scores on reconnect; on-device first-pass scoring waits for the student model (P6-ML-3). Model A at 358 MB and 1 GB memory does not ship | P5-MOB-2, P5-MOB-3 |
| D-5.3 | Adopt the fine-tuned model (+0.049 F1, just under the +0.05 bar)? | Not now. Re-decide once P5-QA-1 gives human labels; fold into P6-ML-1 | P5-ML-2 |
| D-5.4 | How to sell subscriptions inside the phone apps | In-app purchase through StoreKit and Play Billing alongside Stripe on the web, since store rules generally require it for digital subscriptions sold in the app. Counsel confirms in P5-SEC-2 | P5-MOB-4 |
| D-5.5 | Public launch | Richard makes the call at the Phase 5 exit gate; not automatic | Phase 6 |

**Actions (in lead-time order):**

| Action | Typical lead time | For |
|---|---|---|
| Engage privacy counsel (voice data, PIPL, store labels, terms) | weeks | P5-SEC-2 |
| Choose and contract a pen-test vendor | weeks | P5-SEC-1 |
| Recruit native reviewers (6 locales), annotators and a listener panel | 1 to 3 weeks | P5-CON-1, P5-QA-1 |
| Recruit usability testers and beta learners | 1 to 2 weeks | P5-QA-2 |
| Apple Developer Program ($99 a year) and Google Play Console ($25 once); D-U-N-S number if enrolling as a company | days to 2 weeks | P5-MOB-2, P5-MOB-3 |
| Activate Stripe live mode (business and bank details) | days | P5-BE-2 |
| Google OAuth consent-screen verification | days to weeks | P5-BE-2 |
| Cloud account, region, budget and domain | days | P5-OPS-1 |
| Install Xcode and Android Studio on the Mac | hours | P5-MOB-2, P5-MOB-3 |
| Create keys (Apple sign-in, APNs, FCM, store API) and put them in the secret manager and CI in person | hours | P5-BE-1, P5-BE-2, P5-OPS-2 |
| Approve spend: training compute, LibriSpeech download, reviewers, vendor, counsel, cloud | — | P5-ML-3, and the above |

Claude never handles live keys, passwords or payment details. Richard enters those in person.

---

## Parallelism summary

| Phase | Parallel components | Max useful agents at once |
|---|---|---|
| 0 | 11 | 8 to 11 |
| 1 | 12 | 8 to 12 |
| 2 | 13 | 8 to 13 |
| 3 | 11 | 8 to 11 |
| 4 | 3 agent branches + integration | 3 to 4 (cost cap) |
| 5 | 17 (agents build all of them, but 16 need a step from Richard: a decision, an account, a key or a person to recruit) | 3 to 4 (cost cap) |
| 6 | 10 | 3 to 4 (cost cap) |

## Decision log (to be maintained)

| Date | Decision | Why |
|---|---|---|
| 2026-11-27 | Rust for all request-path services; Python only for offline training/eval | Speed, memory safety, single-binary deploys; ML ecosystem gap handled with ONNX |
| 2026-11-27 | Web first, API designed mobile-ready | Fastest path to validation |
| 2026-11-27 | P0-ML-1: acoustic model `wav2vec2-lv-60-espeak-cv-ft` (Apache-2.0) served via ONNX Runtime; L2-ARCTIC evaluation-only (CC BY-NC) | Best AUC and native PER, B's F1 edge under the 0.03 bar, ~160 ms per 4 s clip on CPU; see `ml/reports/p0-bakeoff.md` |
| 2026-11-27 | Self-host speech models; use a hosted LLM for coaching | Speech is high volume and latency-critical; coaching text is low volume and benefits from frontier quality |
| 2026-11-28 | Phase 4 built as PWA + Capacitor shells + Rust mobile core (UniFFI); native compile deferred | No Xcode or Android SDK on the build Mac; one web build serves all three targets |
| 2026-11-28 | D-5.1: phone apps get the API address per build environment; no user setting; hidden override in debug builds only | Staging and production builds stay separate; no misconfigured installs |
| 2026-11-28 | D-5.2: mobile v1 ships without on-device scoring; offline attempts queue for server scoring | Model A (358 MB, about 1 GB memory) is too big; the student model ships in P6-ML-3 |
| 2026-11-28 | D-5.3: do not adopt the Phase 2 fine-tuned model now (+0.049 F1, under the +0.05 bar); revisit in P6-ML-1 with human labels | The gate exists to avoid promoting on noise |
| 2026-11-28 | D-5.4: sell subscriptions in the phone apps through StoreKit and Play Billing alongside Stripe; counsel confirms in P5-SEC-2 | Store rules generally require in-app purchase for digital subscriptions sold in the app |
| 2026-11-28 | D-5.5: public launch is Richard's call at the Phase 5 exit gate | CEO decision, not automatic |
