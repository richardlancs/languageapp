# Phase 2 build plan: the adaptive learner

Goal (from `docs/01-roadmap-and-phases.md`): every attempt updates a model of what this learner can
and cannot say; the engine picks the next exercise, schedules reviews before skills decay, and shows
progress; an LLM coach explains scores in plain language; stress and rhythm join sound-level scoring.

Constraints: local hosting only (no cloud resources, no deploys). No paid APIs without Richard's
approval: the coach runs on local Ollama by default; the Claude provider runs only when
`LLM_PROVIDER=claude` and both `LLM_API_KEY` and `LLM_MODEL` are set. Rust on the request path,
Python only offline in `ml/`. NATS JetStream (already in `infra/docker-compose.yml`) carries events.

## Branches and ownership

Every branch starts from `phase2/foundation` (cut from `phase1/integration`), which holds the shared
files: workspace `Cargo.toml`, the new `crates/sim` stub, the Phase 2 types in `crates/domain`, the
engine/llm/events API stubs, OpenAPI `1.1.0-draft.1` and this plan. Branch owners edit only the
paths listed for them. Anything else is a change request in the PR description, applied by the lead
at integration.

| Branch | Components | Owns | Uses (read only) |
|---|---|---|---|
| `phase2/engine` | P2-ENG-1..4 | `crates/engine` (learner model, scheduler, selector, placement, progress; keep `FeedbackComposer` behaviour) | `crates/domain`, `content/skills.yaml`, `content/l1_profiles/`, `crates/sim` (to produce reports) |
| `phase2/coach` | P2-ENG-5 | `crates/llm`, `content/coach/` (prompts, few-shot examples), `qa/coach/` (rater sheets, 500-sample audit) | `crates/domain` coach types, `FeedbackComposer` |
| `phase2/prosody` | P2-ML-1 | `crates/speech`, `crates/scoring` (prosody modules), additive changes to `proto/scoring.proto` (numbers reserved below), the stress/prosody mapping lines of `crates/api-gateway/src/adapters.rs`, `ml/prosody/`, `qa/benchmark/stress/` | `crates/inference`, `crates/mdd` APIs, lexicon |
| `phase2/finetune` | P2-ML-2 | `ml/finetune/`, `ml/reports/p2-finetune.md`, `ml/export/` (extend only) | `crates/inference` (unchanged; loads by `MODEL_PATH`), `qa/benchmark/` |
| `phase2/backend` | P2-BE-1, P2-BE-2 | `crates/api-gateway` (except the prosody lines above), `crates/core`, `crates/store` (incl. migrations), `crates/events`, follow-up drafts of `openapi/` | `crates/engine`, `crates/llm` APIs |
| `phase2/content` | P2-CON-1 | `content/bank/`, `content/tools/`, `content/schema/`, `crates/seed`, `ml/tts/` | store schema |
| `phase2/web` | P2-FE-1, P2-FE-2 | `web/app/` | `openapi/`, `web/design/` |
| `phase2/sim` | P2-QA-1 | `crates/sim`, `qa/sim/` | `crates/engine` API, `content/` |

`crates/mdd`, `crates/speech`, `crates/scoring` and `crates/inference` are being edited on another
branch at the time of writing: `phase2/prosody` and `phase2/finetune` rebase onto it before their
first commit to those paths.

## Cross-branch interfaces (frozen at the start of Phase 2)

1. **Domain types** (`clearspeak-domain`). New: `LearnerState`, `SkillEvidence`, `EvidenceSource`,
   `Trend`; `SessionKind`, `SessionStatus`, `SessionPlan`, `SessionStep`, `ItemChoice` (with `why`,
   `reason: ChoiceReason`, `expected_success`, `gain`), `SessionSummary`, `MasteryChange`;
   `PlacementState`, `PlacementAnswer`, `PlacementNext { Item{choice} | Done{result} }`,
   `PlacementResult`; `CoachRequest`, `CoachFinding`, `CoachSkillHistory`, `CoachMessage`,
   `CoachSource`, `CoachDelta`; `ProsodyDetail`, `SyllableProsody`, `NuclearStress`. Grown with
   `#[serde(default)]` (old JSON still loads): `MasteryState` (+`alpha`, `beta`, `reps`, `lapses`,
   `trend`), `StressScore` (+`syllable_count`, `confidence`; loses `Eq`), `ProsodyScore`
   (+`lexical_stress_0_100`, `sentence_stress_0_100`, `rhythm_0_100`, `reference_npvi`; stays `Copy`).
   `ScoringResult` keeps its fields: the bulky contour lives in `ProsodyDetail`.
