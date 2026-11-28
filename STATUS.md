# Build status

Updated: 2026-11-28 05:20 UTC. Phase 1 PRs #9-#18 open; integration PR follows after security fixes. Phase 2 in progress.

| Area | Components | Model | Branch | State | Current task |
|---|---|---|---|---|---|
| Scoring service | P1-ML-1 | Opus | `phase1/scoring` | done | gRPC scoring, GOP parity with Python, p95 205 ms per 4 s clip (int8) |
| Mispronunciation classifier | P1-ML-2 | Opus | `phase1/mdd-scoring` | done | F1 0.562 on speechocean762 test (from 0.347; target 0.65 not met), Rust/Python parity |
| Backend | P1-BE-1, P1-BE-3 | Opus | `phase1/backend` | done | Auth incl. Google OIDC, attempts, WebSocket push; 44 tests; overhead p95 2.6 ms |
| Audio ingest | P1-BE-2 | Sonnet | `phase1/audio` | done | WebM/Ogg/WAV/MP4 decode in 2.2 ms per 4 s clip, S3 blob store |
| Web app | P1-FE-1, P1-FE-2 | Opus | `phase1/web` | done | Auth, onboarding, recorder, results; 56 unit + 8 e2e tests (Chrome only) |
| Seed bank + reference audio | P1-CON-1, P1-CON-2 | Sonnet | `phase1/content` | done | 800 items, 1600 placeholder clips, idempotent seed loader |
| Feedback composer | P1-ENG-1 | Sonnet | `phase1/engine` | done | Rule-based L1-aware tips, 27 tests pass |
| Local stack + CI | P1-OPS-1 | Sonnet | `phase1/ops` | done | Dockerfiles, compose profiles, dev.sh/staging.sh, CI jobs |
| Integration | — | Sonnet (security fixes) | `phase1/integration` | running | Fixing security review findings: audio retention sweeper, upload size cap, scoring auth |
| QA | P1-QA-1 | Sonnet | `phase1/qa` | done | Schemathesis contract tests (1045 cases), core-loop e2e, 60-clip scoring regression; CI jobs |


## Phase 2: the adaptive learner

| Area | Components | Model | Branch | State | Current task |
|---|---|---|---|---|---|
| Contracts | — | Opus + Sonnet | `phase2/foundation` | done | 12 frozen interfaces, OpenAPI 1.1.0-draft.1 |
| Learner engine | P2-ENG-1..4 | Opus | `phase2/engine` | running | Learner model, FSRS scheduler, exercise selector, placement test |
| LLM coach | P2-ENG-5 | Opus | `phase2/coach` | running | Grounded coach text via local Ollama; Claude provider off until approved |
| Backend | P2-BE-1, P2-BE-2 | Opus | `phase2/backend` | running | Session, placement and progress endpoints; NATS event pipeline |
| Content | P2-CON-1 | Sonnet | `phase2/content` | running | Bank to 3,000 items, stress/rhythm and connected-speech drills |
| Web | P2-FE-1, P2-FE-2 | Opus | `phase2/web` | running | Guided sessions, dashboard, streaks, stress and pitch visuals |
| Simulation | P2-QA-1 | Sonnet | `phase2/sim` | done | Synthetic learners, paired A/B with bootstrap CIs; baselines recorded, engine rerun after merge |
| Prosody scorer | P2-ML-1 | Opus | `phase2/prosody` | running | Pitch, stress, rhythm and intonation scoring in Rust |
| Fine-tuned recognizer | P2-ML-2 | Opus | `phase2/finetune` | running | Fine-tuning model A on speechocean762 train (MPS, about 3 h cap) |
