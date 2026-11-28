# Phase 3 build plan: open speech and public beta (local)

Goal (from `docs/01-roadmap-and-phases.md`): learners speak freely (describe a picture, answer
interview questions, hold a short conversation with an AI partner) and get an intelligibility score
for spontaneous speech; the platform gets billing, i18n, observability, security tooling and a
launch test plan. The exit gate (public beta launch) is a CEO decision and is not part of this plan.

## Constraints (apply to every branch)

- **Local only.** No cloud resources, no deploys, no paid APIs without Richard's approval. Everything
  runs on this Mac (Apple M5 Max, 18 cores, 128 GB) with Docker Desktop, Postgres 16, NATS, SeaweedFS.
- **P3-OPS-1 is a local production-like stack**: compose profile `prod` (release images, JSON logs,
  resource limits, the observability stack), plus a load test at 5x the assumed launch traffic on this
  Mac. Real cloud production, regions, autoscaling groups and on-call rotations are a person's decision.
- **ASR**: Whisper large-v3-turbo through whisper.cpp (`whisper-rs`), model file at
  `WHISPER_MODEL_PATH` (default `~/clearspeak-models/whisper/ggml-large-v3-turbo.bin`; Richard is
  downloading it, so it may be missing). Always behind the `Asr` trait with `FakeAsr` for tests and CI.
- **TTS**: Kokoro-82M ONNX at `~/clearspeak-models/kokoro/` (`kokoro-v1.0.onnx`, `voices-v1.0.bin`),
  in-process Rust (decision in item 7), behind the `Tts` trait with `FakeTts`.
