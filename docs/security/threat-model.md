# Threat model (STRIDE)

**Component:** P3-SEC-1 · **Status:** draft for review, 2026-11-28 · **Scope:** the Phase 1 to 3 system in `docs/02-system-architecture.md` plus the Phase 3 additions in `docs/phase3-plan.md` (streaming WS, free speech, conversation partner, billing, DSAR).
**Related:** [review-p3.md](review-p3.md) (findings) · [pentest-scope.md](pentest-scope.md) · [data-classification.md](data-classification.md)

## 1. Assets

| Asset | Why it matters |
|---|---|
| Learner recordings and conversation audio (voice is biometric in some regions) | Most sensitive data we hold; see data-classification |
| Account data (email, password hash, OAuth subject, country, age attestation) | Account takeover, privacy |
| Learning data (scores, phone results, transcripts of free speech, partner conversation text) | Personal data; transcripts can contain anything the learner says |
| Consent records | Legal evidence |
| Session and CSRF tokens (hashed in DB), scoring shared secret, Stripe keys and webhook secret, DSAR hash salt | Credentials |
| Billing state (plan, entitlements, usage counters) | Revenue integrity |
| Availability of scoring, ASR, TTS and LLM (CPU-bound, local) | Cost and DoS target |
| Model weights and the training corpus | IP; training data must respect consent |

## 2. Architecture and trust boundaries

```
 Browser (web app, cookies cs_session/cs_csrf)           [B1: Internet]
    | HTTPS REST, WSS /v1/ws (JSON + binary audio frames)
    v
 api-gateway (axum) --- gRPC (shared secret) ---> scoring / ASR / TTS / LLM   [B2: service network]
    |        |  \
    |        |   +--> Stripe (checkout, portal)  <--- webhooks (HMAC)         [B3: third party]
    |        +------> NATS (events)            [B2]
    +---------------> Postgres, SeaweedFS/S3 (audio, DSAR archives)           [B4: data stores]
 Workers: retention sweeper, DSAR worker, report scheduler, training export    [B2]
 Offline: ml/ (Python) reads only the training-corpus bucket                   [B5: ML zone]
```

Boundaries: B1 untrusted client to gateway; B2 gateway to internal services; B3 third parties; B4 data stores; B5 ML zone (no credentials for production audio or DB).

## 3. STRIDE by component

Legend: **M** = mitigation in place (code or design), **G** = gap tracked as a finding in [review-p3.md](review-p3.md).

### 3.1 Gateway REST and auth (B1)

| | Threat | Mitigation / gap |
|---|---|---|
| S | Credential stuffing, session theft, forged OAuth login | M argon2id, per-IP and per-account login limits, constant-time dummy hash, opaque 256-bit tokens stored as SHA-256, OIDC code + PKCE + state + nonce. G F-09 (limits are per process and key on peer IP) |
| T | CSRF on cookie auth; request tampering | M double-submit CSRF bound to the session hash, SameSite=Lax, Bearer path exempt only because it is not ambient. |
| R | Learner denies an action | M append-only consent table; request IDs in logs; no audit log of staff access yet (no staff tooling exists). |
| I | IDOR on attempts, sessions, conversations, reports, DSAR jobs; user enumeration | M every read goes through `get_owned` or `user_id = $caller` (DSAR service filters by owner and returns `NotFound`, not `Forbidden`). G F-10 (register answers `email_taken`) |
| D | Request floods, large bodies | M body limit 2 MiB, rate limits on auth and attempts. G F-09, F-03 (WS) |
| E | Privilege escalation | M no roles exist; single principal type. Admin or support tooling is out of scope until built. |

### 3.2 WebSocket and streaming (planned in P3-BE-2)

| | Threat | Mitigation / gap |
|---|---|---|
| S | Cross-site WebSocket hijacking | M Origin allow-list on cookie-authenticated upgrades; session rechecked every minute. |
| T | Out-of-order or replayed audio frames, forged `seq` | Design: `u32` seq must be monotonic; gaps and duplicates close the stream. G F-04 (verify when implemented) |
| R | Disputed usage | Usage counted server-side from accepted audio seconds, not client claims. |
| I | One user receiving another's partials | M hub keyed by authenticated user id; stream ids scoped to the connection. |
| D | Slowloris sockets, unbounded connections per user, oversize frames, decoder bombs (Opus/AAC), 90 s streams multiplied by many users | Design: one stream per connection, 90 s hard limit, frame cap 64 KiB. G F-03 (no per-user connection cap or inbound rate limit today), F-04 (frame size 64 KiB + 4 byte header exceeds the current 64 KiB `max_message_size`), quota check before `stream.start` |
| E | Using another user's `attempt_id` or `conversation_id` in `stream.start` | Must re-check ownership at `stream.start`. G F-04 |

