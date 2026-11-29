# Database schema v1 (P0-BE-1)

**Owner:** backend lead. Source of truth: `crates/store/migrations/*.sql` (sqlx, applied in filename order). This page is the picture; if they disagree, the migrations win and this page is a bug.

Apply locally: `cargo run -p clearspeak-api-gateway -- migrate` (needs `DATABASE_URL`, PostgreSQL 16+). The gateway also applies them on start; `sqlx migrate run --source crates/store/migrations` uses the same `_sqlx_migrations` bookkeeping.

```mermaid
erDiagram
    users ||--o| user_profiles : "has"
    users ||--o{ consents : "grants"
    users ||--o{ sessions : "runs"
    users ||--o{ attempts : "makes"
    users ||--o{ phone_results : "owns (denormalised)"
    users ||--o{ auth_sessions : "signs in"
    users ||--o{ oauth_identities : "links"
    users ||--o{ idempotency_keys : "retries"
    items ||--o{ item_audio : "reference audio"
    items ||--o{ attempts : "practiced in"
    sessions |o--o{ attempts : "groups"
    attempts ||--o| attempt_results : "scored as"
    attempts ||--o{ phone_results : "broken into"

    users {
        uuid id PK
        text email "unique lower(email) where deleted_at is null"
        timestamptz email_verified_at
        text password_hash "argon2id, null for OAuth-only"
        char2 country_code "ISO 3166-1 alpha-2"
        timestamptz age_confirmed_at "18+ attestation"
        timestamptz created_at
        timestamptz updated_at
        timestamptz deleted_at "erasure started"
    }
    user_profiles {
        uuid user_id PK, FK
        text display_name
        l1_code l1 "null only before OAuth onboarding"
        accent target_accent "us | uk"
        cefr_level level "A1..C2"
        text_array goals
        timestamptz created_at
        timestamptz updated_at
    }
    consents {
        uuid id PK
        uuid user_id FK
        text consent_type "6 allowed values"
        text policy_version
        timestamptz granted_at
        timestamptz revoked_at "null = active"
        text source "web | ios | android | support | migration"
        jsonb metadata "no IP, no UA"
    }
    items {
        uuid id PK
        text content_id UK "mp-th-s-0001"
        text kind "minimal_pair | word | phrase | sentence | prompt | perception"
        text text
        text phones "US ARPAbet with stress digits"
        text phones_uk "RP, empty when unknown"
        jsonb meta "target_phonemes, contrast, uk_needs_review, words"
        skill_id_array skills "GIN"
        skill_id primary_skill "must be in skills"
        cefr_level level
        l1_code_array l1_tags "GIN"
        jsonb stress_marks "Phase 2"
        timestamptz retired_at
    }
    auth_sessions {
        uuid id PK
        uuid user_id FK
        bytea token_hash UK "sha256 of cs_session token"
        bytea csrf_hash "sha256 of cs_csrf token"
        timestamptz expires_at
        timestamptz revoked_at
    }
    oauth_identities {
        uuid id PK
        uuid user_id FK
        text provider "google, apple"
        text subject "unique per provider"
    }
    oauth_login_states {
        bytea state_hash PK
        text provider
        text pkce_verifier
        text nonce
        text return_to
        timestamptz expires_at "10 min, single use"
    }
    idempotency_keys {
        uuid user_id PK, FK
        text key PK
        bytea request_hash
        uuid attempt_id
        smallint response_status "null while in progress"
        jsonb response_body
    }
    item_audio {
        uuid id PK
        uuid item_id FK
        accent accent
        text voice
        text storage_key UK
        text mime_type
        int duration_ms
        int sample_rate_hz
        text source "tts | human"
        text qa_status "pending | approved | rejected"
    }
    sessions {
        uuid id PK
        uuid user_id FK
        text kind "practice | review | placement | free_speech | conversation"
        jsonb plan
        timestamptz started_at
        timestamptz ended_at
    }
    attempts {
        uuid id PK "idempotency key"
        uuid user_id FK
        uuid item_id FK "ON DELETE RESTRICT"
        uuid session_id FK "nullable"
        text status "created | uploaded | scoring | scored | failed"
        text audio_key UK "audio/{user_id}/{attempt_id}/"
        text audio_mime
        int audio_duration_ms
        text model_version
        text failure_code
        timestamptz created_at
        timestamptz updated_at
        timestamptz uploaded_at
        timestamptz scored_at
        timestamptz audio_retain_until
        timestamptz audio_deleted_at
    }
    attempt_results {
        uuid attempt_id PK, FK
        jsonb result "full ScoringResult"
        smallint overall_score "= result.overall_0_100"
        text model_version "= result.model_version"
        timestamptz created_at
    }
    phone_results {
        bigint id PK
        uuid attempt_id FK
        uuid user_id FK
        skill_id skill_id
        smallint word_index
        smallint phone_index
        arpabet_phone expected
        arpabet_phone recognized "null = deletion"
        smallint score
        real gop
        real confidence
        text error "substitution | deletion | insertion | distortion | null"
    }
```

## Domain types (migration 0001)

