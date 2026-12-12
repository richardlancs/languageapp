# 00 · Repository and UX audit (baseline)

Date: 2026-12-10. Branch: `claude/project-thread-38fvu4`, from `main` at `ae97896`.
Method: read the repo, ran the web app with its mocks (`pnpm dev:mock`: Prism + `mock/vite-mock-plugin.ts`), drove every route with Playwright (Chromium, fake microphone) at 1440×900 and 390×844, and ran the existing checks. Baseline screenshots: `docs/redesign/screens/before/` (contact sheets) and the full set in the capture script output.

## 1. What ClearSpeak is

An AI **pronunciation coach** for adult English learners whose first language is Asian (Mandarin, Cantonese, Japanese, Korean, Vietnamese, Hindi). The learner says a word or sentence, the Rust backend scores each sound (clear / close / different, "you said /s/, target /θ/"), explains it for their first language, streams a coach note and shows stress and pitch. An adaptive engine schedules what to practice next. It is **not** a dictation tool or a public-speaking coach; competitors are ELSA Speak, BoldVoice, Speechling, Praktika, Duolingo speaking (see `02-competitor-research.md`).

Primary users (from `docs/00-vision-and-strategy.md`): professionals and students aged 18 to 40 preparing for interviews, presentations, IELTS/TOEFL speaking or work abroad.

## 2. Architecture (frontend)

| Area | Facts |
|---|---|
| Web app | `web/app`: Vite 8, React 19, TypeScript, react-router 8, CSS modules, `openapi-fetch` client generated from `openapi/openapi.yaml`, `intl-messageformat` with 7 UI locales. No UI library. |
| Marketing site | `web/site`: static HTML/CSS build, no dependencies, 7 locales, live pricing. Separate from the app's own `/welcome` landing. |
| Design system | `web/design/tokens.json` → `tokens.css` ("Clear signal": cool white, Ultramarine, Jade, lime record button), Be Vietnam Pro 400/600, light + dark themes, contrast checker script. Unit tests enforce motion tokens, no emoji, contrast. |
| Auth | Cookie session + CSRF double submit; email/password, Google and Apple OAuth when `/v1/config` enables them. Guards: `GuestOnly`, `RequireAuth`, `RequireReady` (onboarded). |
| Realtime | `/v1/ws` WebSocket for `attempt.result`, coach deltas, conversation streaming; polling fallback after 2.5 s, timeout 30 s. |
| Recording | `MediaRecorder` (webm/opus, mp4 on Safari), pre-roll fix for clipped first words, auto-stop on silence, 30 s cap, take kept in memory for slice playback. |
| Offline | Service worker (production only), IndexedDB drill packs, offline attempt queue with batch upload. |
| State | React context (`AuthContext`, `OnboardingContext`), local component state, small stores in `attempts/`. |
| Tests | 362 Vitest tests (51 files) pass; ESLint (jsx-a11y, react-hooks) clean; `tsc -b` clean; Playwright mock e2e suite incl. axe (`e2e/mock/a11y.spec.ts`). |
| Build | **One 648 kB JS chunk (197 kB gzip)**: no route-level code splitting at all. Locale catalogs are split. |

## 3. Feature inventory (all genuinely implemented against the API contract)

| Route | Feature | Notes |
|---|---|---|
| `/welcome` | Landing: hero with a photographed phone mock-up, "a tip for each sound", how it works, sample word, FAQ | In the SPA, guest only |
| `/signup`, `/login` | Email/password (+Google/Apple when configured) | Signup collects email/password first; the account is created at the consent step |
| `/onboarding/language, goal, consent, mic` | L1, goal + accent, consents + age, mic check with level meter and speech detection | Resumable |
| `/today` | Home: streak, stats, continue course, lessons for you, words to practice, placement prompt, links to today's session / practice anything / progress | Placement prompt on first run |
| `/placement` | 3-minute diagnostic → top 3 focus sounds | |
| `/session/:id`, `/summary` | 10-minute adaptive session, "why this" chip, skip, end, summary | |
| `/courses`, `/courses/:id`, lessons | Course list, recommended course, lesson progress, lesson complete | |
| `/practice`, `/practice/:id`, `/result/:attemptId` | Item list with type filter; drill (record, listen, slow, show sounds); results (score ring, coach, per-sound verdicts, playback of example/yours/slow, prosody details, strictness) | |
| `/speak`, `/speak/free/:id`, `/speak/conversation/:id` | Free speech answers (transcript, intelligibility) and AI role-play conversations with TTS | |
| `/progress` | Weekly minutes, average score, streak + 28-day calendar, focus sounds, all skills (mastery bar with uncertainty band, trend, history chart with table view) | |
| `/reports` | Weekly reports + weekly goal | |
| `/account`, `/account/billing`, `/account/privacy` | Profile, UI language, theme, feedback strictness, reminders (Web Push), consents, plan and quotas, data export (DSAR), delete account with 7-day grace | |
| `/pricing` | Plans with region pricing (test mode) | |
| `/offline`, `/offline/:itemId` | Saved drill packs, offline recording queue | |

Nothing found that is faked in production paths. Mock data lives only under `web/app/mock`.

## 4. UX inventory (problems found)

Severity: **H** blocks or slows the core task, **M** friction or confusion, **L** polish. Heuristic numbers refer to Nielsen's ten heuristics.