### 3.3 Upload and audio handling

| | Threat | Mitigation / gap |
|---|---|---|
| T | Malformed or hostile media aimed at the decoder | M MIME allow-list, 2 MiB cap, duration limits, pure-Rust decoding, no shell-out. Residual: decoder fuzzing not done (pen-test scope). |
| I | Audio exfiltration through presigned URLs | M URLs are short-lived, keys random per attempt, bucket private; DSAR archives are served only through 5-minute presigned redirects after an owner check. |
| D | Presigned PUT cannot cap size; orphan uploads | M size checked with `HEAD` before download; sweeper removes expired. G F-11 (orphan window) |
| R/E | Training on audio without consent | M `training-data-filter.md` predicate reads live consent; DSAR delete calls the corpus purger. |

### 3.4 Billing and webhooks (B3)

| | Threat | Mitigation / gap |
|---|---|---|
| S | Webhook spoofing | M `Stripe-Signature` HMAC-SHA256 over `t.payload`, constant-time compare, 300 s tolerance, test keys only (`ensure_test_key`). |
| T | Replay, reordering | M `billing_events(provider_event_id)` primary key, `last_event_at` ordering. |
| I | PII to Stripe | M only `client_reference_id = user_id` is sent. G F-07 (customer record at Stripe is not erased by DSAR until the gateway wires a `ProviderEraser`) |
| D | Oversize or slow webhook bodies | G F-06 (give the route its own small body limit and no auth extractor) |
| E | Entitlement bypass via client-supplied plan | M plan derives from `subscriptions`, checked server-side before attempts, streams and turns. |

### 3.5 LLM prompt injection (partner, coach, reports)

| | Threat | Mitigation / gap |
|---|---|---|
| T | A learner's speech (via ASR text) or a crafted transcript instructs the model | M model has no tools, no network, no secrets, no other users' data; only scenario text, this conversation's turns, L1 and level are sent. Output is validated (`check_reply`: length, one recast, recast words must come from the turn, JSON schema) and falls back to a scripted line. Reports must not contain numbers absent from the analytics (`check_numbers`). |
| I | Leakage of system prompt or other learners' text | M no cross-user context exists in a request. Residual low. |
| D | Cost amplification | M local model (no per-token cost); turn limits per conversation; entitlements. |
| E | Output rendered as HTML | Frontend must render partner and coach text as text. G F-12 (verify in the web branch) |

### 3.6 Data stores (B4) and workers

| | Threat | Mitigation / gap |
|---|---|---|
| I | DB or bucket leak | M password and token hashes only; consents hold no IP; audio keys random; encryption at rest is a deployment duty (not done locally). Export excludes hashes. |
| T | SQL injection | M all queries bound; only compile-time table names are interpolated (DSAR crate, `EXPORT_TABLES` constants). |
| R | Erasure not provable | M `dsar_jobs` keeps a salted hash, a verification report and pseudonymised consent evidence after erasure. |
| D | Worker crash mid-delete | M every DSAR step is idempotent, retried with backoff, `SKIP LOCKED` claims. |
| E | Gateway DB role can do everything | G F-13 (single DB role; split roles for workers and read-only reporting in production). |

### 3.7 Scoring gRPC and internal services (B2)

| | Threat | Mitigation / gap |
|---|---|---|
| S | Unauthenticated callers reach scoring and read arbitrary audio keys for scoring | M optional shared secret, constant-time compare. G F-02 (secret optional, no TLS; fail closed outside loopback) |
| D | Expensive ASR/scoring calls from a compromised gateway | Concurrency limits per service (ops). |

### 3.8 Supply chain and build

`cargo deny` and `cargo audit` in CI, lockfile committed, no `unsafe` in our code (workspace `forbid`). Prism and its transitive deps are dev tools only (F-14). Model files and the Whisper download are verified by hash by a person.

## 4. Top risks, ranked

1. Account takeover leading to access to a learner's audio (mitigated by strong hashing, limits, CSRF, session revocation; add re-authentication for export and delete, F-08).
2. Streaming endpoint abuse (resource exhaustion) once P3-BE-2 lands (F-03, F-04).
3. Incomplete erasure at a processor (Stripe) or in a derived store (F-07, corpus purger wiring).
4. Misconfiguration in production: scoring secret unset, cookies not Secure, proxy IPs trusted wrongly (F-02, F-09).
5. Legal exposure from voice data in China, Korea, Vietnam and Illinois-like regimes ([regional-compliance.md](regional-compliance.md)).
