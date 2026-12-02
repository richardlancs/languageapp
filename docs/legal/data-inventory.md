# Clearspeak data inventory

Status: working document for the privacy policy and terms drafts. Not legal advice.
Basis: the code on branch `fix/legal-draft` (from `fix/trial-run-2026-12-01`), read on 2026-12-02.

Rules for this file:
- Every statement cites a file and line. Line numbers move; re-check before relying on them.
- **[UNVERIFIED]** means the code does not settle it (usually a deployment choice, or something I could not find). Nothing here is invented.
- **[GAP]** means the code does something different from what a reader of the consent screen might expect. Counsel and Richard should see these first.

Paths are relative to the repository root.

## 1. Summary of what the code does

- Learners are adults (18+, self-declared). Audio is processed on our own servers. Speech recognition (Whisper) and the voice for the AI partner (Kokoro) run locally. The AI coach and conversation partner use a local Ollama model by default; a paid provider (Anthropic Claude) is only used if an operator sets `LLM_PROVIDER=claude` with a key and model.
- A recording is deleted right after scoring unless the learner turned on `audio_storage`. With it on, it is kept 365 days.
- Scores, transcripts of free-speech answers, conversation text and learning progress are kept until the account is deleted. There is no automatic expiry for them.
- Account deletion has a 7-day grace period, then removes the learner's rows and audio, and the Stripe customer.
- Stripe is wired for **test mode only**: live keys are refused. Real payments cannot be taken with this code today.

## 2. Personal data, category by category

Retention is "how long it stays in our systems". "Until deletion" means until the account is erased (section 6); I found no timed expiry for it.

### 2.1 Account and identity

| Data | Where | Kept | Gated by | Source |
|---|---|---|---|---|
| Email, password hash (argon2id), email-verified time, 18+ confirmation time, optional country code, created/updated/deleted times | Postgres `users` | Until deletion | `terms_of_service`, `privacy_policy` (recorded at sign-up) | `crates/store/migrations/20261127000002_users_profiles_consents.sql:4-18`; argon2id `crates/core/src/security.rs:46` |
| Display name, first language (L1), target accent, CEFR level, goals, UI language, time zone, weekly-email opt-in, scoring strictness | Postgres `user_profiles` | Until deletion | none (profile) | `...000002...sql:26-38`; `...000013_phase3_profile.sql`; `...000016_phase5a_strict.sql:3-5` |
| Linked sign-in identity: provider (Google or Apple) and the provider's subject id. The email from the ID token is stored in `users.email`. No name or picture is stored. | Postgres `oauth_identities` | Until deletion | none | `...000005_auth_oauth_idempotency.sql:27-35`; `crates/core/src/oidc.rs:507-560` |
| 18+ self-attestation | `users.age_confirmed_at`; sign-up refuses without it; recording refuses while NULL | Until deletion | none | `crates/core/src/auth.rs:173-177`; `crates/core/src/profile.rs:381-385` |

Notes
- The 18+ check is a tick box. No age verification method exists in the code. **[UNVERIFIED]** whether Richard wants a stronger one.
- I found no email verification step and no password-reset flow in `crates/core/src/auth.rs`. `email_verified_at` is only set from a trusted OAuth provider. [GAP: placeholder text only, for counsel to know.]
- `country_code` can be set by the learner through `PATCH /v1/me` and is used to choose a price region (`crates/core/src/profile.rs:22,200`; `crates/core/src/billing.rs:226`). It is not set automatically.

### 2.2 Voice recordings