### Information architecture and navigation
1. **H · Four front doors to the same activity.** Today, Courses, Practice and Speak all start practice, with different vocabularies (session, lesson, drill, answer). A first-time learner has to understand the model before they can choose. (H2 match with the real world, H8 minimalism)
2. **H · The engine's best suggestion is buried on Today.** `ia.md` says Today's primary action is "Start session", but on screen the session is a small text link at the bottom right ("Start today's session (10 min)"), below a course card with its own primary button and **five "Start lesson 1" buttons**. 7 start-like buttons on one screen. (H8) *Correction (later pass): only one of the seven is styled as a primary button (the course card's "Continue"); the five "Start lesson 1" buttons are secondary. The issue stands as competing start actions, not as several primaries.*
3. **M · Placement is asked for in three places** (Today callout, Progress empty state, `/placement` landing) yet never explained as the thing that makes "focus sounds" work.
4. **M · Desktop layout wastes the canvas.** Content is capped at 640 px and centred in the area right of the 200 px rail; at 1440 px about 55% of the width is empty, and the account link sits in the opposite corner from the navigation. No search, no keyboard shortcuts beyond Space-to-record, no command palette.
5. **M · The 404 page renders inside the full app shell** for signed-out visitors too (rail and bottom bar with links that redirect to `/welcome`).
6. **L · Reports and Progress overlap** (minutes, streak, focus sounds, intelligibility change appear in both) and Reports is reachable only from Account.

### Today, progress and reports
7. **M · Vanity metrics lead.** Four stat tiles (streak, lessons done, minutes, recordings) are the first thing on Today; none tells the learner what to do. "Average score 71" on Progress mixes items of different difficulty.
8. **M · First-run Today says "Welcome back. Pick up where you left off."** to someone who just signed up.
9. **M · 28-day calendar is mostly empty boxes** in the first weeks; it reads as failure, the opposite of the brand's "coach, not a test".
10. **L · Reports shows the weekly goal card twice** (top and bottom).

### Drill, recording and results (the core loop)
11. **M · Results lead with a 0-100 ring** ("62 / 100") next to "Nice! Most sounds were clear". The score is real backend data, but it competes with the per-sound verdicts that actually tell the learner what to do. Competitor research shows numeric scores without explanation are the most common trust complaint.
12. **M · Four playback buttons wrap onto two lines** (Example, Your recording, Example slow, Yours slow) and sit below the sound tiles, so comparing A/B takes scanning and two rows of targets.
13. **M · Listen and Slow are shown even when there is no example recording** ("No example recording for this one yet").
14. **L · Detail disclosure ("Details: more tips, stress and pitch") is a text link at the very bottom**, after the actions.
15. **L · The record button is a lime disc with a centred dot and the word "Record"**; there is no visible shortcut hint beyond small helper text, and the recording timer appears under it with a thin line as the only level indicator.

### Onboarding and account
16. **M · Consent step is long** (3 required + 3 optional + age) and required items look like controls. It is legally careful and correct; it needs better grouping, not removal.
17. **M · Account is one 2,500 px column** mixing profile, UI language, theme, feedback strictness, reminders, consents, plan and privacy. Required consents render as switches in an "on" state that cannot be changed.
18. **L · Pricing shows "Free" twice** (plan name and price) and uses radio cards for the billing period.
19. **L · Delete account form is always open** on the privacy page (guarded by password + checkbox, so safe, but visually heavy).

### Visual language
20. **M · Generic SaaS look.** White cards with soft shadows on a pale grey page, pill buttons, one blue. Competent and accessible, but not distinctive; the landing uses a stock-style photo of a phone on a desk.
21. **L · Focus ring flashes on the page heading after every route change** for mouse users (RouteA11y focuses the `h1`, which then shows `:focus` outline on load in screenshots).

### Responsive
22. **L · Practice filter chips wrap to two lines at 390 px.**
23. No horizontal overflow found on any route at 390 or 1440 (checked programmatically).

### Performance (lab, see §5)
24. **M · No code splitting:** every route, including the landing page, downloads the whole app (192 kB JS over the wire, 648 kB parsed).

### Accessibility
25. Strong base: skip link, route announcements, labelled controls, meter roles, table alternatives for charts, reduced-motion handling, 44 px targets, contrast checks in CI. Issues: the visible heading focus ring (21), and the results ring's number is the accessible name lead rather than the verdict.

## 5. Baseline performance (lab)

Production build (`vite build`) served by `vite preview` on the mocks, headless Chromium, CPU throttled 4×, 1.6 Mbps / 150 ms RTT. Single runs, so treat as indicative; **no field data exists** (nothing is deployed).

| Route | Viewport | FCP | LCP | CLS | JS transferred | Total transferred |
|---|---|---|---|---|---|---|
| /welcome | desktop | 1816 ms | 2528 ms | 0 | 192 kB | 368 kB |
| /welcome | mobile | 1628 ms | 2044 ms | 0.001 | 192 kB | 328 kB |
| /login | desktop | 1568 ms | 1568 ms | 0 | 192 kB | 255 kB |
| /login | mobile | 1536 ms | 1868 ms | 0 | 192 kB | 255 kB |

INP was not measured in the lab (it needs real interactions); interaction latency checks are in the validation report.

## 6. Core task step counts (baseline)

| Task | Steps today (clicks/keys from landing on Today) |
|---|---|
| Start the engine's recommended practice | 1 click, but the target is a small link at the bottom of the second column (found last when scanning) |
| Practice one specific sound you know (e.g. TH) | Practice → filter → item → Record = 3 clicks + record; no search |
| Re-listen to your take vs the example | On results: 2 clicks, buttons in a wrapped row |
| Find last week's report | Account → scroll → Reports link = 2 clicks + scroll |
| Change feedback strictness | Account → scroll ~900 px |

## 7. Constraints carried into the redesign

- Keep every route, guard, API call, consent and recording behaviour. No backend or contract changes.
- Keep i18n: every user-facing string goes through `t()` with keys in all 7 locale files (CI checks locales).
- Keep the accessibility tests and the existing e2e specs green, updating selectors only where the UI intentionally changed.
- The 3D landing must not add weight to the app routes: lazy-load it on `/welcome` only.
