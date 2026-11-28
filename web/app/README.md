# Clearspeak web app (P1-FE-1, P1-FE-2)

Vite + React 19 + TypeScript SPA (see `../design/stack-decision.md`). Styling uses `../design/tokens.css`
(imported, not copied) plus CSS modules. The typed API client is generated from `../../openapi/openapi.yaml`.

## Scripts

| Command | What it does |
|---|---|
| `pnpm dev` | Dev server on :5173. `/v1` (REST and the `/v1/ws` WebSocket) is proxied to `VITE_API_URL` (default `http://localhost:8080`). |
| `pnpm dev:mock` | Prism mock on :4010 plus the dev server with `MOCK=1` (no backend needed). |
| `pnpm build` / `pnpm typecheck` / `pnpm lint` | Production build, `tsc -b`, ESLint (incl. jsx-a11y, react-hooks). |
| `pnpm test` | Vitest + Testing Library. |
| `pnpm e2e` | Playwright against the mocks; starts Prism and Vite itself. Uses the installed Google Chrome (`channel: chrome`) with a fake microphone, at desktop size and at 360 px. `PW_ALL_BROWSERS=1` adds Firefox and WebKit if their Playwright builds are installed. |
| `pnpm gen:api` | Regenerate `src/api/schema.d.ts` after a contract change. |

## Mock mode (`MOCK=1`)

`mock/vite-mock-plugin.ts` fills the gaps Prism cannot: it sets `cs_session`/`cs_csrf` cookies on
register/login (clears them on logout), enforces the `X-CSRF-Token` double submit, asks Prism for the
`202` multipart response, and serves `/v1/ws`, replaying the examples from `openapi/ws-messages.schema.json`
after each upload. `POST /__mock/scenario {"scenario":"scored"|"scoring_timeout"|"ws_silent"}` switches the
WebSocket behaviour (used by the e2e tests).

## Notes

- Sign-up order: email/password are collected first, then L1, goal/accent and consent; the account is
  created (`POST /v1/auth/register`) on the consent step because register needs L1, consents and age.
  The password is held in memory only.
- Recording: `audio/webm;codecs=opus`, else `audio/mp4` (Safari), else `audio/ogg`. Formats the API
  does not accept (mp4) are converted in the browser to 16 kHz mono WAV before upload.
- Upload: multipart `POST /v1/attempts` with an `Idempotency-Key`, retried on network/5xx errors.
  The result comes from `attempt.result` on `/v1/ws`; `GET /v1/attempts/{id}` polling starts after 2.5 s
  (or at once if the socket is down), and gives up after 30 s with `scoring_timeout`.
- The learner's recording stays in memory only, for slice playback on the results page.
- "Continue with Google" shows only when `VITE_OAUTH_GOOGLE_ENABLED=true`.