| Data | Where | Kept | Gated by | Source |
|---|---|---|---|---|
| Original upload and a normalised copy of each recording | S3-compatible bucket `S3_BUCKET_AUDIO`, keys `audio/{user_id}/{attempt_id}/...` (`original`, `normalised`) | **Default: deleted as soon as scoring ends** (success or failure). **With `audio_storage` on: kept 365 days from the attempt.** Backstop deadline for anything else: 30 days. Attempts abandoned before upload completes: audio removed after 1 hour. | `audio_processing` (required to record); `audio_storage` (to keep) | delete after scoring `crates/core/src/attempts.rs:783-785`; free-speech `crates/core/src/freespeech.rs:730-732`; failed `attempts.rs:540`; `retain_until` `attempts.rs:187-194`; defaults 30 / 365 `crates/core/src/lib.rs:118-119`; abandoned 1 h `lib.rs:122` |
| Audio metadata: attempt row with mime type, duration, status, failure code, timestamps, `audio_retain_until`, `audio_deleted_at` | Postgres `attempts` | Until deletion (the row stays after the audio is gone) | as above | `...000004_sessions_attempts_results.sql:18-50` |
| Voice of the AI partner (synthetic, Kokoro): one WAV per partner turn | S3 `audio/{user_id}/conversations/{conversation_id}/turn-{n}.wav`; key in `conversation_turns.audio_key` | Until deletion. No timed sweep found. | none | `crates/core/src/conversation.rs:108-110,468-471` |
| Reference audio (our own item recordings) | S3 `S3_BUCKET_REFERENCE` | Not personal data | n/a | `crates/api-gateway/src/config.rs:23-24` |

Deletion mechanics
- A sweeper runs every 300 seconds (`RETENTION_SWEEP_SECS`, 0 disables it) and deletes audio past its deadline, and retries failed deletions (`crates/api-gateway/src/config.rs:35,102`; `main.rs:204-217`; `crates/core/src/attempts.rs:1000-1015`; `crates/store/src/repo/attempts.rs:168-185`).
- Turning off `audio_storage` or `audio_processing` deletes the learner's stored recordings at once (a sweeper retry covers failures) (`crates/core/src/profile.rs:333-351`; `crates/store/src/repo/attempts.rs:198-209`). Turning `audio_storage` on or off also recomputes the deadline of existing recordings: 365 or 30 days from each attempt's creation (`profile.rs:324-332`; `repo/attempts.rs:223-235`).
- **Model training [GAP]:** the consent `model_training` is recorded, but I found **no code that reads it** to export audio or build a training set. The "training corpus" purge on deletion is a no-op in the gateway (`crates/dsar/src/worker.rs:52-60` `NoopCorpusPurger`; `crates/api-gateway/src/main.rs:416-422` does not set a purger). Because audio is deleted after scoring unless `audio_storage` is on, `model_training` alone retains nothing. The consent copy says "Let us use your recordings to train our models" (`web/app/src/i18n/locales/en.json:105`). **[UNVERIFIED]** whether any off-code training process exists.
- Maximum recording length: 30 s read-aloud, 90 s free speech; upload limit 2 MiB (`crates/core/src/attempts.rs:92-99`; `MAX_FREE_SPEECH_MS` in `crates/domain`; `crates/core/src/lib.rs:114`).

### 2.3 What we derive from speech (kept after the audio is gone)