| Domain | Rule |
|---|---|
| `arpabet_phone` | One of the 39 CMU ARPAbet phones, no stress digit (matches `clearspeak_domain::Phoneme` and `content/phonemes.json`) |
| `skill_id` | `phone:<P>[@ctx]`, `contrast:<A>-<B>`, `stress:<name>`, `rhythm:<name>` |
| `cefr_level` | `A1` .. `C2` |
| `l1_code` | lowercase ISO 639 code, 2 or 3 letters |
| `accent` | `us` or `uk` |

## Indexes

| Index | Purpose |
|---|---|
| `attempts_user_created_idx (user_id, created_at)` | History and progress per learner (brief requirement) |
| `phone_results_user_skill_idx (user_id, skill_id)` | Per-skill analytics and learner model (brief requirement) |
| `users_email_live_key unique (lower(email)) where deleted_at is null` | Login lookup, one live account per email |
| `consents_active_key unique (user_id, consent_type) where revoked_at is null` | At most one active grant per type |
| `consents_type_revoked_idx (consent_type, revoked_at)` | Consent-filtered exports, e.g. who allows `model_training` |
| `items_skills_gin`, `items_l1_tags_gin` | `GET /v1/items?skill=` and L1 filtering |
| `items_kind_level_idx (kind, level) where retired_at is null` | `GET /v1/items?type=&level=` |
| `attempts_in_flight_idx (updated_at) where status in (uploaded, scoring)` | Sweeper for stuck attempts |
| `attempts_audio_retention_idx (audio_retain_until) where audio present` | Retention deletion job |

## Rules enforced in the database

- **Consents are append-only.** A trigger rejects every `UPDATE` except setting `revoked_at` once on an active row. Re-granting inserts a new row. `revoked_at >= granted_at`.
- **Attempt status** is one of the five lifecycle states; `scored` needs `scored_at`, `failed` needs `failure_code`. Transition order is enforced in code (`AttemptStatus::can_transition_to`), not in SQL.
- **`attempt_results`** must agree with its JSON: `result.attempt_id`, `result.overall_0_100` and `result.model_version` equal the extracted columns.
- **Deleting a user** cascades to profile, consents, sessions, attempts, results and phone rows. Audio objects in storage are deleted by the erasure job first (`audio_deleted_at` records it).
- **Items are never deleted** once attempted (`ON DELETE RESTRICT`); set `retired_at` instead.

## Phase 1 additions

- **Migration 0005 (P1-BE-1, P1-BE-3):** `auth_sessions` (opaque tokens stored only as SHA-256 hashes, in Postgres rather than Redis so revocation survives restarts; the CSRF token hash is bound to the session), `oauth_identities`, `oauth_login_states` (OIDC state, PKCE verifier and nonce, single use, 10 minutes), `idempotency_keys` (24 h replay window for `POST /v1/attempts`), `attempt_results.feedback` (jsonb array of tips), and `user_profiles.l1` becomes nullable for OAuth sign-ups before onboarding.
- **Migration 0006:** `items.phones_uk` (RP transcription) and `items.meta` (jsonb: `target_phonemes`, `contrast` for minimal pairs, `uk_needs_review`, `words` with per-word US/UK phones). Written by `clearspeak-seed`; `words` is also sent to scoring as expected pronunciations.

## API 1.4 additions (courses)

**Migration 0015 `lesson_progress`:** a learner's course lessons. Courses and lessons are content (`content/courses/*.yaml`) or generated per learner (`for-you`), so their IDs are text, not foreign keys.

| Column | Type | Notes |
|---|---|---|
| `user_id` | `uuid` FK `users`, `ON DELETE CASCADE` | Part of the primary key |
| `course_id` | `text` | `^[a-z0-9]+(-[a-z0-9]+)*$`, at most 64 chars |
| `lesson_id` | `text` | `<course_id>-<n>`, at most 80 chars; primary key `(user_id, lesson_id)` |
| `status` | `text` | `in_progress` or `completed`; `locked` and `available` are derived, never stored |
| `best_score` | `smallint` | Best mean overall score of a run, 0-100, nullable |
| `attempts` | `integer` | Times the lesson was started |
| `completed_at` | `timestamptz` | First completion; set exactly when `status = 'completed'` (CHECK) |
| `created_at`, `updated_at` | `timestamptz` | `updated_at` (trigger) is the course's `last_activity_at` |

- Index `lesson_progress_user_course_idx (user_id, course_id)`.
- A row is inserted (`in_progress`) when a lesson starts and updated when its session ends. The lesson is completed when every planned item was answered (scored or skipped) and at least one was scored. A completed lesson stays completed on replay, and `best_score` keeps the maximum.
- Practice-word weakness has no table: it is computed at read time from `attempts`, `attempt_results` and `phone_results` (last 180 days, at most 2000 attempts, one statement).
- `lesson_progress` is in the DSAR export and deletion lists (`crates/dsar`).

## Not in v1 (by design)

- Mastery state, `training_exports`, billing tables: Phase 2 / Phase 3 migrations.
- Enforcing `age_confirmed_at IS NOT NULL` before attempts: application rule in `core`.
