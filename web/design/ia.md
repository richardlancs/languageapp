# Information architecture (P0-UX-1)

Status: draft for Richard's review.

## Principles applied
One task per screen. The learner is always one tap from "record". Results lead with what went well, then show at most two corrections.

## Phase 1 map

```
Welcome ─► Sign up / Log in (email, Google, Apple)
              │
              ▼
Onboarding (first run only, resumable)
  1. Language     L1 (required) + UI language
  2. Goal         interview · exam · work · travel · everyday
  3. Accent       US or UK target (both accepted as correct)
  4. Consent      required: terms_of_service, privacy_policy, audio_processing
                  optional, off by default: audio_storage, model_training, analytics
  5. Mic check    permission → level meter → "say 'hello'" → pass / fix tips
              │
              ▼
Home (Phase 1 = practice list)
  ├─ Practice list   items filtered by skill and type, from GET /v1/items
  │     └─ Drill     prompt · play reference · record · auto-stop
  │          └─ Results   words → phones → top 1–2 corrections → tip → try again / next
  └─ Account        profile (L1, accent, goal) · consents (grant/revoke) · delete my data
```

## Phase 2 additions (low fidelity)

```
Home becomes Today:
  ├─ Start session    engine-driven: GET /v1/session/next, progress bar, "why this exercise" chip
  ├─ Dashboard        focus sounds, mastery per skill over time, streak, intelligibility trend
  └─ Placement        3-minute diagnostic on first run (replaces the plain practice list)
Results gains: stress dots, pitch contour (yours vs. reference), streamed coach text.
```

## Navigation
- Mobile: bottom bar with Today / Practice / Progress (Phase 2) / Account. The drill and results screens hide the bar so the learner can focus.
- Desktop: the same items in a left rail, with content capped at 640 px.
- Back from results returns to the drill with the same item, so "try again" takes one tap.

## Screen-to-API map (Phase 1)
| Screen | Calls |
|---|---|
| Sign up / Log in | `POST /v1/auth/register`, `POST /v1/auth/login` |
| Onboarding, Account | `GET`/`PATCH /v1/me` (l1, target_accent, goals, consents) |
| Practice list | `GET /v1/items?skill=&type=&level=` |
| Drill | `GET /v1/items/{id}`, `POST /v1/attempts`, upload to the presigned URL |
| Results | WebSocket `/v1/ws` `attempt.status` and `attempt.result`; fallback `GET /v1/attempts/{id}` |

## One primary action per screen (P5-UX-9)

Checked by `web/app/e2e/mock/navigation.spec.ts`: no route shows more than one `.btn.primary`. Results must show exactly "Next". On Today, the primary action sits above the fold at 375 × 667.

| Route | The one primary action | Notes |
|---|---|---|
| Welcome | Continue | "I have an account" and offline practice are secondary |
| Sign up, Log in | Continue / Log in | Google sign-in is secondary |
| Onboarding steps | Continue (consent: Agree and continue) | |
| Today | Start session (first run: Take the placement) | |
| Practice | none: the lesson cards are the choice | Cards press like buttons and start loading on touch |
| Drill | Record | The record button is the biggest target on the screen |
| Results | Next | Try again is secondary |
| Session summary | Done for today | |
| Speak | Start (the first scenario) | Other scenarios use secondary buttons, so the suggested one stands out |
| Progress, Reports | none, or Save goal inside the goal form | |
| Pricing, Billing | The highlighted plan | Other plans stay visible but quieter |
| Account, Privacy | none: grouped settings | Destructive actions use dialogs with a dimmed page behind them |