- **LLM**: conversation partner and report narrative reuse the Phase 2 providers
  (`clearspeak_llm::CoachProvider`): Ollama `qwen2.5:3b` by default (installed), Claude only with
  `LLM_PROVIDER=claude` plus `LLM_API_KEY` and `LLM_MODEL` (never without Richard's approval), fake in
  CI. Same grounding rules as the coach.
- **Billing**: Stripe **test mode only**, developed against `stripe/stripe-mock` (Docker, MIT) and
  signature unit tests. Code refuses live keys. Real Stripe test keys are a person's job.
- **Intelligibility**: no listener panel exists. Calibrate against speechocean762 sentence-level human
  `total`/`accuracy` scores (proxy) and write the panel protocol for later.
- **i18n**: zh-Hans, zh-Hant, ja, ko, vi, hi strings are machine-drafted and flagged for human review.
- **Security**: DSAR export/delete tooling, threat model and pen-test checklist; the real pen test and
  legal review are a person's job.
- **QA**: launch test plan, WCAG 2.1 AA audit with axe, cross-browser matrix. Playwright Firefox and
  WebKit builds may not be installed; installing them (`pnpm exec playwright install firefox webkit`)
  is allowed (package install), and results are reported per engine.
- Rust on the request path, Python only offline in `ml/`. GPL is not allowed in shipped crates.

## Branches and ownership

Every branch starts from `phase3/foundation` (cut from `phase2/integration`), which holds the shared
files: workspace `Cargo.toml` (new crate stubs), `deny.toml`, the Phase 3 types in `crates/domain`,
the events, the `proto/freespeech.proto` contract, OpenAPI `1.2.0-draft.1`, the WS schema, the
engine evidence weights, `.env.example` names and this plan. Branch owners edit only the paths listed
for them; anything else is a change request in the PR description, applied by the lead at integration.

| Branch | Components | Owns | Uses (read only) |
|---|---|---|---|
| `phase3/freespeech` | P3-ML-1 | `crates/asr` (incl. `WhisperAsr` behind feature `whisper`), `crates/freespeech` (pipeline, `FreeSpeech` gRPC service impl), additive `proto/freespeech.proto` fields (end of each message), the one-line `add_service(FreeSpeechServer)` in `crates/scoring/src/main.rs`, `content/prompts/` (picture and open-question prompt items), `ml/asr/`, `qa/benchmark/freespeech/` | `crates/scoring` lib (`Scorer`), `crates/speech`, `crates/mdd`, `crates/intelligibility` API |
| `phase3/intelligibility` | P3-ML-2 | `crates/intelligibility`, `ml/intelligibility/` (feature extraction on speechocean762, fit, calibration, report `ml/reports/p3-intelligibility.md`), `qa/benchmark/intelligibility/`, `qa/listener-panel/` (protocol) | `crates/scoring` (`so762`, `mdd_eval` helpers), speechocean762 data |
| `phase3/conversation` | P3-ENG-1 (incl. TTS) | `crates/conversation`, `crates/tts` (incl. `KokoroTts` behind feature `kokoro`), `content/scenarios/`, `content/conversation/` (prompts, few-shot), `qa/conversation/` (20-turn on-scenario tests, latency report) | `crates/llm` providers, `crates/speech` lexicon, `crates/freespeech` API |
| `phase3/reports` | P3-ENG-2 | `crates/reports` (compute, writer, goal tracking, email rendering), `content/reports/` (prompts, templates per locale) | `crates/llm`, `crates/engine::progress`, store read models via a port trait defined in `crates/reports` |
| `phase3/billing` | P3-BE-1 | `crates/billing` (Stripe client against stripe-mock, webhook verify and handling, entitlement and usage logic, its own sqlx repo), migration `crates/store/migrations/20261215000011_phase3_billing.sql`, `qa/billing/` (stripe-mock fixtures, end-to-end script) | `crates/domain` billing types |
| `phase3/streaming` | P3-BE-2 (and the Phase 3 backend) | `crates/api-gateway`, `crates/core`, `crates/store` (all other migrations, incl. `..08_phase3_freespeech`, `..09_phase3_conversations`, `..10_phase3_reports`, `..13_phase3_profile`), `crates/events` (incl. `nats.rs` stream update), follow-up drafts of `openapi/` | every feature crate's public API |
| `phase3/web` | P3-FE-1, P3-FE-2 | `web/app/` (free-speech and conversation UI, pricing, account/billing, privacy pages, i18n `web/app/src/i18n/`), `web/site/` (marketing site, static), `content/feedback/<locale>.yaml` (machine-drafted feedback templates), `content/i18n/REVIEW.md` | `openapi/`, `web/design/` |
| `phase3/ops` | P3-OPS-1 | `infra/` (compose `prod` profile, `infra/observability/`), `crates/telemetry`, `scripts/`, `.github/workflows/`, `.env.example`, `qa/load/`, `docs/runbooks/` | everything |
| `phase3/security` | P3-SEC-1 | `crates/dsar` (export and delete workers, its own sqlx repo), migration `..12_phase3_dsar.sql`, `docs/security/` (threat model, pen-test checklist, DSAR runbook, China data plan draft), `qa/security/` | store schema, blob store |
| `phase3/qa` | P3-QA-1 | `qa/launch/` (test plan, bug bar, exploratory charters per L1), `qa/a11y/` (axe runner and report), `qa/browsers/` (matrix and results), `qa/e2e/` additions | everything (runs against the integrated stack) |

Wiring the feature crates into the binaries (`main.rs` of api-gateway and scoring, the telemetry init
line) is done by `phase3/streaming` for the gateway and by `phase3/freespeech` for scoring; the lead
applies the remaining one-liners at integration. `crates/scoring` is being fixed on
`phase2/integration` by another agent: `phase3/freespeech` rebases onto that fix before its one line
in `crates/scoring/src/main.rs`, and otherwise does not edit `crates/scoring`.

## Cross-branch interfaces (frozen at the start of Phase 3)

1. **Domain types** (`clearspeak-domain`, all serde, snake_case):
   free speech `FreeSpeechTask`, `AsrWord`, `AsrTranscript`, `FreeSpeechWord` (`score: None` = not
   scored), `LowConfidenceRegion` + `LowConfidenceReason`, `FluencyMetrics`, `FreeSpeechResult`
   (`to_scoring_result()` keeps only scored words), `MIN_ASR_CONFIDENCE = 0.6`,
   `MAX_FREE_SPEECH_MS = 90_000`; intelligibility `IntelligibilityFeatures`, `IntelligibilityScore`
   (`ci_low/high`, `reliable`), `IntelligibilityCalibration { so762_proxy, listener_panel }`,
   `IntelligibilityPoint`; conversation `Scenario`, `ScenarioKind`, `Conversation`,
   `ConversationStatus { active, partner_turn, ended, abandoned }`, `ConversationTurn`, `TurnRole`,
   `Recast`, `ConversationSummary`, `MAX_CONVERSATION_TURNS = 40`; reports `WeeklyReport`,
   `SkillDelta`, `WeeklyGoal`, `GoalKind`; billing `PlanId { free, plus }`, `BillingInterval`,
   `PlanPrice`, `Plan`, `Entitlements` (`FREE`, `PLUS`, `limit`, `allows`), `Subscription`,
   `SubscriptionStatus` (`grants_paid_access`: trialing, active, past_due), `UsageKind`,
   `UsageCounter`, `EntitlementState`; DSAR `DsarJob`, `DsarKind`, `DsarStatus`,
   `DELETE_GRACE_DAYS = 7`, `EXPORT_LINK_TTL_HOURS = 24`; streaming `StreamStart`, `StreamAck`,
   `StreamCodec`, `MAX_STREAM_FRAME_BYTES = 65_536`, `STREAM_WINDOW_MS = 5_000`; `UiLocale`
   (`en`, `zh-Hans`, `zh-Hant`, `ja`, `ko`, `vi`, `hi`; `for_l1`, `yue -> zh-Hant`).
   `EvidenceSource` gains `free_speech` and `conversation`.
2. **Engine evidence** (`clearspeak-engine`): `LearnerModelConfig` gains `free_speech_weight = 0.5`
   and `conversation_weight = 0.4` (serde default). Free speech and conversation turns feed
   `learner::extract_evidence(item, &result.to_scoring_result(), EvidenceSource::FreeSpeech | Conversation, ..)`
   with a synthetic `Item` of kind `prompt` built from the scored words; nothing else in the engine
   changes in Phase 3.
3. **ASR** (`clearspeak-asr`): `#[async_trait] trait Asr { name, model_version, transcribe(&AsrRequest) -> Result<AsrTranscript, AsrError> }`;
   `AsrRequest { samples_16k, language, hint, timeout_ms }`; `FakeAsr` (script or hint words spread
   evenly, every fifth word at confidence 0.4). Env: `ASR_PROVIDER` (`whisper` | `fake` | `off`),
   `WHISPER_MODEL_PATH`, `ASR_THREADS`. **Decision: `whisper-rs` 0.16.0** (whisper.cpp; crate
   licence Unlicense, now in `deny.toml`; whisper.cpp MIT). Checked on this Mac: `cmake` is **not**
   installed; with cmake 4.4.5 from `pip install cmake` in a throwaway venv, a test crate using
   `whisper-rs = "0.16.0"` built in 19 s and loaded/rejected a model path correctly. So `WhisperAsr`
   lives behind cargo feature `whisper` (off by default; add `features = ["metal"]` for the GPU),
   CI and `cargo test --workspace` never need cmake, and the scoring binary is built with
   `--features clearspeak-asr/whisper` only where cmake exists. Getting cmake for good
   (`brew install cmake`, or the pip venv on `PATH`) is a person's choice. **Fallback** if whisper-rs
   cannot be built: the same trait over a local `whisper.cpp` server process (`whisper-server`,
   HTTP on 127.0.0.1) built by a person, or `candle-transformers` Whisper (pure Rust, Apache-2.0,
   slower on CPU); the pipeline is unchanged either way. With the model file missing, `WhisperAsr`
   returns `AsrError::ModelMissing` and the API answers `503 asr_unavailable`.
4. **Free-speech pipeline** (`clearspeak-freespeech`): `trait FreeSpeechScorer { score(FreeSpeechInput) -> Result<FreeSpeechResult, FreeSpeechError> }`;
   `segment(words, pause_ms = 400, max_ms = 12_000)`, `low_confidence_regions(words, reason_of)`;
   `FreeSpeechConfig { min_asr_confidence, segment_pause_ms, segment_max_ms, min_scored_ratio = 0.5 }`.
   Flow: ASR -> segments -> each segment's recognised words become `target_text` for the existing
   read-speech `Scorer` over that slice of audio -> merge with offsets -> regions (ASR confidence,
   failed alignment, OOV, audio quality) get `score: None` -> fluency -> intelligibility. Budget:
   final result within 3 s of end of speech for a 60 s answer (`FINAL_RESULT_BUDGET_MS`); partials
   under 1 s behind speech. gRPC: `proto/freespeech.proto`, package `clearspeak.freespeech.v1`,
   service `FreeSpeech { ScoreFreeSpeech, StreamFreeSpeech }` (stream: `config`, PCM16 chunks
   <= 64 KiB, `end_of_speech`; replies `partial`* then one `final_result`), compiled in
   `clearspeak-proto` as `clearspeak_proto::freespeech::v1`, served by the scoring binary on
   `SCORING_GRPC_ADDR`. Done when it works on 60 s answers, in budget, and flags regions instead of
   guessing (benchmark in `qa/benchmark/freespeech/` with synthetic long answers built from
   speechocean762 sentences, plus Kokoro-generated native controls).
5. **Intelligibility** (`clearspeak-intelligibility`): `IntelligibilityModel { version, calibration, weights, calibration_knots, residual_sd, min_scored_ratio }`
   with `baseline()`, `load(path)` (`INTELLIGIBILITY_MODEL_PATH`) and `score(&features)`; feature
   extractors `features_from_read(&ScoringResult)` and `features_from_free(&FreeSpeechResult)` are
   added by the branch with those names. Calibration plan: fit on the speechocean762 train split
   (sentence `total`, 0-10, scaled to 0-100; `accuracy` as a secondary target), isotonic calibration on
   a held-out part of train, report Pearson r, Spearman, MAE and per-speaker-level bias on the official
   test split (never trained on). Target r >= 0.7 vs the proxy; the roadmap's listener-panel target
   stays open. `qa/listener-panel/protocol.md` defines the later panel: 6 L1s x 50 clips (read + free),
   >= 5 native or fluent listeners per clip, orthographic transcription (word intelligibility = share
   of words transcribed correctly) plus a 1-9 ease-of-understanding rating, Krippendorff's alpha,
   recalibration and `calibration: listener_panel` once it passes.
6. **Conversation partner** (`clearspeak-conversation`): `#[async_trait] trait ConversationProvider { name, model, is_paid, reply(&PartnerRequest) -> Result<PartnerReply, LlmError> }`;
   `PartnerRequest { scenario, history (last 12 turns), learner_text, weak_words, l1, level, learner_turns_left }`,
   `PartnerReply { text, recasts, wrap_up }`; `check_reply` (non-empty, <= 400 chars, <= 1 recast, a
   recast word must be in both the learner turn and the reply; the branch adds an on-scenario check),
   `split_sentences`, `ScenarioBank::{load(content/scenarios), get, all}`, `FakePartner`. The branch
   adds `LlmPartner` over `Arc<dyn CoachProvider>` (JSON output `{text, recasts[], wrap_up}`;
   guardrail failure -> one retry -> scripted fallback line from the scenario). Turn budget (p50
   < 2.5 s from learner end-of-speech to first partner audio byte): ASR 0.8 s (Whisper turbo, Metal,
   10 s turn) + LLM first sentence 0.9 s (qwen2.5:3b, short JSON) + TTS first sentence 0.4 s +
   transport 0.2 s; pronunciation scoring of the turn runs in parallel and never blocks the reply.
   Only scenario text, this conversation's turn texts, L1, level and UI language are sent to the LLM.
7. **TTS** (`clearspeak-tts`): `#[async_trait] trait Tts { name, model_version, is_paid (false), synthesize(&TtsRequest) -> Result<TtsAudio, TtsError> }`;
   `TtsRequest { text, voice, accent, speed, timeout_ms }`, `TtsAudio { samples, sample_rate, voice, model_version }`
   with `to_wav_bytes()`; `FakeTts`. Env: `TTS_PROVIDER` (`kokoro` | `fake` | `off`), `KOKORO_MODEL`,
   `KOKORO_VOICES`, voices `af_heart` (US) / `bf_emma` (UK). **Decision: Rust in-process**, `ort`
   (same `=2.0.0-rc.13` pin as `clearspeak-inference`, CoreML/CPU) behind cargo feature `kokoro`,
   with our own G2P: CMUdict ARPAbet from `clearspeak-speech` (lexicon already loaded for scoring)
   mapped to Kokoro's IPA token vocabulary (misaki US/GB symbol set; stress marks from CMU digits),
   `voices-v1.0.bin` read as an npz of style vectors (`zip` + small npy parser), 24 kHz output.
   Why not a Python sidecar: `kokoro-onnx` phonemises through espeak-ng (GPL-3) and would add a
   second runtime on the request path; our lexicon already covers every word the bank uses. OOV words
   (LLM output can contain any word): letter-to-sound fallback rules in the branch, then spell-out;
   the partner prompt keeps vocabulary to the level. Fallback if the ONNX graph will not run under
   `ort`: a dev-only sidecar using `ml/tts/` (`kokoro-onnx`) on 127.0.0.1, never shipped.
8. **Reports and goals** (`clearspeak-reports`): `iso_week(at) -> "YYYY-Www"`, `report_numbers`,
   `check_numbers(report, text)` (every ASCII number in the narrative must be a report number), `#[async_trait] trait ReportWriter { write(&WeeklyReport, UiLocale) -> (String, CoachSource) }`;
   the branch adds `compute_weekly_report(&WeeklyInputs) -> WeeklyReport` (pure, from store read
   models; numbers must equal the analytics store exactly) and a `ReportSource` port that
   `phase3/streaming` implements over Postgres. Schedule: Mondays 06:00 learner time for the previous
   ISO week. Email only with `notifications.weekly_report_email = true`, through local Mailpit
   (`infra/` compose service, SMTP `127.0.0.1:1025`, UI `:8025`); no real email provider.
9. **Billing** (`clearspeak-billing`): `ensure_test_key` (only `sk_test_` / `rk_test_`), `catalogue()`
   (prices are placeholders), `effective_plan(Option<&Subscription>)`, `allows`, `#[async_trait] trait PaymentProvider { name, create_checkout, create_portal }`,
   `FakePaymentProvider`. Env: `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET`, `STRIPE_API_BASE`
   (default `http://127.0.0.1:12111`, stripe-mock). The branch adds `verify_webhook(payload, header, secret, now, WEBHOOK_TOLERANCE_S = 300)`
   (HMAC-SHA256 over `t.payload`, constant-time compare; `hmac` + `sha2`, MIT/Apache), event
   handling idempotent on event ID, and the entitlement check the gateway calls before creating an
   attempt, stream or conversation turn (`402 quota_exceeded` / `402 plan_required`). Usage resets at
   the learner's midnight (`Me.time_zone`, else UTC). Done: test-mode flow (purchase, upgrade,
   cancel, failed payment) passes end to end against stripe-mock plus signed fixture webhooks.
   stripe-mock is stateless, so lifecycle transitions are driven by signed fixture events in
   `qa/billing/fixtures/`. Only `client_reference_id = user_id` goes to Stripe: no email or name.
