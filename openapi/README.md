# API contract (P0-ARCH-2)

Owner: backend lead. Frontend and engine owners review every change.

| File | What it is |
|---|---|
| `openapi.yaml` | OpenAPI 3.1 contract for the v1 HTTP API. Errors are RFC 9457 `application/problem+json` with a stable `code` (schema `ErrorCode`). |
| `ws-messages.schema.json` | JSON Schema 2020-12 for messages on `GET /v1/ws`. It references shared shapes (`ScoringResult`, `FeedbackTip`, `ErrorCode`, ...) from `openapi.yaml` instead of copying them. Each message type has `examples`. |
| `redocly.yaml` | Lint rules. |

## Lint

```sh
npx -y @redocly/cli@2 lint --config openapi/redocly.yaml openapi/openapi.yaml
```

Expected: valid, five warnings (`/v1/ws` returns `101`; the three OAuth callback/start operations and `GET /v1/me/dsar/{job_id}/download` return `302`, not `2xx`).

## Mock server

```sh
npx -y @stoplight/prism-cli@5 mock openapi/openapi.yaml -h 127.0.0.1 -p 4010
```

- Base URL: `http://127.0.0.1:4010` (also listed under `servers`).
- Send any `Authorization: Bearer <anything>` header (or a `cs_session` cookie); without one Prism returns the `401` problem.
- Responses come from the named examples. Choose one with `Prefer: example=<name>`, for example
  `curl -H 'Authorization: Bearer x' -H 'Prefer: example=scoring' http://127.0.0.1:4010/v1/attempts/0b7e6f1e-2f43-4d7a-9a51-3f0f6f1d2c10`.
- Force an error status with `Prefer: code=422`.
- Add `-d` for dynamic (schema-generated) data instead of the fixed examples.
- Prism cannot mock the WebSocket. Replay the `examples` in `ws-messages.schema.json` from a local stub instead.

## Changing the contract

1. Edit `openapi.yaml` (and `ws-messages.schema.json` if messages change); keep `clearspeak_domain` serde shapes in step.
2. Lint must pass.
3. Additive changes bump `info.version` minor; breaking changes need a new major and a migration note.

## Open points for review

- `POST /v1/attempts/{attempt_id}/upload-complete` is not in the backend brief; it is needed so the presigned-upload flow can move `created -> uploaded`.
- `FeedbackTip` and `ProsodyScore` are provisional (P1-ENG-1 and P2-ML-1 own them).
- CSRF mechanism (`X-CSRF-Token` double-submit) is a proposal pending P0-SEC-1. The gateway binds the CSRF token to the session (its hash is stored with the session).
- `1.0.0-draft.2`: OAuth start/callback endpoints, `phoneme` filter on `GET /v1/items`, `age_confirmed` in `MePatch`, and `Me.l1` may be `null` for OAuth accounts before onboarding (clients must handle it).
- `AuthSession.token` is returned in the body for native clients; security may prefer a separate native-login flow.
- `1.0.0-draft.3`: `audio/mp4` (Safari, AAC-LC) accepted for attempts; `Item.phones_uk`, `Item.words` (phones per word, per accent) and `Item.meta` (`target_phonemes`, `contrast`, `uk_needs_review`); public `GET /v1/config` with OAuth feature flags. Per-phone timings for reference audio are out of scope for Phase 1.
- `1.0.0-draft.4` (Schemathesis findings): `ItemMeta.contrast.b` may be `null` (single-phone contrasts); `415` documented on register/login; `cursor` is base64url (`^[A-Za-z0-9_-]+$`, empty rejected); `AudioDescriptor.size_bytes` above 2 MiB is `422 validation_failed`; `MePatch.goals: null` is rejected (the field is not nullable).
- `1.1.0-draft.1` (Phase 2): sessions, placement, real progress (`streak`, `activity`, skill history; `is_stub` always false), `GET /v1/attempts/{id}/prosody` and `/coach`, final `ProsodyScore`/`StressScore`, WS `coach.done`. Streak days use the `tz` query parameter until profiles store a time zone. `ItemMeta` gains sentence-stress/connected-speech fields in draft.2. Backend must catch up before the Schemathesis job passes again.
- `1.1.0-draft.2` (Phase 2, additive): `ItemMeta.review_status`, `sentence_stress`, `nuclear_stress`, `lexical_stress`, `connected_speech`, `choices`, `answer_index` (present only when the bank item has them); `ItemMeta.contrast.a`/`b` may be a `StressPattern` (`10`, `01`) with `position: stress`; `415` documented on `POST /v1/sessions` and `POST /v1/placement/{id}/answers`.
- `1.2.0-draft.1` (Phase 3, additive; see `docs/phase3-plan.md` item 13): free-speech result and intelligibility trend, scenarios and conversations (partner audio as WAV), weekly reports and goals, plans/entitlements/checkout/portal and the Stripe webhook (test mode only), DSAR (`/v1/me/dsar`), `402 PaymentRequired`, error codes `quota_exceeded`, `plan_required`, `asr_unavailable`, `tts_unavailable`, `reauth_required`. `Me.ui_locale`, `time_zone`, `notifications`, `plan_id` and `PublicConfig.locales`/`billing` are optional in draft.1 so Phase 2 contract tests pass, and become required in 1.2.0. WS adds `stream.*` (binary audio frames), `free_speech.result`, `conversation.turn`, `conversation.status`; `audio.chunk` is withdrawn.
- `1.2.0-draft.2` (Phase 3 backend, additive): `POST /v1/attempts` can answer `402` (daily attempts on the free plan; prompt items count free-speech seconds), `GET /v1/ws` can answer `429` (per-user connection cap), and `POST /v1/me/dsar` needs re-authentication for `export` as well as `delete` (F-08); `400` documented on the Phase 3 operations with path parameters.