2. **Engine API** (`clearspeak-engine`, pure functions, no I/O except `SkillTable::load`):
   - `EngineConfig { learner, scheduler, selector, placement }` (serde, `Default` = production).
   - `skills::SkillTable::{new, load(content_dir), get, prior(skill, l1), priority(skill, l1)}`;
     `bank::ItemBank::{new(Vec<Item>), get, items, for_skill}` (backend builds it from Postgres).
   - `learner::{extract_evidence(item, result, source, at, cfg) -> Vec<SkillEvidence>,
     initial_mastery(..) -> MasteryState, update_mastery(prev, ev, cfg) -> MasteryState,
     apply_evidence(&mut LearnerState, &[SkillEvidence], skills, cfg) -> Vec<MasteryState>,
     predict_success(state, item) -> f32}`.
   - `scheduler::{Rating, SchedulerConfig, FSRS6_DEFAULT_PARAMS, rating_from_success,
     schedule(prev, rating, now, cfg) -> MasteryState, retrievability, due_skills(state, now, cfg)}`.
   - `selector::{plan_session(state, kind, session_id, now, skills, cfg) -> SessionPlan,
     next_item(state, session, bank, skills, cfg, ui_lang) -> Option<ItemChoice>, record_served,
     record_result, record_skip, is_finished, summarize}`.
   - `placement::{placement_start, placement_next(&mut state, bank, skills, cfg, ui_lang) -> PlacementNext,
     placement_answer(&mut state, item, result, now, skills, cfg) -> bool, placement_finish}`.
   - `progress::{focus_skills(state, skills, n), trend(history, now)}`.
   Every update is deterministic given its inputs (recency uses `observed_at`, never wall time), so
   replaying a stream yields identical state.
3. **FSRS.** `fsrs` crate 7.0.0 (2026-11-10; 6.7.0 yanked): BSD-3-Clause (compatible), runtime deps
   `ndarray`, `rayon`, `rand 0.10`, `rand_distr`, `snafu`, `wide`, `bytemuck`, `itertools`; Burn is no
   longer a dependency (it was in older majors). Use it if `cargo tree -p fsrs` confirms that and its
   scheduling API accepts our skill-level, fractional-day reviews; otherwise **fallback: implement the
   FSRS-6 formulas directly** in `crates/engine/src/scheduler.rs` (retrievability
   `R = (1 + f·t/S)^(-w20)` with `f = 0.9^(-1/w20) - 1`, stability/difficulty updates, 21 default
   parameters in `FSRS6_DEFAULT_PARAMS`) and keep the crate only as a test oracle. The API in item 2 is
   the same either way. Rating map: `success < 0.4` Again, `< 0.7` Hard, `< 0.9` Good, else Easy;
   due when `R < desired_retention` (0.85); `daily_review_budget` 20. Per-user optimisation is out of scope.
4. **Coach** (`clearspeak-llm`): `#[async_trait] trait CoachProvider { name, model, is_paid,
   complete(&LlmRequest) -> Result<LlmResponse, LlmError> }`; providers `OllamaProvider`
   (`OLLAMA_URL`, default `http://127.0.0.1:11434`; `OLLAMA_MODEL`, default `qwen2.5:3b`, installed),
   `ClaudeProvider` (only via `LLM_PROVIDER=claude` + `LLM_API_KEY` + `LLM_MODEL`), `FakeProvider`
   (deterministic, CI). `provider_from_env()` picks: `fake`, `off`, `claude`, else Ollama.
   `Coach::coach(&CoachRequest, fallback_tips) -> CoachMessage` never fails: cache → provider →
   `validate_output` → template fallback. Output JSON schema `{message, words[], phonemes[]}`; any
   word/phoneme not in the request is a guardrail failure. Only scores, words, L1, level and UI
   language are sent (no audio, names, email). Streaming: the full output is validated first, then
   cut into `coach.delta` chunks (`chunk_message`), then one `coach.done`.
5. **Events** (`clearspeak-events`, NATS JetStream): subjects `attempt.scored`, `mastery.updated`,
   `session.completed`, `placement.completed`, `consent.revoked` (`events::subjects`). Body: JSON of
   `Event` (`{"subject": ..., "data": {...}}`). Headers `Nats-Msg-Id = Event::dedupe_key()` (publish
   dedupe, 120 s window) and `Cs-Schema-Version: 1`. One stream `CLEARSPEAK_EVENTS` (limits retention,
   30 days, file storage). Durable consumers: `engine-learner` (filter `attempt.scored`; explicit ack,
   ack wait 30 s, max deliver 10) and `analytics-sink` (all subjects). Consumers implement
   `EventHandler`; idempotency via a `processed_events(consumer, dedupe_key)` row written in the same
   transaction as the state change. Payloads:
   `mastery.updated { user_id, skill_id, p_mastery, uncertainty, stability, due_at, cause_id, ts }`,
   `session.completed { user_id, session_id, kind, items, duration_s, average_overall_0_100, ts }`,
   `placement.completed { user_id, placement_id, focus_skills, items_answered, ts }`.
   `attempt.scored` and `consent.revoked` are unchanged. `NATS_URL` empty means `LogPublisher`.