10. **Streaming WS** (P3-BE-2, `openapi/ws-messages.schema.json`): client `stream.start`
    `{stream_id, task, item_id, conversation_id, attempt_id, codec}`, binary frames
    (`u32` big-endian `seq` + <= 64 KiB audio), `stream.end {stream_id, last_seq}`, `stream.cancel`;
    server `stream.ack {stream_id, attempt_id, received_seq, received_ms, max_duration_ms}` (at least
    once a second; client pauses with > 5 s unacknowledged), `stream.partial {stream_id, result}`,
    `free_speech.result {attempt_id, stream_id, result, feedback}`, `conversation.turn`,
    `conversation.status`; errors as `error {code, detail, in_reply_to}`. One stream per connection,
    90 s hard limit (`audio_too_long` stops reading and finalises). The gateway decodes Opus/AAC to
    16 kHz PCM incrementally and forwards it over `StreamFreeSpeech`. `audio.chunk` is withdrawn.
11. **Events** (`clearspeak-events`): new subjects `free_speech.scored`, `conversation.ended`,
    `report.generated`, `subscription.updated`, `dsar.completed` (`subjects::ALL` and the stream now
    list 10). Dedupe keys: `free_speech.scored:<attempt_id>`, `conversation.ended:<conversation_id>`,
    `report.generated:<user_id>:<week>`, `subscription.updated:<provider_event_id>`,
    `dsar.completed:<job_id>`. The `engine-learner` consumer adds `free_speech.scored`; every
    consumer purges a user on `dsar.completed` with `kind: delete`. `phase3/streaming` changes
    `NatsBus::ensure_stream` to create-or-update so existing dev streams gain the new subjects.