| Data | Where | Kept | Gated by | Source |
|---|---|---|---|---|
| Score for each recording, per-sound results, tips, prosody (pitch and rhythm) detail, per-word scores | Postgres `attempt_results`, `phone_results`, `attempt_prosody` | Until deletion | `audio_processing` | `...000004...sql:61-92`; `...000007_phase2_learner_events.sql:76-82` |
| **Transcript** of free-speech answers (recognised words with timing and confidence) | Postgres `attempt_free_speech.result` | Until deletion | `audio_processing` | `...000008_phase3_freespeech.sql:12-27` |
| Conversation text: the learner's turns (transcript of speech) and the partner's turns, corrections, latency | Postgres `conversations`, `conversation_turns` (text up to 4000 chars) | Until deletion | `audio_processing` | `...000009_phase3_conversations.sql:7-47` |
| Coach message per attempt (text), with source and model name | Postgres `coach_messages` | Until deletion | none | `...000007...sql:84-91` |
| Learner model: skill mastery, evidence per attempt, daily mastery | Postgres `mastery_states`, `skill_evidence`, `mastery_daily` | Until deletion | none | `...000007...sql:33-72` |
| Learning sessions, placement plan and summary | Postgres `sessions` | Until deletion | none | `...000004...sql:4-16`; `...000007...sql:7-19` |
| Lesson progress | Postgres `lesson_progress` | Until deletion | none | `...000015_lesson_progress.sql` |
| Weekly reports (text and numbers) and weekly goals | Postgres `weekly_reports`, `goals` | Until deletion | `weekly_report` entitlement; email needs opt-in | `...000010_phase3_reports.sql` |
| Drill packs (item lists for offline use) and offline-uploaded attempts (with the device's own first-pass result) | Postgres `drill_packs`, `offline_attempts` | Until deletion | none | `...000014_phase4_mobile.sql:6-35` |

Transcripts are personal data about what the learner said. They outlive the audio. Counsel should decide whether they need their own retention limit **[question]**.

### 2.4 Consent records

| Data | Where | Kept | Source |
|---|---|---|---|
| One row per consent decision: type, policy version, granted time, revoked time, source (`web`, `ios`, `android`, `support`, `migration`), non-identifying metadata. No IP address, no user-agent string. Append-only: a revoke only sets `revoked_at`. | Postgres `consents` | Until deletion. On deletion a **pseudonymised copy** (types, versions, times, source; no user id, no email) is kept on the deletion job row, with no end date, "for legal defence". | `...000002...sql:43-66`; trigger `:69-88`; `crates/dsar/src/delete.rs:133-153`; `...000012_phase3_dsar.sql:31-35` |

The six consent types and their gates (`crates/domain/src/consent.rs:11-24`, `is_required` `:55-60`):

| Consent | Required? | What it gates in code | Withdrawable in the app? |
|---|---|---|---|
| `terms_of_service` | yes | recorded at sign-up | shown locked on in Account (`web/app/src/auth/Account.tsx:112`) |
| `privacy_policy` | yes | recorded at sign-up | locked on |
| `audio_processing` | yes | recording is refused without it (`crates/core/src/profile.rs:373-379`). Withdrawing it deletes stored recordings. | shown as a switch in Account |
| `audio_storage` | no, off by default | keeps the recording 365 days instead of deleting after scoring (`profile.rs:387-390`) | yes |
| `model_training` | no, off by default | **nothing found in code** (see 2.2) | yes |
| `analytics` | no, off by default | copies events into `analytics_events` (section 2.6) | yes |

Defaults: optional consents start off (`web/app/src/onboarding/OnboardingContext.tsx:29`). Consent copy: `web/app/src/i18n/locales/en.json:99-112`. Policy version recorded: `2026-11-01` (`web/app/src/config.ts:4`).

### 2.5 Sessions, cookies and sign-in state

| Data | Where | Kept | Source |
|---|---|---|---|
| Sign-in session: SHA-256 hash of the session token and of the CSRF token, created/expires/revoked times | Postgres `auth_sessions` | Lives 30 days (`crates/core/src/lib.rs:113`). Expired rows: **no cleanup job found**; deleted on account deletion. | `...000005...sql:8-24` |
| In-flight Google/Apple sign-in: hashed `state`, PKCE verifier, nonce, return path | Postgres `oauth_login_states` | Single use, short life (cookie 600 s, `crates/api-gateway/src/routes/oauth.rs:68`). Unused expired rows: **no cleanup job found**. | `...000005...sql:39-50` |
| Idempotency keys for creating attempts: key, request hash, saved response | Postgres `idempotency_keys` | Replay window 24 hours (`crates/core/src/lib.rs:121`); old rows are overwritten on reuse, no sweep found; deleted on account deletion | `...000005...sql:56-70`; `crates/store/src/repo/idempotency.rs:24-52` |
| Rate limits (login attempts per client address and per email) | Memory of the gateway process only; not written to disk | Lost on restart | `crates/core/src/ratelimit.rs:1-12`; `crates/core/src/auth.rs:258-267`; client address `crates/api-gateway/src/auth.rs:191-230` |

Cookies set by the API (`crates/api-gateway/src/auth.rs:16-18,276-292`):
- `cs_session`: the session token. `HttpOnly`, `SameSite=Lax`, `Path=/`, `Secure` unless `SESSION_COOKIE_SECURE=false`. Lifetime 30 days. Strictly necessary.
- `cs_csrf`: CSRF token. Readable by the page script (not HttpOnly), `SameSite=Lax`, same lifetime. Strictly necessary. The web app also uses its presence to decide whether to ask `/v1/me` (`web/app/src/api/client.ts:9`).
- `cs_oauth_state` (name from `OAUTH_STATE_COOKIE`): only during Google/Apple sign-in, `HttpOnly`, 600 s (`routes/oauth.rs:43,68`).
No advertising or analytics cookies. The web page loads no third-party scripts or fonts (`web/app/index.html`; `web/app/src/styles/app.css:1`).

### 2.6 Analytics, event bus, logs and metrics

| Data | Where | Kept | Gated by | Source |
|---|---|---|---|---|
| Product events (attempt scored with score, mastery updated, session/placement completed, free speech scored, conversation ended, report generated, subscription updated, consent revoked, deletion completed). Ids, scores and times; no audio, no transcript. | `event_outbox` (Postgres, then relayed) | Rows stay after publishing; no sweep found. Rows holding the learner's id are deleted on account deletion. | none (internal) | `...000007...sql:96-108`; `crates/events/src/lib.rs:96-110`; `crates/dsar/src/lib.rs:135` |
| Same events in the NATS JetStream stream | NATS, file storage | **30 days** (`max_age`). Not removed on account deletion; they age out. | none | `crates/events/src/lib.rs:72`; `crates/events/src/nats.rs:105-108` |
| Copy of those events for analytics | Postgres `analytics_events` (stand-in for ClickHouse) | Until deletion. **[GAP]** Turning `analytics` off stops new copies; I found **no code that deletes old `analytics_events` rows on withdrawal**, only on account deletion. | `analytics` active at write time | `crates/store/src/repo/outbox.rs:106-120`; `crates/core/src/pipeline.rs:253-263` |
| Server logs | process stdout (JSON in prod) | **[UNVERIFIED]** retention is a deployment choice. Code logs method, path (no query string), request id and status; some warnings log a user id. The client address is not logged by the request layer. | none | `crates/api-gateway/src/app.rs:266-271`; `crates/telemetry/src/lib.rs:1-20` |
| Traces and metrics | OTLP collector and Prometheus endpoint, only if `OTEL_EXPORTER_OTLP_ENDPOINT` / `METRICS_ADDR` are set | **[UNVERIFIED]** | none | `crates/telemetry/src/lib.rs:4-14` |

### 2.7 Billing

| Data | Where | Kept | Source |
|---|---|---|---|
| Stripe customer id, plan, status, interval, period end, cancel flag, provider subscription id | Postgres `billing_customers`, `subscriptions` | Until deletion | `...000011_phase3_billing.sql:4-26` |
| Daily usage counters (recordings, free-speech seconds, conversation turns) | Postgres `usage_daily` | Until deletion | `...000011...sql:36-42` |
| Processed Stripe webhook ids | Postgres `billing_events` | **Kept after deletion**, unlinked (`user_id` set NULL): an event id, a type and a time. Needed so a replayed Stripe event cannot be applied again. | `crates/dsar/src/lib.rs:127-132`; `crates/dsar/src/delete.rs:249-257` |
| What we send to Stripe: only an opaque user id (`client_reference_id`), plan and interval. No email, no name. Stripe's own hosted page collects payment details and (in practice) an email. | Stripe | By Stripe, under its own terms **[UNVERIFIED]** | `crates/billing/src/stripe.rs:121-129` |

**Billing is test mode only**: `ensure_test_key` accepts only `sk_test_` / `rk_test_` keys (`crates/billing/src/lib.rs:75-84`), and the default API base is a local mock (`lib.rs:44`). Prices in the catalogue are placeholders ("until a person sets them", `lib.rs:86-110`). On deletion we cancel the learner's subscriptions and delete the Stripe customer before local rows go (`crates/billing/src/eraser.rs:56-110`; `crates/dsar/src/delete.rs:209-221`; wired `crates/api-gateway/src/main.rs:419-422`).

Plans (`crates/domain/src/billing.rs:70-84`):
- Free: 30 recordings per day, 180 seconds of free speech per day, 10 conversation turns per day; AI coach and weekly report included. (Placement items do not use the daily allowance: `crates/core/src/attempts.rs:178-184`. Other fixes may still change how failed takes are counted; re-check before publishing.)
- Plus: unlimited recordings, 3,600 seconds of free speech per day, 200 conversation turns per day.
- Reset by the learner's local day (`usage_daily.day` in the learner's time zone, `...000011...sql:35`).
- Checkout and a customer portal (card, cancel) exist (`crates/billing/src/service.rs:169-178`).
Refund, tax and trial rules: not in code **[UNVERIFIED]**.