6. **HTTP/WS contract**: `openapi/openapi.yaml` `1.1.0-draft.1` adds `POST /v1/sessions`,
   `GET /v1/sessions/{id}`, `GET /v1/sessions/{id}/next` (re-serves a pending item, so it is safe to
   retry), `POST /v1/sessions/{id}/skip`, `POST /v1/sessions/{id}/end`; `POST /v1/placement`,
   `GET /v1/placement/{id}`, `POST /v1/placement/{id}/answers`; real `progress/summary` (`is_stub:
   false`, `streak`, `due_reviews`, `placement_done`, `active_session_id`) and `progress/skills`;
   `GET /v1/progress/activity` (streak calendar), `GET /v1/progress/skills/{skill_id}/history`;
   `GET /v1/attempts/{id}/prosody`, `GET /v1/attempts/{id}/coach`. A placement is a session of kind
   `placement`; its attempts carry `session_id = placement_id`. WS adds `coach.done`.
7. **Prosody wire** (owned by `phase2/prosody`, additive proto only): `StressScore.syllable_count = 4`,
   `StressScore.confidence = 5`; `ProsodyScore.score_0_100 = 4`, `lexical_stress_0_100 = 5`,
   `rhythm_0_100 = 6`, `reference_npvi = 7` (proto3 `optional`; field 3 maps to
   `sentence_stress_0_100`); `ScoringResult.prosody_detail = 7` with messages `ProsodyDetail`,
   `SyllableProsody`, `NuclearStress` mirroring the domain (`0.0` F0 = unvoiced → `null`).
   Backend adds `Option<ProsodyDetail>` to the core scorer port's return and stores it.
8. **Persistence** (migrations owned by `phase2/backend`): `mastery_states(user_id, skill_id, state
   jsonb, updated_at)`, `mastery_daily(user_id, skill_id, day, p_mastery, attempts)` (history
   endpoint), `processed_events(consumer, dedupe_key, processed_at)`, `sessions.plan` holds
   `SessionPlan` (or `PlacementState` for kind `placement`), `user_profiles.placement_completed_at`,
   `attempt_prosody(attempt_id, detail jsonb)`, `coach_messages(attempt_id, text, source, provider,
   model, created_at)`, `analytics_events(dedupe_key, subject, payload jsonb, ts)` (local stand-in
   for ClickHouse; only for users with the `analytics` consent).
9. **Simulation** (`clearspeak-sim`): `SimConfig`, `SyntheticLearner`, `trait Policy { name,
   next_item }` with `EnginePolicy { config: EngineConfig }`, `RandomPolicy`,
   `FixedCurriculumPolicy`; `generate_learners`, `run(config, &[&dyn Policy], bank, skills) ->
   SimReport { arms: Vec<ArmReport> }` (JSON). CLI (added by `phase2/sim`): `cargo run -p
   clearspeak-sim -- --config qa/sim/configs/<name>.yaml --out qa/sim/reports/<name>.json`. Engine PRs
   attach the report for baseline vs. candidate. Live A/B: arm = hash(user_id, experiment) mod arms,
   arms are named `EngineConfig` YAML files, the arm is recorded in `sessions.plan`; experiments are
   pre-registered in `qa/sim/experiments/`.
10. **Content** (`phase2/content`): bank JSONL keeps the Phase 1 schema; new optional fields
    `meta.sentence_stress` (word indices carrying nuclear stress), `meta.connected_speech` (`linking`,
    `reduction`, `schwa`, ...), perception items (`type: perception`, `choices`). `ItemMeta` in OpenAPI
    gains these in `1.1.0-draft.2` (additive). Coverage report stays `content/bank/coverage.json`:
    every phoneme/contrast × L1 cell ≥ 20 items.
11. **Fine-tuned model** (`phase2/finetune`): same ONNX input/output signature and vocabulary as
    model A, so `crates/inference` loads it via `MODEL_PATH`/`MODEL_VERSION` with no code change.
    Training audio: Phase 0 corpora plus user audio only with an active `model_training` consent,
    from a manifest JSONL that backend exports (`attempt_id, audio_key, item_id, phones, l1,
    labels`). Promotion: benchmark F1 +0.05 and no L1 regression in `ml/reports/p2-finetune.md`, then
    `MODEL_PATH` changes in `.env`.
12. **Web**: types regenerated from `openapi.yaml` into `web/app/src/api/schema.d.ts`; Prism mock
    for HTTP; the WS stub replays `ws-messages.schema.json` examples including `coach.delta` /
    `coach.done`.

## Not doable by Claude (left for a person)

- Approving any paid LLM use (setting `LLM_PROVIDER=claude` with a key); choosing the Claude model id.
- Human raters for the coach (≥ 70% preference) and the 500-sample hallucination audit.
- Stress annotations for P2-ML-1 accuracy, human review of new bank items (P2-CON-1).
- Usability tests (P2-FE-1, P2-FE-2), test–retest placement with 20 learners, the 200-learner closed beta.