12. **Persistence** (reserved migration files, one owner each): `20261215000008_phase3_freespeech.sql`
    (`attempt_free_speech(attempt_id, result jsonb, intelligibility_0_100, reliable)`; prompt items
    allow 90 s), `..09_phase3_conversations.sql` (`conversations`, `conversation_turns`),
    `..10_phase3_reports.sql` (`weekly_reports(user_id, week, report jsonb, emailed_at)`, `goals`),
    `..11_phase3_billing.sql` (`billing_customers`, `subscriptions`, `billing_events(provider_event_id pk)`,
    `usage_daily(user_id, day, kind, used)`), `..12_phase3_dsar.sql` (`dsar_jobs`),
    `..13_phase3_profile.sql` (`user_profiles.ui_locale`, `time_zone`, `notify_weekly_report_email`).
    Numbers 08, 09, 10, 13 belong to `phase3/streaming`, 11 to `phase3/billing`, 12 to
    `phase3/security`. Every new table with learner data is in `clearspeak_dsar::EXPORT_TABLES` and
    `DELETE_ORDER` (security adds a test that checks the live schema).
13. **HTTP contract**: `openapi/openapi.yaml` `1.2.0-draft.1` adds `GET /v1/attempts/{id}/free-speech`,
    `GET /v1/progress/intelligibility`; `GET /v1/scenarios`, `POST /v1/conversations`,
    `GET /v1/conversations/{id}`, `POST /v1/conversations/{id}/turns`,
    `GET /v1/conversations/{id}/turns/{index}/audio`, `POST /v1/conversations/{id}/end`;
    `GET /v1/reports/weekly`, `GET /v1/reports/weekly/{week}`, `GET|PUT /v1/goals/current`;
    `GET /v1/plans` (public), `GET /v1/billing/entitlements`, `POST /v1/billing/checkout`,
    `POST /v1/billing/portal`, `POST /v1/billing/webhooks/stripe` (signature auth only);
    `GET|POST /v1/me/dsar`, `GET /v1/me/dsar/{job_id}`, `GET /v1/me/dsar/{job_id}/download` (302),
    `POST /v1/me/dsar/{job_id}/cancel`; `Me.ui_locale`, `Me.time_zone`, `Me.notifications`,
    `Me.plan_id` (optional in draft.1 so the Phase 2 contract tests keep passing; required in
    1.2.0), the same editable fields in `MePatch`, `PublicConfig.locales` and `.billing`; response
    `402 PaymentRequired`; error codes `quota_exceeded`, `plan_required`, `asr_unavailable`,
    `tts_unavailable`, `reauth_required` (the Rust `clearspeak_core::ErrorCode` catches up on
    `phase3/streaming`). Prompt-item attempts accept 90 s. Redocly lint: valid, 4 warnings (the three
    known non-2xx operations plus the DSAR download `302`).
