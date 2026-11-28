# Section brief: Backend (Rust)

**Owner:** backend lead / backend agents
**Read first:** `docs/02-system-architecture.md` (contracts, layout, ownership)

## Mission

Run the platform: accounts, content delivery, attempt lifecycle, events, billing. Be the only thing the web client talks to. Be fast, boring and safe.

## Stack

`axum` + `tokio` + `tower`, `sqlx` (Postgres), `redis` crate, `async-nats`, `tonic` for gRPC to scoring, `aws-sdk-s3` (or `object_store`) for audio, `tracing` + OpenTelemetry, `utoipa` or spec-first codegen for OpenAPI, `argon2` for passwords, `jsonwebtoken` or opaque session tokens in Redis.

Spec-first: `openapi/openapi.yaml` is the source of truth. Handlers are checked against it in CI (contract tests in P1-QA-1).

## Coding standards

- `#![forbid(unsafe_code)]` in all backend crates.
- `clippy -D warnings`, `cargo fmt`, `cargo deny` (licences + advisories) in CI.
- Errors: `thiserror` in libraries, one `ApiError` type mapping to RFC 9457 problem+json.
- All queries through `sqlx::query!` macros (compile-time checked).
- No business logic in handlers; handlers call services in `core` / `engine`.

---

## Phase 0

### P0-ARCH-1 Workspace skeleton
Create the workspace and stub crates listed in the architecture doc. Each crate has a `lib.rs` with a doc comment saying what it owns. Add `domain` types: `Phoneme`, `SkillId`, `Item`, `Attempt`, `ScoringResult`, `MasteryState`, with `serde` derives.
**Done:** `cargo build --workspace` and `cargo test --workspace` pass; docs build.

### P0-ARCH-2 API contract v1
Write `openapi/openapi.yaml` covering:
- `POST /v1/auth/register|login|logout`, `GET/PATCH /v1/me` (incl. `l1`, `target_accent`, `goals`, `consents`)
- `GET /v1/items?skill=&type=&level=`, `GET /v1/items/{id}` (with reference audio URLs)
- `POST /v1/attempts` (returns `attempt_id` + presigned upload URL, or accepts multipart), `GET /v1/attempts/{id}`
- `GET /v1/progress/summary`, `GET /v1/progress/skills` (stubs until Phase 2)
- WebSocket `/v1/ws`: messages `attempt.status`, `attempt.result`, `coach.delta` (Phase 2), `audio.chunk` (Phase 3)
Generate a mock server (for example Prism) so frontend can build in parallel.
**Done:** reviewed by frontend and engine owners; mock runs locally.

### P0-BE-1 Database schema v1
Tables: `users`, `user_profiles` (l1, target_accent, level), `consents` (type, version, granted_at, revoked_at), `items` (type, text, phonemes, skills[], level, l1_tags[]), `item_audio`, `attempts` (user, item, status, audio_key, model_version, created_at), `attempt_results` (jsonb ScoringResult + extracted overall score), `phone_results` (normalised rows for analytics: attempt, skill, expected, recognized, score, error), `sessions`.
Indexes on `(user_id, created_at)` for attempts and `(user_id, skill_id)` for phone_results.
**Done:** migrations apply on a clean DB; ER diagram in `docs/`.

---

## Phase 1

### P1-BE-1 Auth and profile
Email/password (argon2id) plus Google and Apple OAuth (Apple matters for mobile later). Sessions as opaque tokens in Redis with rotation; secure, httpOnly cookies for web. Profile captures L1 (required), target accent (US/UK), goal, and consent flags.
**Done:** endpoints match spec; brute-force rate limiting; tests for token expiry and revocation.

