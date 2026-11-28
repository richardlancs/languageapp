# Build status

Updated: 2026-11-28 08:40 UTC. Phases 1-3 built. Phase 1 merged; Phase 2 in #26, Phase 3 in #28 (contains #26 and #25), fine-tune report in #27. Paused before Phase 4.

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
| Integration | — | Opus + Sonnet | `phase1/integration` (PR #19) | done | Everything merged, security fixes in, all checks green locally |
| QA | P1-QA-1 | Sonnet | `phase1/qa` | done | Schemathesis contract tests (1045 cases), core-loop e2e, 60-clip scoring regression; CI jobs |


## Phase 2: the adaptive learner

| Area | Components | Model | Branch | State | Current task |
|---|---|---|---|---|---|
| Contracts | — | Opus + Sonnet | `phase2/foundation` | done | 12 frozen interfaces, OpenAPI 1.1.0-draft.1 |
| Learner engine | P2-ENG-1..4 | Opus | `phase2/engine` | done | Next-attempt AUC 0.769 (target 0.75) with population priors; FSRS-6; selector beats random and fixed curriculum; placement ≤15 items |
| LLM coach | P2-ENG-5 | Opus | `phase2/coach` | done | 500-sample local audit: 0 hallucinations delivered (guardrail caught 12.5%), 16.6% fall back to templates |
| Backend | P2-BE-1, P2-BE-2 | Opus | `phase2/backend` | done | Sessions, placement, progress, coach streaming, NATS outbox pipeline; 2273 contract cases pass; load test needs a quiet machine |
| Content | P2-CON-1 | Sonnet | `phase2/content` | done | 3,156 items, every phone × L1 cell ≥ 29; stress, rhythm, connected speech, perception; Kokoro US/UK voices (listener QA pending) |
| Web | P2-FE-1, P2-FE-2 | Opus | `phase2/web` | done | Today page, placement, guided session, dashboard, coach stream, prosody visuals; 83 unit + 10 e2e (mock) |
| Simulation | P2-QA-1 | Sonnet | `phase2/sim` | done | On the real engine: engine beats fixed curriculum at 14 d (+0.18 vs +0.06 true gain) and random at 56 d after selector tuning |
| Prosody scorer | P2-ML-1 | Opus | `phase2/prosody` | done | Pitch/stress/rhythm/intonation in 2-5 ms per clip; stress accuracy 96.8% equals the base rate (misplaced-stress recall 0), so not usable for verdicts yet |
| Fine-tuned recognizer | P2-ML-2 | Opus | `phase2/finetune` | done | Still training/evaluating |

## Phase 3: open speech and public beta readiness (local only)

| Area | Components | Model | Branch | State | Current task |
|---|---|---|---|---|---|
| Contracts | — | Opus | `phase3/foundation` | done | 18 frozen interfaces, OpenAPI 1.2.0-draft.1, stub crates |
| Free speech | P3-ML-1 | Opus | `phase3/freespeech` | done | Whisper ASR (feature-gated), 60 s answers, low-confidence regions |
| Intelligibility | P3-ML-2 | Opus | `phase3/intelligibility` | done | 0-100 score calibrated on speechocean762 as a listener proxy |
| Conversation | P3-ENG-1 | Opus | `phase3/conversation` | done | Role-play partner via local LLM, Kokoro TTS in Rust |
| Weekly reports | P3-ENG-2 | Sonnet | `phase3/reports` | done | Report + goals, numbers checked against data |
| Billing | P3-BE-1 | Sonnet | `phase3/billing` | done | Stripe test mode against stripe-mock |
| Streaming + backend | P3-BE-2 | Opus | `phase3/streaming` | done | WS audio streaming, partials, conversation/report/DSAR endpoints |
| Web | P3-FE-1, P3-FE-2 | Opus | `phase3/web` | done | Free speech, conversation UI, pricing, 6-locale i18n, marketing site |
| Local prod stack | P3-OPS-1 | Sonnet | `phase3/ops` | done | Prod profile, observability, backups, runbooks, 5× load test |
| Security | P3-SEC-1 | Sonnet | `phase3/security` | done | DSAR export/delete, threat model, review, compliance notes |
| Launch QA | P3-QA-1 | — | `phase3/qa` | done | After integration |
