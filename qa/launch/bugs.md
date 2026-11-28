# Bug list, P3-QA-1 pass on `phase3/qa` (cut from `phase3/integration`)

Found by automated suites, axe, a keyboard walkthrough and small probes; no native-speaker or real-stack exploratory session has run yet, so this list is a floor. No P0 or P1 found in what was exercised.

| ID | Sev | Where | Summary | Evidence |
|---|---|---|---|---|
| BUG-A11Y-1 | P2 (axe: serious) | `web/app/src/results/ResultsView.tsx:190-193` | Phone chips: visible text is the phoneme but `aria-label` (`results.chipAria`) does not include it, so the accessible name does not contain the visible label (WCAG 2.5.3, Level A). Affects drill result, session result. Voice-control users cannot say what they see. | `qa/a11y/report.md`, rule `label-content-name-mismatch`, desktop and 360 px |
| BUG-A11Y-5 | P2 (axe: serious) | `web/app/src/speak/ConversationPage.tsx:233-238` | Turn play button `aria-label="Play turn N"` while visible text becomes "Playing…" (not in the name). Fix: start the label with the visible text, or drop `aria-label` and use `aria-describedby` for the turn number. | same report, conversation summary state |
| BUG-A11Y-2 | P2 | onboarding steps (`web/app/src/onboarding/*`, `App.tsx` `OnboardingGate`) | After Continue, focus falls to `<body>`; keyboard and screen-reader users restart from "Skip to content" on every step. Move focus to the step `<h1>`. | `qa/a11y/keyboard.spec.ts` (`focus-after-step-nav` = BODY) |
| BUG-A11Y-3 | P2 | `web/app/src/App.tsx` `Shell` (`<Outlet />`, line ~61) | No focus move or live announcement on client-side route change (Today -> Progress leaves focus on the nav link; SPA route changes are silent to screen readers). Results screen already does this correctly (`ResultsView.tsx:80-83`). | keyboard.spec.ts (`focus-after-route-change`) |
| BUG-A11Y-4 | P2 | `web/app/index.html:10` | `document.title` is "Clearspeak" on every route (WCAG 2.4.2). Set per route and locale. | `qa/a11y/probe.spec.ts` output |
| NOTE-A11Y-6 | P3 | `/today` first run | One axe `color-contrast` hit (2.52:1, #1c2230 on #0b6b6b, desktop) in one of four runs; not reproduced. Probably the `.btn` background transition (`web/app/src/styles/app.css:270`) caught mid-way. Re-check under `prefers-reduced-motion`. | first `a11y` run |
| GAP-1 | P2 (test debt) | `qa/contract` | 15 of 50 operations only saw 404 in Schemathesis (missing test data), 5 not selected; dormant coverage for newer Phase 3 endpoints. | `qa/contract/run.sh` summary |
| GAP-2 | P2 (test debt) | cross-browser | Firefox, Safari, Edge, iOS Safari, Android Chrome untested; WebKit/Firefox MediaRecorder and AudioWorklet paths are the likeliest P1 sources. | `qa/browsers/matrix.md` |

Passing checks worth noting (no bug): `<html lang>` follows all seven locales; no horizontal scroll at 360 px on any scanned state; every Tab stop has a visible focus indicator; no focus traps; sign-up through Today completes by keyboard.
