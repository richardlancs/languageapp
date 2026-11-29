# Section brief: Frontend and UI/UX

**Owner:** frontend lead + designer / frontend agents
**Read first:** `openapi/openapi.yaml` (once P0-ARCH-2 lands; build against its mock server), `docs/02-system-architecture.md`

Richard's direction is backend first; this brief exists so the frontend can run in parallel against the API mock without waiting.

**UI/UX overhaul:** [`docs/04-ui-ux-overhaul.md`](../docs/04-ui-ux-overhaul.md) holds the plan (components P5-UX-1 to P5-UX-11) that runs alongside Phase 5 and must land before the P5-QA-2 usability sessions. Its motion table, button rules, multilingual type rules and design QA loop apply to every screen in this brief; where they differ from the design principles below, the overhaul doc wins.

## Mission

Make speaking practice feel safe, quick and rewarding. A learner who is embarrassed about their accent should feel coached, never graded.

## Stack (decide finally in P0-UX-1)

TypeScript + React. Vite SPA or Next.js (choose by whether the marketing site shares the codebase). Tailwind or CSS modules with design tokens. API client generated from OpenAPI. Audio: `MediaRecorder` (WebM/Opus), Web Audio API for live level meter and waveform, AudioWorklet if we need raw PCM. Optional Rust→WASM module later for client-side VAD/pitch preview. PWA-ready (installable) as a bridge to mobile.

## Design principles

1. **One thing at a time.** One prompt, one record button, one key correction.
2. **Hear the difference.** Every correction offers "play reference" and "play yours" side by side, and slow playback.
3. **Show, don't score-shame.** Colour sounds green / amber / red with labels, avoid big red failure states; lead with what went well.
4. **L1-aware language.** Explanations in the learner's UI language; target words in English.
5. **Fast.** Feedback visible within about a second of stopping; show a skeleton of the result immediately.
6. **Accessible.** WCAG 2.1 AA; never colour-only meaning; keyboard-operable recorder; captions on articulation videos.
7. **Mobile-browser first layout.** Many learners will open it on a phone browser before the native app exists.

## Key screens

- Onboarding: choose L1 and UI language, goal (interview, exam, work, travel), target accent, mic permission and mic check, consent (voice processing required; model-improvement optional).
- Drill: prompt text with phonetic hint toggle, play reference, big record button with live level meter, auto-stop on silence.
- Results: sentence with each word tappable; word expands to phones coloured by verdict; "you said / target" for the top 1–2 errors; tip; "try again" and "next".
- Session (Phase 2): engine-driven flow, progress bar, "why this exercise" chip.
- Dashboard (Phase 2): focus sounds, mastery per skill over time, streak, intelligibility trend.
- Prosody view (Phase 2): stress dots over syllables; pitch contour of yours vs. reference.
- Free speech and conversation (Phase 3): chat-style turns, speaking indicator, post-conversation summary.

---

## Phase 0

### P0-UX-1 Design system and wireframes
Information architecture, design tokens (colour, type with CJK and Devanagari font fallbacks, spacing), component inventory (record button states, phone chip, word card, audio compare player), wireframes for all Phase 1 screens and low-fi for Phase 2.
**Done:** reviewed by CEO/director; tokens file committed.

## Phase 1

### P1-FE-1 Shell, auth, onboarding
App shell, routing, auth screens (email + Google + Apple), onboarding flow including mic check that detects silent/noisy mic and guides fixes.
**Done:** works on current Chrome, Safari, Firefox, Edge on desktop; iOS Safari and Android Chrome.

### P1-FE-2 Recorder and results
Recorder component with permission handling, level meter, max duration, upload with retry, WebSocket subscription for `attempt.result`. Results view per the key screens list.
**Done:** usability test with 5 target learners; no one is confused about what to fix next.

## Phase 2

### P2-FE-1 Session flow and dashboard
### P2-FE-2 Prosody visuals
See key screens. Done when usability tests pass and the 10-minute guided session works end to end.

## Phase 3

### P3-FE-1 Free-speech and conversation UI (streaming audio over WebSocket, partial results)
### P3-FE-2 Marketing site, pricing page, i18n (zh-Hans, zh-Hant, ja, ko, vi, hi)

## Phase 6

### P6-FE-1 Wrong-feedback reports and beta fixes
A "This feedback was wrong" control on each verdict and on the whole result, with an optional note. Sends attempt id, phone index and model version to the triage queue (P6-QA-1). Ship the top usability findings from the P5-QA-2 beta.
**Done:** reports reach triage with full context; top beta findings shipped and re-tested with 5 learners.
