# Clearspeak public-beta launch test plan (P3-QA-1)

Scope: web app (`web/app`), marketing site (`web/site`), api-gateway, scoring, free-speech (ASR), conversation (LLM + TTS), reports, billing (Stripe test mode), DSAR, i18n (en + six L1 locales). Out of scope: native apps, real cloud production, real Stripe, real pen test and legal review (people), listener-panel validity (needs recruited raters).

## Environments

| Env | Stack | Used for |
|---|---|---|
| mock | `web/app` Vite `MOCK=1` + Prism + WebSocket/phase mocks | UI e2e, a11y, cross-browser, locale overflow |
| fake | api-gateway + Postgres + fake gRPC scorer, fake ASR/TTS/LLM, fake payment | `qa/e2e/run.sh --fake`, `qa/contract/run.sh`, cargo tests |
| real-local | api-gateway + scoring (A.int8.onnx) + SeaweedFS + Ollama qwen2.5:3b + Whisper + Kokoro + stripe-mock | exploratory charters, `pnpm e2e:real`, load (P3-OPS-1) |
| native testers | real-local on the Mac, devices on LAN | per-L1 sessions (people) |

## Entry criteria
- `phase3/integration` builds; `cargo fmt/clippy -D warnings` clean; migrations apply to an empty db.
- OpenAPI 1.x lints (Redocly); web `typecheck`, `lint`, `test` green.
- Fake-mode e2e and contract suites green.

## Exit criteria (launch gate input, the gate itself is the CEO's)
1. Zero open P0 and P1 bugs (bug bar below).
2. All automated suites green: cargo workspace, contract (0 baseline failures), e2e fake, web unit, mock e2e on Chrome desktop and 360 px, site tests.
3. axe WCAG 2.1 A/AA: zero serious/critical on every route/page at desktop and 360 px; keyboard walkthrough of the core flows complete.
4. Browser matrix: Chrome, Edge, Firefox, Safari (desktop), iOS Safari, Android Chrome each ticked with a date and tester (today only Chrome is; see `qa/browsers/matrix.md`).
5. Every charter below run once on real-local with a person; findings triaged.
6. Native-speaker pass per L1 (zh, yue, ja, ko, vi, hi) of UI strings (machine-drafted) and of coach/partner output; zero P1 copy errors.
7. Load: P3-OPS-1 5x launch traffic meets its SLOs (owned by OPS, referenced here).
8. Security: P3-SEC-1 checklist closed; DSAR export/delete verified end to end.

## Bug bar

| Sev | Definition | Examples | Launch |
|---|---|---|---|
| P0 | Data loss or leak, security hole, payment wrong, app unusable for everyone, recording stored without consent | cross-user data access, charge without plan change, deletion not deleting | blocker |
| P1 | Core flow broken or wrong for a class of users; wrong score/feedback shown as fact; WCAG A blocker with no workaround | cannot record on Safari, result never arrives, "mistake" shown for a not-sure word, keyboard trap | blocker |
| P2 | Degraded but workaround exists; AA failure with workaround; copy errors; wrong locale string | focus lost on step change, constant page title, one chip's accessible name | fix before beta if cheap, else ticketed |
| P3 | Cosmetic, minor polish, rare edge | alignment, nonessential copy | backlog |

## Test types and where they live

| Type | Tooling | Location |
|---|---|---|
| Rust unit/integration | `cargo test --workspace` (needs `DATABASE_URL`) | crates |
| API contract | Schemathesis | `qa/contract/run.sh` |
| Core loop e2e | HTTP + WS vs schemas | `qa/e2e/run.sh --fake` |
| Web unit | Vitest | `web/app`, `pnpm test` |
| Web e2e (mock) | Playwright, Chrome desktop + 360 px | `web/app/e2e/mock`, `pnpm e2e` |
| Web e2e (real) | Playwright vs real stack | `pnpm e2e:real` |
| Accessibility | axe-core + keyboard probes | `qa/a11y` |
| Cross-browser | Playwright projects + manual | `qa/browsers` |
| Exploratory | charters | `qa/launch/charters.md` |
| Scoring regression | `qa/regression` | CI |

## Known coverage gaps (honest list)
- Contract run tested 45 of 50 operations; Schemathesis warned that 15 operations only returned 404 (needs richer seed data / stateful links), 1 returned only 401/403, and 3 mostly rejected generated data. Logout, OAuth, `/v1/ws` and config are not fuzzed.
- No real-stack e2e (`pnpm e2e:real`) was run in this pass (needs scoring + S3 + model); one cargo test (`live_ollama_twenty_turns_stay_on_scenario`) is ignored without Ollama.
- Mock e2e exercises Prism examples, not real scoring, so scoring-dependent assertions (verdict wording, intelligibility values) are only checked against canned data.
- Site pricing page was scanned without an API (plans fetch falls back); not verified against a live gateway.
- Firefox, Safari, Edge, iOS and Android: not tested.
- No screen-reader, voice-control, high-contrast/forced-colors, 200% zoom or text-spacing checks yet.
