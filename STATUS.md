# Build status

Updated: 2026-11-28 02:05 UTC. Phase 1 (core loop) in progress. Base branch: `phase1/foundation` (PR #9).

| Area | Components | Model | Branch | State | Current task |
|---|---|---|---|---|---|
| Scoring service | P1-ML-1 | Opus | `phase1/scoring` | done | gRPC scoring, GOP parity with Python, p95 205 ms per 4 s clip (int8) |
| Mispronunciation classifier | P1-ML-2 | Opus | `phase1/mdd` → `phase1/mdd-scoring` | running | GBDT reached F1 0.50 (from 0.35; target 0.65). Now matching Rust features to Python and a bounded push on F1 |
| Backend | P1-BE-1, P1-BE-3 | Opus | `phase1/backend` | done | Auth incl. Google OIDC, attempts, WebSocket push; 44 tests; overhead p95 2.6 ms |
| Audio ingest | P1-BE-2 | Sonnet | `phase1/audio` | done | WebM/Ogg/WAV/MP4 decode in 2.2 ms per 4 s clip, S3 blob store |
| Web app | P1-FE-1, P1-FE-2 | Opus | `phase1/web` | done | Auth, onboarding, recorder, results; 56 unit + 8 e2e tests (Chrome only) |
| Seed bank + reference audio | P1-CON-1, P1-CON-2 | Sonnet | `phase1/content` | done | 800 items, 1600 placeholder clips, idempotent seed loader |
| Feedback composer | P1-ENG-1 | Sonnet | `phase1/engine` | done | Rule-based L1-aware tips, 27 tests pass |
| Local stack + CI | P1-OPS-1 | Sonnet | `phase1/ops` | done | Dockerfiles, compose profiles, dev.sh/staging.sh, CI jobs |
| Integration | — | Opus (web agent) | `phase1/integration` | running | Core loop works end to end: result 159 ms after upload. Now running the web app against the real backend |
| QA | P1-QA-1 | Sonnet | `phase1/qa` | running | Contract tests, end-to-end test, scoring regression suite in CI |

Next: integrate all branches, run the end-to-end loop, then QA, then PRs. Phases 2 to 4 follow back to back.