### 2.8 Notifications and email

| Data | Where | Kept | Gated by | Source |
|---|---|---|---|---|
| Web Push subscription: endpoint URL and the encryption keys (`p256dh`, `auth`); platform; locale; time zone | Postgres `devices` | Until deletion | the learner turns on reminders | `...000014...sql:39-52`; sender `crates/core/src/push.rs` |
| APNs / FCM device tokens (iOS, Android) | same table | Until deletion | same | `...000014...sql:39-52`. The APNs and FCM senders are **not implemented** ("ports whose real senders need Apple and Google accounts", `crates/core/src/push.rs:5`; `crates/api-gateway/src/main.rs:310-311`). |
| Reminder preference (on/off, local time) and a log of reminders sent (one per day) | Postgres `reminder_prefs`, `reminder_log` | Until deletion | off by default | `...000014...sql:57-71` |
| Weekly progress email | built by `crates/reports/src/email.rs`; sent only if opted in (`notify_weekly_report_email`, default false) | n/a | opt-in | `crates/core/src/reports.rs:426-446`. **The gateway sets no email sender** (no `SMTP_URL` handling in any Rust file; `.env.example` says "local Mailpit only"), so no email is sent by this code today. **[UNVERIFIED]** for production. |
| Push contact for Web Push services: `WEB_PUSH_VAPID_SUBJECT` | config | n/a | n/a | `crates/api-gateway/src/config.rs:179` |

