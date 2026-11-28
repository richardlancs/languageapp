# Build status

Updated: 2026-11-28 10:00 UTC. Handoff point: this session is ending; a fresh session continues Phase 4.

## Merged to main
Phases 1, 2 and 3 (PRs #9-#24, #26-#28). #25 closed (superseded by #26).

## Open PRs
| PR | What | State |
|---|---|---|
| #29 `chore/private-paths-to-env` | Machine paths and dev S3 creds read from `.env` (no real secrets were ever committed) | Ready to merge |

## Phase 4: mobile (in progress)
Plan: `docs/phase4-plan.md` on `phase4/foundation` (no Xcode or Android SDK on the Mac, so native builds can't run here).

| Area | Model | Branch / worktree | State | Next |
|---|---|---|---|---|
| Backend: drill packs, offline batch attempts, devices + Web Push reminders, Apple sign-in | Sonnet | `phase4/backend`, `../languageapp-p4-backend` | WIP pushed at handoff | Finish interfaces 1-4, OpenAPI 1.3, contract run |
| App: PWA, offline queue, reminders UI, Capacitor iOS/Android shells | Sonnet | `phase4/app`, `../languageapp-p4-app` | WIP pushed at handoff | Finish; run mock e2e on Chromium, Firefox, WebKit (now installed) |
| Mobile core: Rust + UniFFI, offline scoring, Swift/Kotlin bindings | Opus | `phase4/core`, `../languageapp-p4-core` | WIP pushed at handoff | Finish host tests, bindings, `ml/mobile/report.md` |
| Real-Whisper free-speech eval | Sonnet | `eval/whisper`, `../languageapp-whisper-eval` | WIP pushed at handoff | Finish 199-clip eval + 60 s latency, update `qa/benchmark/freespeech/README.md` |
| Phase 4 integration | — | `phase4/integration` (not created) | Not started | Merge the three branches, add `crates/mobile-core` to CI, PR |

## Environment facts
- `.env` (gitignored, mode 600) in the main checkout holds CLEARSPEAK_ML_DIR, MODEL_PATH, LEXICON_PATH, WHISPER_MODEL_PATH and dev S3 values.
- Models: Whisper `~/clearspeak-models/whisper/ggml-large-v3-turbo.bin` (1.6 GB, verified); Kokoro `~/clearspeak-models/kokoro/`; acoustic model, data and venv in `~/languageapp-phase0-speech-ai/ml`.
- Playwright Firefox and WebKit are installed. cmake is not (use a throwaway pip venv).
- `~/.claude/settings.json` now trusts `/Users/richardlan/languageapp*` and allows merges and model downloads; this takes effect in new sessions.

## Only a person can do
Install Xcode and Android Studio; Apple/Google developer accounts, Sign in with Apple keys, APNs/FCM; Stripe test keys; Google OAuth credentials; human review of translations, content and Kokoro audio; listener panel, usability tests, benchmark v0 annotation; pen test and legal review; decide on the fine-tuned model (+0.049 F1, just under the +0.05 bar).

## Known gaps
MDD F1 0.562 (target 0.65); stress verdicts hidden (recall 0); real scoring can't sustain 5× launch load on this Mac; engine tuned on synthetic learners only.