### P1-BE-2 Audio ingest
Accept WebM/Opus (browser default) and WAV up to 30 s (Phase 1). Decode (`symphonia`/opus), downmix to mono, resample to 16 kHz (`rubato`), loudness-normalise, compute SNR and clipping, trim silence with a simple VAD. Store original + normalised in object storage under `audio/{user_id}/{attempt_id}/`. Reject with explicit error codes: `audio_too_short`, `audio_silent`, `audio_clipped`, `audio_too_long`.
**Done:** fuzz test on the decoder path; p95 processing < 30 ms for 4 s clip.

### P1-BE-3 Attempt orchestration
State machine: `created → uploaded → scoring → scored | failed`. On upload, call scoring service over gRPC with a deadline; persist `ScoringResult`; run feedback composer (from `engine` crate); push `attempt.result` on the user's WebSocket; publish `attempt.scored` to NATS. Idempotent on retries (attempt_id as key).
**Done:** state transitions unit-tested; chaos test with scoring timeouts returns a friendly retry message.

---

## Phase 2

### P2-BE-1 Engine endpoints
`GET /v1/session/next` (engine picks next item), `POST /v1/session/start|end`, `GET /v1/progress/skills` (mastery per skill with trend), `GET /v1/placement/next` for the diagnostic. Bump spec to v1.1.
**Done:** load test 500 RPS on `session/next` with p95 < 50 ms.

### P2-BE-2 Event pipeline
JetStream streams for `attempt.scored`, `mastery.updated`, `session.completed`. Engine consumer updates mastery idempotently (dedupe on attempt_id). Sink to ClickHouse for analytics and model training exports (consent-filtered).
**Done:** replaying a stream twice yields identical mastery state.

---

## Phase 3

### P3-BE-1 Billing
Stripe Checkout + webhooks; `plans`, `subscriptions`, `entitlements`. Middleware enforces daily attempt limits for free tier. Regional pricing table.
**Done:** test-mode flow covers purchase, upgrade, cancel, failed payment.

### P3-BE-2 Streaming audio
WebSocket binary frames of Opus chunks; server buffers, runs VAD, forwards segments to scoring for partial results, final result on end-of-speech. Backpressure and max-duration limits.
**Done:** 60 s answer streams with partial feedback under 1 s behind speech.

## Phase 5

### P5-BE-1 Real push senders
Replace the APNs and FCM fakes behind the Phase 4 push ports: APNs with token-based auth (`.p8` key, team id, key id), FCM HTTP v1 with a service account. Retries with backoff, per-device rate limit (the once-a-day rule stays), and removal of tokens the providers report as invalid. Keep the fakes for tests.
**Done:** a real reminder arrives on a real iPhone and Android phone; an invalid token is removed on the next send.
**Needs Richard:** APNs key and FCM service account, entered into the secret manager in person.

### P5-BE-2 Live credentials cutover
Stripe live mode: products and regional prices, tax settings, a live webhook endpoint with its own secret. Google sign-in production OAuth client; Apple web sign-in with the real Services ID. A startup check that fails fast when keys are mixed (for example a live Stripe key with a test webhook secret, or a test key in production). The app never logs key values.
**Done:** staging runs on test keys, production on live keys; a mixed configuration fails at startup with a clear error; a real card purchase and refund in production work (run by Richard).
**Needs Richard:** Stripe activation (business and bank details), Google OAuth client and consent-screen verification, live secrets entered in person.

Store billing (StoreKit and Play Billing mapped to the same entitlements) is P5-MOB-4 in `sections/mobile-future.md`; this team owns its server half.

---

## Phase 6

### P6-BE-1 Pricing and paywall experiments
Experiment assignment through the existing feature flags, prices per region and per arm across Stripe and both stores, and readouts on conversion, refunds and 30-day retention. Pre-register the metric and the stopping rule.
**Done:** two experiments read out.
**Needs Richard:** approve prices and the design before launch of each arm.


## Interfaces you depend on

- Scoring service gRPC (`proto/scoring.proto`), owned with ML.
- `engine` crate functions: `compose_feedback`, `next_item`, `update_mastery`.
- Content bank loader format (`content/`), owned by content lead.