## 3. Who processes the data (processors and recipients)

| Service | What it receives | Local or third party | Source |
|---|---|---|---|
| S3-compatible object storage (`S3_ENDPOINT`) | Recordings, partner voice files, export archives (`dsar/{user_id}/{job_id}.zip`) | Whoever the operator chooses. Dev: a local server on 127.0.0.1:8333. **[UNVERIFIED]** for production (provider, region). | `crates/api-gateway/src/config.rs:21-24`; `crates/dsar/src/export.rs:41` |
| PostgreSQL | All tables above | Operator's choice **[UNVERIFIED]** for production | `DATABASE_URL`, `crates/api-gateway/src/config.rs:11` |
| NATS JetStream (`NATS_URL`) | Event messages (ids, scores) | Operator's choice; in-process bus if unset | `crates/events/src/lib.rs:5-8` |
| Scoring service (gRPC, `SCORING_GRPC_ADDR`) | The recording, for pronunciation scoring | Our own service. Default `127.0.0.1:50051`. | `crates/api-gateway/src/config.rs:93` |
| Speech recognition | The recording | **Local**: Whisper through whisper.cpp. The only ASR options are `whisper`, `fake`, `off`; there is no paid-provider option. | `crates/asr/src/lib.rs:160-185`; `crates/asr/src/whisper.rs:1-20` |
| Voice for the AI partner | Text of the partner's line | **Local**: Kokoro (or `fake`/`off`). No paid-provider option in code. (`TTS_API_KEY` appears in `.env.example` but no Rust code reads it.) | `crates/tts/src/lib.rs:155-170`; `.env.example:115` |
| AI coach, conversation partner, weekly report text | Scores, words, L1, level, UI language; for the partner also the scenario and this conversation's turn texts. **No audio, names or email.** | **Local Ollama (`qwen2.5:3b`) by default.** **Anthropic Claude (paid, a third party in the US [UNVERIFIED]) only if an operator sets `LLM_PROVIDER=claude` plus `LLM_API_KEY` and `LLM_MODEL`.** The code comments say this needs Richard's approval. | `crates/llm/src/lib.rs:1-8,427-452`; `crates/llm/src/claude.rs:1-15`; `crates/conversation/src/lib.rs:8-14`; `crates/reports/src/writer.rs:76-90`; `.env.example:109-114` |
| Stripe | Opaque user id, plan, interval; learner enters payment details on Stripe's page | Third party. Test mode only today. | section 2.7 |
| Google / Apple sign-in | Standard OpenID Connect exchange | Third party, only if the learner chooses it | `crates/api-gateway/src/config.rs:107-165` |
| Web Push services (browser vendors' push servers) | Encrypted reminder payload to the learner's push endpoint | Third party chosen by the learner's browser. Allowed endpoint hosts are restricted. | `crates/core/src/push.rs:171-180` |
| APNs / FCM | not implemented | n/a | see 2.8 |
| Email | not implemented in the gateway | n/a | see 2.8 |
| Observability collector | traces, metrics if configured | **[UNVERIFIED]** | section 2.6 |

International transfers: the code does not say where any service runs. **[UNVERIFIED]**, business decision.

## 4. Data on the learner's own device

Web app (`web/app/src`):

| Name | Kind | Holds | Cleared | Source |
|---|---|---|---|---|
| `cs_ui_locale` | localStorage | chosen UI language | by the learner or browser | `i18n/i18n.ts:17,74` |
| `clearspeak.strictness`, `clearspeak.strictness.synced` | localStorage | scoring strictness choice | not on logout | `results/strictness.ts:6-8` |
| `cs.reminders` | localStorage | reminder choice | on turning reminders off | `reminders/reminders.ts:3,12-20` |
| `cs_streak_seen` | localStorage | which streak banners were shown, with the day | not on logout | `streak/streakSeen.ts:12` |
| `cs.micChecked` | localStorage | "microphone checked" flag | not on logout | `onboarding/MicCheckStep.tsx:23,99` |
| `cs.onboarding` | sessionStorage | sign-up answers: email, display name, language, goal, accent, optional consents, 18+ tick. **Not the password** (kept in memory only). | when the tab closes, and on finishing sign-up | `onboarding/OnboardingContext.tsx:8-30,61-78` |
| `cs.prevTake` | sessionStorage | scores and verdicts of the previous take of an item | when the tab closes | `results/previousTake.ts:19` |
| `cs_placement_id` | sessionStorage | id of the running placement | when the tab closes | `session/Placement.tsx:18` |
| IndexedDB `clearspeak-offline`: stores `pack`, `audio`, `queue` | IndexedDB | downloaded practice items and their audio; **recordings made offline** and their results until uploaded | queue entry removed after upload (`offline/queue.ts:47-50`); pack cleared by the app (`offline/packCache.ts:84-85`). **[GAP]** logout (`auth/AuthContext.tsx:100-110`) does not clear it. | `offline/idb.ts:4-16`; `offline/queue.ts:27-45` |
| Service-worker cache `cs-shell-v1` | Cache Storage | app shell: page, manifest, icons, static files. Never `/v1/` API responses. | replaced on a new version | `web/app/public/sw.js:1-5,66-100` |
| Push handler | service worker | shows a notification; no data stored | n/a | `web/app/public/sw.js:40-56` |

The service worker is registered in production builds and in development only with `VITE_ENABLE_SW=1` (`web/app/src/offline/registerSw.ts:1-4`).

Mobile apps: the repo has a mobile-core crate and a guide (`docs/mobile-core.md`). Native storage is not inventoried here. **[UNVERIFIED]**.

## 5. Rights the app implements

| Right | How | Source |
|---|---|---|
| See your data (export) | Account, Your data: request an export. A background job zips every table in the export list (`data/<table>.json`) plus the learner's audio files. Needs the password (or a sign-in within the last 10 minutes for accounts without one). The download link works **24 hours**, each download URL for 5 minutes; then the archive is deleted. | `crates/dsar/src/lib.rs:48-79`; `crates/domain/src/dsar.rs:10`; expiry `crates/dsar/src/export.rs:134`, `crates/dsar/src/worker.rs:193-215`; URL TTL `crates/dsar/src/lib.rs:40`; reauth `crates/core/src/dsar.rs:3-4,19-20,150-180`; page `web/app/src/privacy/PrivacyPage.tsx` |
| Not exported | `auth_sessions` (hashes only) and `idempotency_keys` (replay cache of data already in the export). Password hash is redacted. | `crates/dsar/src/lib.rs:80-91`, redaction `crates/dsar/src/export.rs:21` |
| Delete my account | Account, Your data: request deletion. Sessions end at once. **7-day grace period** during which the learner can sign back in (password or Google/Apple) and cancel. After that the worker deletes, in order: every audio object and export archive; the Stripe customer and subscriptions; then rows from every table in the delete list; then verifies nothing is left. | `crates/domain/src/dsar.rs:8`; `crates/dsar/src/delete.rs:125-262`; `crates/dsar/src/lib.rs:95-130`; grace sign-in `crates/api-gateway` `AuthedAllowPending` (notes: `qa/trial-runs/2026-12-01/fixes/privacy.md`, `misc.md`) |
| What stays after deletion | (1) the pseudonymised consent evidence on the job row, no end date; (2) the deletion job record with a salted hash of the user id (`user_id_hash`), no user id; (3) Stripe webhook ledger rows with no user link; (4) NATS messages up to 30 days; (5) whatever Stripe keeps under its own rules; (6) backups of Postgres and S3 **[UNVERIFIED]**. | `...000012_phase3_dsar.sql:1-8,31-35`; `crates/dsar/src/lib.rs:127-132`; `crates/events/src/lib.rs:72` |
| Withdraw consent | Account switches for `audio_processing`, `audio_storage`, `model_training`, `analytics` (see 2.4). Effects: see 2.2 and 2.6. | `web/app/src/auth/Account.tsx:44-52,109-119`; `crates/core/src/profile.rs:300-360` |
| Correct your data | Edit profile fields in Account (`PATCH /v1/me`: name, L1, accent, level, goals, language, time zone, country, strictness, email-report opt-in). The email address is not in the editable field list, so it cannot be changed in the app. | `crates/core/src/profile.rs:16-29` |
| Object, restrict, complain, portability in a structured format | The export is JSON in a zip (`manifest.json`, `data/<table>.json`) (`crates/dsar/src/export.rs:3,106,122`). No separate objection or restriction flow exists in code. A support contact is a business item. |

## 6. Items that need a person to decide or confirm

1. Whether any model-training use exists or is planned (`model_training` does nothing in code today).
2. Whether to delete `analytics_events` when `analytics` is withdrawn (not done today).
3. Retention limits for transcripts, conversation text and scores (none today: until deletion).
4. Cleanup jobs for expired `auth_sessions`, `oauth_login_states`, old `idempotency_keys`, published `event_outbox` rows (none found).
5. Logout does not clear the offline IndexedDB store on a shared device.
6. Production hosting, regions, backups, log retention, email provider, and whether Claude is ever enabled.
7. Age verification beyond a tick box; email verification; password reset.
8. Prices, refunds, taxes, the legal entity and contact details.