14. **Web** (`phase3/web`): types regenerated into `web/app/src/api/schema.d.ts`; Prism mock for HTTP;
    the WS stub replays the new examples (`StreamAckMessage`, `StreamPartialMessage`,
    `FreeSpeechResultMessage`, `ConversationTurnMessage`). i18n: ICU MessageFormat JSON per locale in
    `web/app/src/i18n/locales/<tag>.json`, `en` the source, a `"_meta": {"status": "machine_draft"}`
    flag per non-English file, CJK and Devanagari font fallbacks from `web/design/`, locale from
    `Me.ui_locale` (then `navigator.languages`). `content/i18n/REVIEW.md` lists every string and
    template awaiting native review. Placeholder copy for the 5 new error codes exists in
    `src/api/errorCopy.ts`; the branch owns the final wording. Marketing site and pricing page are
    static (`web/site/`), prices from `GET /v1/plans`.
15. **Ops** (`phase3/ops`): compose profile `prod` (release images, `LOG_FORMAT=json`, CPU/memory
    limits, healthchecks, restart policies) plus `infra/observability/`: OpenTelemetry collector,
    Prometheus, Grafana (dashboards for the latency budget per stage, error rates by code, LLM latency,
    queue depth, ASR/TTS real-time factor), Loki and Tempo, all on 127.0.0.1; stripe-mock and Mailpit
    services. `clearspeak_telemetry::init(service)` in every binary (OTLP when
    `OTEL_EXPORTER_OTLP_ENDPOINT` is set, `/metrics` on `METRICS_ADDR`). Load test in `qa/load/` with
    k6 (Docker image, tool only) against the `prod` profile with fake ASR/TTS/LLM for throughput and a
    separate real-model capacity run. Assumed launch traffic (placeholder until a person sets it):
    50 concurrent learners at peak, 2.5 scored read attempts/s, 5 concurrent free-speech streams,
    3 concurrent conversations. Pass at 5x (250 learners, 12.5 attempts/s, 25 streams, 15
    conversations): p95 read attempt < 1.5 s, stream partial lag < 1 s, error rate < 0.5%; the
    real-model run reports how many concurrent conversations this Mac sustains under the 2.5 s turn
    budget. Backup/restore drill on local Postgres (`pg_dump`/`pg_restore`, SeaweedFS volume copy)
    and runbooks in `docs/runbooks/`.
