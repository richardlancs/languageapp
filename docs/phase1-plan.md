# Phase 1 build plan: the core loop

Goal (from `docs/01-roadmap-and-phases.md`): a learner picks a target sentence, records it in the
browser, and within about a second sees each sound marked correct, mispronounced or missing, with a
short L1-aware tip.

Constraints: local hosting only (no cloud resources, no deploys), no paid APIs, Rust on the request
path, Python only offline in `ml/`.

## Branches and ownership

Every branch starts from `phase1/foundation`, which holds the shared files (workspace `Cargo.toml`,
new crate stubs, the generated gRPC crate and this plan). Branch owners edit only the paths listed
for them. Anything else (another crate, `Cargo.toml` at the root, migrations, `openapi/`, CI) is a
change request written into the PR description, and the lead applies it during integration.

| Branch | Components | Owns | Uses (read only) |
|---|---|---|---|
| `phase1/scoring` | P1-ML-1 | `crates/speech`, `crates/inference`, `crates/scoring` | `crates/proto`, `crates/mdd` API, `content/phonemes.json` |
| `phase1/mdd` | P1-ML-2 | `crates/mdd`, `ml/mdd/` | speechocean762 data, ONNX model A |
| `phase1/backend` | P1-BE-1, P1-BE-3 | `crates/api-gateway`, `crates/core`, `crates/store` (incl. new migrations), `crates/events`, `openapi/` | `crates/audio`, `crates/blobstore`, `crates/engine`, `crates/proto` APIs |
| `phase1/audio` | P1-BE-2 | `crates/audio`, `crates/blobstore` | |
| `phase1/engine` | P1-ENG-1 | `crates/engine` | `content/l1_profiles`, `content/skills.yaml` |
| `phase1/content` | P1-CON-1, P1-CON-2 | `content/bank/`, `content/tools/`, `crates/seed`, `ml/tts/` | schema in `crates/store/migrations` |
| `phase1/web` | P1-FE-1, P1-FE-2 | `web/app/` | `openapi/`, `web/design/` |
| `phase1/ops` | P1-OPS-1 | `infra/`, `scripts/`, `.github/workflows/`, `.env.example` | everything |
| `phase1/qa` (after integration) | P1-QA-1 | `qa/`, `tests/e2e/` | everything |

## Cross-branch interfaces (frozen at the start of Phase 1)

1. **gRPC**: `proto/scoring.proto`, compiled once in `crates/proto` (`clearspeak_proto::scoring::v1`).
   The scoring service listens on `SCORING_GRPC_ADDR` (default `127.0.0.1:50051`).
2. **Audio** (`clearspeak-audio`):
   `normalise(bytes: &[u8], content_type: &str, limits: &Limits) -> Result<NormalisedAudio, AudioError>`.
   `NormalisedAudio { samples: Vec<f32> /* 16 kHz mono */, duration_ms: u32, quality: AudioQuality }`,
   `fn to_wav_bytes(&self) -> Vec<u8>`, `fn to_pcm16(&self) -> Vec<u8>`.
   `AudioError::code()` returns the OpenAPI `ErrorCode` string (`audio_too_short`, `audio_too_long`,
   `audio_silent`, `audio_clipped`, `audio_undecodable`, `unsupported_media_type`, `payload_too_large`).
3. **Blob store** (`clearspeak-blobstore`): async trait `BlobStore { put, get, presign_put, presign_get, delete }`
   with an S3 implementation (SeaweedFS locally, path-style, `S3_ENDPOINT`, `S3_BUCKET_AUDIO`, `S3_BUCKET_REFERENCE`,
   `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`, `S3_FORCE_PATH_STYLE`; names from `.env.example`) and an in-memory implementation for tests.
4. **Classifier** (`clearspeak-mdd`): `Classifier::load(path) -> Result<Classifier>`,
   `Classifier::classify(&PhoneFeatures, l1: Option<&str>) -> Verdict { error: PhoneError, recognized: Option<Phoneme>, p_error: f32, confidence: f32 }`.
   `PhoneFeatures` holds the expected phone, its neighbours, GOP, duration, the posterior vector
   summary (top-k phones and log-posteriors over the 39 phones) and word position.
   `Classifier::threshold_baseline()` gives the Phase 0 GOP-threshold behaviour with no model file.
   Added in P1-ML-2: `Classifier::classify_utterance(&[PhoneFeatures], &[SegmentFeatures], l1)` for the
   utterance-level v2 model (local variant re-alignment features); `MDD_MODEL_PATH` defaults to
   `ml/mdd/model/mdd-gbdt-v2.json`.
5. **Feedback composer** (`clearspeak-engine`):
   `FeedbackComposer::load(content_dir) -> Result<Self>`,
   `compose(&ScoringResult, l1: Option<&str>, ui_lang: &str) -> Vec<FeedbackTip>`;
   `FeedbackTip` matches the OpenAPI schema and lives in `clearspeak-domain` (added on foundation).
6. **Seed data**: `cargo run -p clearspeak-seed -- --database-url ... --content content/bank`
   loads items and reference-audio keys into the existing `items` tables; reference audio is
   uploaded through `clearspeak-blobstore`.
7. **Local stack**: `scripts/dev.sh up` starts Postgres 16, SeaweedFS, the scoring service, the
   api-gateway and the web dev server; `scripts/dev.sh down` stops them.

## Not doable by Claude (left for a person)

- Real OAuth client IDs and secrets (Google, Apple), configured in `.env`.
- Usability test with 5 learners (P1-FE-2), listener QA of the reference audio (P1-CON-2), and the
  internal alpha with ten testers (exit gate).
- Benchmark v0 annotations (P0-QA-1). Until they exist, P1-ML-2 is measured on speechocean762 test.
- A cloud staging environment (P1-OPS-1); Phase 1 stops at a one-command local stack.
