# System architecture

## Overview

```
 Browser (web app, TypeScript)
   │  HTTPS (REST, OpenAPI v1)      WSS (attempt results, streaming audio)
   ▼
 ┌──────────────────────────────────────────────────────────────────┐
 │ api-gateway  (Rust, axum)                                         │
 │  auth · rate limits · request validation · WebSocket hub          │
 └───────┬──────────────────────┬──────────────────────┬────────────┘
         │                      │                      │
         ▼                      ▼                      ▼
 ┌───────────────┐     ┌─────────────────┐     ┌──────────────────┐
 │ core service  │     │ learning-engine │     │ scoring service  │
 │ users, items, │◄───►│ learner model,  │     │ (Rust + ONNX     │
 │ attempts,     │     │ scheduler,      │     │  Runtime, GPU/CPU)│
 │ billing       │     │ selector, coach │     │ G2P, alignment,  │
 └──────┬────────┘     └────────┬────────┘     │ phoneme rec, GOP,│
        │                       │              │ prosody, ASR     │
        │      NATS JetStream (events)         └────────▲─────────┘
        └───────────┬───────────┘                       │ gRPC
                    ▼                                   │
 Postgres · Redis · Object storage (audio) ─────────────┘
                    │
                    ▼
       Analytics store (ClickHouse, Phase 2+)

 External: LLM API (coach, conversation) · TTS (reference audio, offline + conversation)
```

For Phase 1 the core service and learning-engine may run in one binary (`app-server`) to keep ops simple. Crate boundaries stay separate so they can split later without rewrites.

## Technology choices

| Concern | Choice | Notes |
|---|---|---|
| Language | Rust (stable, 2024 edition) | All request-path code |
| HTTP framework | `axum` on `tokio` | `tower` middleware for auth, tracing, limits |
| Internal RPC | `tonic` (gRPC) | api ↔ scoring service; protobufs in `proto/` |
| Database | PostgreSQL 16+ via `sqlx` (compile-time checked queries) | Migrations with `sqlx migrate` |
| Cache / sessions / rate limits | Redis | |
| Events | NATS JetStream | Attempt-scored, mastery-updated, session-completed |
| Object storage | S3-compatible (AWS S3 or Cloudflare R2) | Audio blobs, reference audio |
| ML inference | ONNX Runtime via the `ort` crate; `candle` as fallback | CUDA execution provider on GPU hosts, CPU for dev |
| Audio decode/resample | `symphonia` (decode), `rubato` (resample) | Opus decode via `opus` crate bindings if needed |
| Observability | `tracing` + OpenTelemetry → Grafana stack | |
| Frontend | TypeScript + React (Next.js or Vite SPA, decided in P0-UX-1) | Rust/WASM considered only for client-side audio features |
| Offline ML tooling | Python (PyTorch, HF) in `ml/` | Never deployed in the request path; exports ONNX |

## Repository layout

```
/Cargo.toml                 workspace (owner: backend lead)
/crates/
  domain/                   shared types: Phoneme, Item, Attempt, ScoringResult, MasteryState
  api-gateway/              axum app, routes, ws hub
  core/                     users, items, attempts, billing logic
  engine/                   learner model, scheduler, selector, feedback composer
  scoring/                  scoring service binary (gRPC server)
  speech/                   audio utils, G2P, alignment, GOP math (library used by scoring)
  inference/                ONNX Runtime wrapper, model registry
  llm/                      LLM client, prompt templates, guardrails
  store/                    sqlx repositories, migrations
  events/                   NATS publishers/consumers, event schemas
/proto/                     gRPC definitions (owner: ML lead + backend lead jointly)
/openapi/                   openapi.yaml (owner: backend lead)
/web/                       frontend app
/content/                   phoneme inventory, L1 profiles, exercise bank sources (owner: content lead)
/ml/                        Python training + eval, ONNX export scripts
/infra/                     IaC (Terraform/OpenTofu), Dockerfiles, compose for local dev
/docs/ /sections/           this plan
```

## Shared contracts (frozen at end of Phase 0)

### 1. `ScoringResult` (scoring → backend → engine)

```text
ScoringResult {
  attempt_id: Uuid
  model_version: String
  audio_quality: { snr_db, clipped: bool, too_short: bool }
  words: [ WordScore {
      text, start_ms, end_ms, score_0_100,
      stress: { expected_syllable, detected_syllable, correct: bool }   // Phase 2
      phones: [ PhoneScore {
          expected: Phoneme,            // from inventory
          recognized: Option<Phoneme>,  // None = deletion
          start_ms, end_ms,
          gop: f32,                     // goodness of pronunciation
          score_0_100: u8,
          error: None | Substitution | Deletion | Insertion | Distortion,
          confidence: f32               // below threshold → UI shows no verdict
      } ]
  } ]
  prosody: Option<ProsodyScore>         // Phase 2
  overall_0_100: u8
}
```

### 2. Engine events (NATS)

- `attempt.scored { user_id, item_id, scoring_result_ref, ts }`
- `mastery.updated { user_id, skill_id, p_mastery, stability, ts }`
- `session.completed { user_id, session_id, items, duration_s }`

### 3. Skill IDs

A **skill** is the unit the learning engine tracks: `phone:<PHONE>` (for example `phone:TH`), `phone:<PHONE>@<context>` (for example `phone:L@onset`, `phone:T@coda`), `contrast:<A>-<B>` (for example `contrast:L-R`), `stress:lexical`, `rhythm:sentence`. The list lives in `content/skills.yaml` and is owned by the content lead.

### 4. Phoneme inventory

`content/phonemes.json`, ARPAbet symbols (39 + stress markers) with IPA mapping, articulatory features, and audio examples. Frozen in P0-CON-1. Any model output uses these symbols only.

## Ownership of shared files

| File | Owner | Others |
|---|---|---|
| `/Cargo.toml` (workspace) | Backend lead | Open a request; do not edit |
| `/openapi/openapi.yaml` | Backend lead | Frontend + engine review every change |
| `/proto/*.proto` | ML lead + backend lead | |
| `/crates/store/migrations` | Backend lead | |
| `/crates/domain` | Backend lead | Engine and ML propose changes via PR |
| `/content/phonemes.json`, `skills.yaml` | Content lead | |

## Latency budget (sentence attempt, ~4 s audio)

| Step | Budget |
|---|---|
| Upload finish → api receives | 150 ms |
| Decode + normalise | 30 ms |
| G2P + alignment | 150 ms |
| Phoneme recognition (GPU) | 150 ms |
| GOP + classification | 30 ms |
| Persist + feedback composition (rules) | 50 ms |
| Push to client | 50 ms |
| **Total p95** | **≈ 600 ms target, 1.5 s hard limit** |

LLM coaching text (Phase 2) is streamed after the scores appear, so it never blocks the core feedback.
