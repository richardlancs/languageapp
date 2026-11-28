# Build status

Updated: 2026-11-28 11:10 UTC. Phase 4 complete up to the native compile; paused for review.

## Merged to main
Phases 1, 2 and 3 (PRs #9-#24, #26-#28), and #29 (private paths and dev creds read from `.env`). #25 closed (superseded by #26).

## Open PRs
| PR | What | State |
|---|---|---|
| #30 `phase4/integration` | Phase 4: mobile (backend, PWA + Capacitor shells, mobile core, real-Whisper eval) | Review |

## Phase 4: mobile (done up to native builds)
Plan: `docs/phase4-plan.md`. No Xcode or Android SDK on the Mac.

| Area | Model | Branch | State | Result |
|---|---|---|---|---|
| Backend: drill packs, offline batch attempts, devices, Web Push reminders, Apple sign-in | Sonnet | `phase4/backend` | done | 13 new gateway tests; reminder window wraps past midnight; OpenAPI 1.3.0-draft.1; `api-gateway vapid-keygen` |
| App: PWA, offline queue, reminders, Capacitor iOS/Android shells | Sonnet | `phase4/app` | done | 134 unit; mock e2e green on Chrome (CI) and WebKit (local); Firefox doesn't launch on macOS 27; shells generated, not compiled |
| Mobile core: Rust + UniFFI | Opus | `phase4/core` | done | Exact parity with the server scorer on 761 phones; iOS/Android `cargo check` and staticlibs build; Swift bindings compile + smoke test; Kotlin not compiled |
| Real-Whisper free-speech eval | Sonnet | `eval/whisper` | done | Metal, 198/199 clips: p50 456 ms, p95 754 ms, RTF 0.14; WER vs prompt 37.5%; 60 s answer streamed final p50 0.08 ms (batch 4.2 s) |
| Integration | — | `phase4/integration` (PR #30) | done | DSAR covers the 5 new tables; 448 Rust tests pass; contract run covers drill-packs/devices; new mobile-core CI job |

Next (Phase 4 follow-ups): configurable API base + credentialed CORS for the bundled native shells; real APNs/FCM tokens; `ml/mobile/report.md` and `docs/mobile-core.md` (drafted, not committed); inspect the 37.5% WER (number/format vs misrecognition); vs-human-label F1 is 0 for both free and read speech with `A.int8.onnx`, check the scorer config.

## Environment facts
- `.env` (gitignored, mode 600) in the main checkout holds CLEARSPEAK_ML_DIR, MODEL_PATH, LEXICON_PATH, WHISPER_MODEL_PATH and dev S3 values.
- Models: Whisper `~/clearspeak-models/whisper/ggml-large-v3-turbo.bin` (1.6 GB, verified); Kokoro `~/clearspeak-models/kokoro/`; acoustic model, data and venv in `~/languageapp-phase0-speech-ai/ml`.
- Playwright Firefox and WebKit are installed. cmake is not (use a throwaway pip venv).
- `~/.claude/settings.json` trusts `/Users/richardlan/languageapp*` and allows `gh pr merge` (run it as a single plain command).
- Local Postgres on localhost:5432 works for `sqlx::test` (`DATABASE_URL=postgres://$USER@localhost:5432/postgres`); `.env`'s DATABASE_URL is blank until `scripts/dev.sh up`.
- Whisper on Metal: `--features metal` on clearspeak-freespeech.

## Only a person can do
Install Xcode and Android Studio; Apple/Google developer accounts, Sign in with Apple keys, APNs/FCM; Stripe test keys; Google OAuth credentials; human review of translations, content and Kokoro audio; listener panel, usability tests, benchmark v0 annotation; pen test and legal review; decide on the fine-tuned model (+0.049 F1, just under the +0.05 bar).

## Known gaps
MDD F1 0.562 (target 0.65); stress verdicts hidden (recall 0); real scoring can't sustain 5× launch load on this Mac; engine tuned on synthetic learners only.
