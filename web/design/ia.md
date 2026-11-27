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
