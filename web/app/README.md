# Clearspeak web app (P1-FE-1, P1-FE-2, P2-FE-1, P2-FE-2)

Vite + React 19 + TypeScript SPA (see `../design/stack-decision.md`). Styling uses `../design/tokens.css`
(imported, not copied) plus CSS modules. The typed API client is generated from `../../openapi/openapi.yaml`.

## Scripts

| Command | What it does |
|---|---|
| `pnpm dev` | Dev server on :5173. `/v1` (REST and the `/v1/ws` WebSocket) is proxied to `VITE_API_URL` (default `http://localhost:8080`). |
| `pnpm dev:mock` | Prism mock on :4010 plus the dev server with `MOCK=1` (no backend needed). |
| `pnpm build` / `pnpm typecheck` / `pnpm lint` | Production build, `tsc -b`, ESLint (incl. jsx-a11y, react-hooks). |
| `pnpm test` | Vitest + Testing Library. |
| `pnpm e2e` | Playwright against the mocks; starts Prism and Vite itself. Uses the installed Google Chrome (`channel: chrome`) with a fake microphone, at desktop size and at 360 px. The config also has `firefox`, `firefox-mobile`, `webkit` and `webkit-mobile` projects (`--project=webkit`); non-Chromium pages get a fake microphone from `e2e/mock/fixtures.ts`. Firefox does not launch on macOS 27 with Playwright's Firefox 159 build ("Could not find profile folder"); WebKit passes all specs on macOS; CI runs only the Chrome projects because Linux WebKit cannot record with the fake microphone. |
| `pnpm e2e:real` | One Playwright test against the real stack: Vite (no mocks) on :5181 proxying to the api-gateway at `VITE_API_URL` (default :8080), which must already be running with scoring, Postgres and S3 (see `docs/runbook-local.md`; allow `http://localhost:5181` in `CORS_ALLOWED_ORIGINS`, `SESSION_COOKIE_SECURE=false`). Chrome's fake mic plays a padded TTS clip from `ml/tts/out` (`E2E_REAL_CONTENT_ID`, default `s-0636f237`); the test logs stop-to-results latency. |
| `pnpm gen:api` | Regenerate `src/api/schema.d.ts` after a contract change. |

## Mock mode (`MOCK=1`)

`mock/vite-mock-plugin.ts` fills the gaps Prism cannot: it sets `cs_session`/`cs_csrf` cookies on
register/login (clears them on logout), enforces the `X-CSRF-Token` double submit, asks Prism for the
`202` multipart response, and serves `/v1/ws`, replaying the examples from `openapi/ws-messages.schema.json`
after each upload. `POST /__mock/scenario {"scenario":"scored"|"scoring_timeout"|"ws_silent"}` switches the
WebSocket behaviour (used by the e2e tests).

Phase 2 (`mock/phase2-mock.ts`, stateful, reset on register/login): sessions (`/v1/sessions*`), placement
(`/v1/placement*`, done after 4 answers), progress (`/v1/progress/*`), `GET /v1/attempts/{id}/prosody|coach`,
and multipart `POST /v1/attempts` for its item bank (unique attempt IDs; `attempt.result`, then
`coach.delta` chunks and `coach.done` on the socket). `POST /__mock/clock {"advance_s": 600}` moves the
mock clock forward (the e2e test uses it to run out a 10-minute session); scenario `coach_off` sends no coach.

## Phase 2 screens

- `/today` (home): placement on first run, then today's 10-minute session (or resume), streak, focus sounds.
- `/placement`: about 3 minutes; attempts use `session_id = placement_id` and are submitted as answers; ends
  with "Your top 3 focus sounds".
- `/session/:id`: `GET next` -> record (attempt with `session_id`) -> results -> next, with the "why this"
  chip, item and time progress, skip and end. An extra "Try again" take is sent without `session_id`.
  `/session/:id/summary` calls the idempotent `POST end`.
- `/progress`: stat tiles, 28-day streak calendar, focus skills and all skills (mastery bar with its
  uncertainty band, trend, status, per-skill history chart with a table view).
- Results (drill and session): coach text streams in under the scores (`CoachText`; GET fallback), and
  `ProsodyPanel` shows stress dots (expected vs detected), sentence stress and the pitch contour (yours solid,
  example dashed; text summary and a per-word table).

## Notes

- Sign-up order: email/password are collected first, then L1, goal/accent and consent; the account is
  created (`POST /v1/auth/register`) on the consent step because register needs L1, consents and age.
  The password is held in memory only.