16. **Security** (`phase3/security`): `crates/dsar` (`EXPORT_TABLES`, `DELETE_ORDER`,
    `ExportManifest`, workers): export = zip of per-table JSON (no password hashes or token hashes) +
    recordings + `manifest.json`, presigned 5-minute download redirects; delete = 7-day cancellable
    grace, all sessions revoked at request, then audio objects, rows in `DELETE_ORDER`,
    training-corpus purge per `docs/security/training-data-filter.md`, `dsar.completed`. Docs: threat
    model (STRIDE over the architecture diagram, incl. webhook spoofing, WS abuse, LLM prompt
    injection via transcripts, audio exfiltration), pen-test checklist (OWASP ASVS L2 mapped to our
    endpoints), cargo-audit/cargo-deny/`pnpm audit` results, regional compliance notes (PIPL,
    APPI, PIPA, Vietnam PDPD, DPDP) marked for legal review. Done: no open high/critical findings from
    our own review; export and delete flows verified end to end locally.
17. **QA** (`phase3/qa`): launch test plan with a P0-P3 bug bar (zero open P0/P1), axe-core
    (`@axe-core/playwright`) over every route in light/dark and each locale, keyboard-only and
    screen-reader passes (VoiceOver), WCAG 2.1 AA report; browser matrix Chromium, Firefox, WebKit
    (Playwright) on macOS, plus a manual matrix (Safari, iOS Safari, Android Chrome, Edge) for a
    person. Exploratory charters per L1 for native-speaker testers.
18. **Env vars** (names in `.env.example`): `ASR_PROVIDER`, `WHISPER_MODEL_PATH`, `ASR_THREADS`,
    `TTS_PROVIDER`, `KOKORO_MODEL`, `KOKORO_VOICES`, `INTELLIGIBILITY_MODEL_PATH`,
    `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET`, `STRIPE_API_BASE`, `SMTP_URL`, `METRICS_ADDR`,
    `LOG_FORMAT`.

## Integration order

1. `phase3/intelligibility` and `phase3/freespeech` (scoring side), `phase3/billing`,
   `phase3/security` (libraries) in any order.
2. `phase3/conversation`, `phase3/reports` (libraries over the merged free-speech API).
3. `phase3/streaming` (gateway wiring of everything, migrations), then `phase3/web`.
4. `phase3/ops` (prod profile, observability, load test) and `phase3/qa` against the integrated stack.

## Not doable by Claude (left for a person)

- Approving any paid API (Claude for the partner or reports), choosing that model id; installing
  `cmake` system-wide; finishing the Whisper model download.
- Real Stripe test-mode keys, the Stripe CLI webhook forwarder, real prices per region, tax, and any
  live-mode setup; choosing the free-tier limits and the launch traffic estimate.
- Recruiting and running the listener panel (P3-ML-2 target vs listeners), native-speaker review of
  all six locales and translated feedback, usability tests of the free-speech and conversation UI.
- The external penetration test, legal review of privacy policy and terms, the China cross-border plan.
- Cloud production (regions, managed services, autoscaling, real on-call rotation), real email sending.
- Manual testing on physical iOS/Android devices and Safari/Edge, and the public beta launch decision.