- Recording: `audio/webm;codecs=opus`, else `audio/mp4` (Safari, uploaded as is), else `audio/ogg`.
- Upload: multipart `POST /v1/attempts` with an `Idempotency-Key`, retried on network/5xx errors.
  The result comes from `attempt.result` on `/v1/ws`; `GET /v1/attempts/{id}` polling starts after 2.5 s
  (or at once if the socket is down), and gives up after 30 s with `scoring_timeout`.
- The learner's recording stays in memory only, for slice playback on the results page.
- "Continue with Google" shows only when `GET /v1/config` reports `oauth.google: true`; it links to
  `/v1/auth/oauth/google/start?return_to=/`. OAuth accounts finish onboarding with `PATCH /v1/me`
  (L1, accent, goals, consents, `age_confirmed`).

## Dev on a different port (CORS and WebSocket origin)

The api-gateway only accepts cookie-authenticated `/v1/ws` upgrades (and CORS requests) from origins
listed in `CORS_ALLOWED_ORIGINS` (comma separated, no trailing slash). If you run Vite on a port that is
not listed, every page load shows failed `/v1/ws` requests (403) and the gateway logs
`WebSocket upgrade rejected: Origin is not in CORS_ALLOWED_ORIGINS` with the rejected origin and the
allowed list. Fix it by adding the origin and restarting the gateway, for example
`CORS_ALLOWED_ORIGINS=http://localhost:5173,http://localhost:5190`. Use `localhost` consistently (the
`Secure` session cookie is not accepted on `127.0.0.1`; see `SESSION_COOKIE_SECURE` in `.env.example`).

## Testing the PWA and offline mode

The service worker (`public/sw.js`, registered by `src/offline/registerSw.ts`) is registered only in
production builds. In dev it is skipped, so "reload while offline" shows Chrome's offline page. Two ways
to test it:

- Dev server with the worker on: `VITE_ENABLE_SW=1 pnpm dev`, open the app, wait for the first load to
  finish (the worker caches the files the page already loaded), then use DevTools > Application >
  Service Workers > Offline, or Network > Offline, and reload.
- Production build: `pnpm build && pnpm preview` (same registration as a deployed site).

To start clean, unregister the worker and clear site data in DevTools > Application > Storage.

## Phase 3 (P3-FE-1, P3-FE-2)

- `/speak`: free-speech prompts (`GET /v1/items?type=prompt`; optional `meta.task`, `meta.image_url`,
  `meta.image_alt`) and conversation scenarios (`GET /v1/scenarios`).
- `/speak/free/:itemId`: 60 s recorder that streams audio over `/v1/ws` as it records (`stream.start`,
  binary frames `u32 BE seq + <= 64 KiB`, `stream.end`; pauses with > 5 s unacknowledged), shows the
  `stream.partial` transcript live, then `free_speech.result`: intelligibility with its range (no number
  when `reliable` is false), transcript with low-confidence words greyed as "not sure" (never an error),
  words to practice, fluency. Falls back to `GET /v1/attempts/{id}/free-speech` after 15 s.
- `/speak/conversation/:id`: chat turns, partner audio played when `conversation.turn` brings `audio_url`
  (replay button per turn), recast words highlighted and labelled, turn budget, end summary.
- `/reports` (weekly reports + this week's goal), `/pricing` (plans, month/year, hosted test-mode
  checkout redirect), `/account/billing` (plan state, usage, portal), `/account/privacy` (export with
  download link, deletion with password and 7-day grace, cancel).
- i18n: `src/i18n/` (ICU MessageFormat via `intl-messageformat`), catalogs in `src/i18n/locales/<tag>.json`
  (`en` source; zh-Hans, zh-Hant, ja, ko, vi, hi machine drafts with `_meta.review_status: machine_draft`).
  Locale: `Me.ui_locale`, else the saved choice, else `navigator.languages`; the switcher saves it with
  `PATCH /v1/me`. Per-locale font stacks and line breaking in `styles/app.css`. `node scripts/review-list.mjs`
  regenerates `content/i18n/REVIEW.md`.
- Mock: `mock/phase3-mock.ts` (stateful; streaming over the WS stub, conversations with a generated WAV
  for partner audio, reports, billing with local `/__mock/checkout` and `/__mock/portal` pages, DSAR).
- e2e: `e2e/mock/phase3.spec.ts` (free speech, 3-turn conversation, pricing -> checkout, privacy,
  every locale) at desktop and 360 px.
