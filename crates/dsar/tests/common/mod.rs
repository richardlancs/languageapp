//! Shared test setup: Postgres `cs3_security`, an in-memory blob store, seeded learners.
#![allow(dead_code, missing_docs)]

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use clearspeak_blobstore::{BlobStore, InMemoryBlobStore, PresignedRequest};
use clearspeak_dsar::{CompletionSink, DsarConfig, DsarError, DsarKind, DsarService};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

pub const SALT: &str = "test-salt-not-a-secret-0123456789";

static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Serialises the tests of one binary (the worker claims every due job in the database)
/// and clears leftover jobs of earlier runs. Hold the guard for the whole test.
pub async fn exclusive(pool: &PgPool) -> tokio::sync::MutexGuard<'static, ()> {
    let g = LOCK.lock().await;
    sqlx::query("DELETE FROM dsar_jobs")
        .execute(pool)
        .await
        .unwrap();
    g
}

pub async fn pool() -> PgPool {
    let url = std::env::var("DSAR_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .unwrap_or_else(|_| "postgres://richardlan@localhost/cs3_security".into());
    let pool = PgPool::connect(&url).await.expect("connect cs3_security");
    sqlx::migrate!("../store/migrations")
        .run(&pool)
        .await
        .expect("migrations");
    pool
}

pub fn service(pool: &PgPool, blobs: Arc<dyn BlobStore>) -> DsarService {
    DsarService::new(pool.clone(), blobs, DsarConfig::new(SALT).unwrap())
}

pub fn mem() -> Arc<InMemoryBlobStore> {
    Arc::new(InMemoryBlobStore::new())
}

/// Records every event.
#[derive(Default)]
pub struct RecordingSink {
    pub events: std::sync::Mutex<Vec<(Uuid, Uuid, DsarKind)>>,
    pub fail_next: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl CompletionSink for RecordingSink {
    async fn completed(
        &self,
        user_id: Uuid,
        job_id: Uuid,
        kind: DsarKind,
        _at: OffsetDateTime,
    ) -> Result<(), DsarError> {
        if self
            .fail_next
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(DsarError::Storage("bus down".into()));
        }
        self.events.lock().unwrap().push((user_id, job_id, kind));
        Ok(())
    }
}

/// Delegates to a store; `fail_deletes` makes the next N deletes fail.
pub struct FlakyBlobs {
    pub inner: Arc<InMemoryBlobStore>,
    pub fail_deletes: std::sync::atomic::AtomicI32,
}

#[async_trait]
impl BlobStore for FlakyBlobs {
    async fn put(&self, key: &str, bytes: Bytes, ct: &str) -> clearspeak_blobstore::Result<()> {
        self.inner.put(key, bytes, ct).await
    }
    async fn get(&self, key: &str) -> clearspeak_blobstore::Result<Bytes> {
        self.inner.get(key).await
    }
    async fn head(&self, key: &str) -> clearspeak_blobstore::Result<Option<u64>> {
        self.inner.head(key).await
    }
    async fn presign_put(
        &self,
        key: &str,
        ct: &str,
        ttl: std::time::Duration,
    ) -> clearspeak_blobstore::Result<PresignedRequest> {
        self.inner.presign_put(key, ct, ttl).await
    }
    async fn presign_get(
        &self,
        key: &str,
        ttl: std::time::Duration,
    ) -> clearspeak_blobstore::Result<String> {
        self.inner.presign_get(key, ttl).await
    }
    #[allow(deprecated, clippy::incompatible_msrv)]
    async fn delete(&self, key: &str) -> clearspeak_blobstore::Result<()> {
        if self
            .fail_deletes
            .fetch_update(
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
                |n| (n > 0).then_some(n - 1),
            )
            .is_ok()
        {
            return Err(clearspeak_blobstore::BlobError::Transport("boom".into()));
        }
        self.inner.delete(key).await
    }
}

pub struct Seeded {
    pub user: Uuid,
    pub email: String,
    pub attempt: Uuid,
    pub prefix: String,
    /// Exact audio key of a conversation turn, when the conversations table exists.
    pub turn_audio: Option<String>,
}

/// One learner with a row in every Phase 1-2 learner table, plus audio and an outbox event.
pub async fn seed_user(pool: &PgPool, blobs: &dyn BlobStore) -> Seeded {
    let user = Uuid::new_v4();
    let attempt = Uuid::new_v4();
    let tag = user.simple().to_string();
    let email = format!("dsar-{tag}@example.test");
    let prefix = format!("audio/{user}/{attempt}/");

    sqlx::query("INSERT INTO users (id, email, password_hash, country_code) VALUES ($1, $2, 'argon2id$SECRET-HASH', 'KR')")
        .bind(user).bind(&email).execute(pool).await.unwrap();
    sqlx::query(
        "INSERT INTO user_profiles (user_id, display_name, l1) VALUES ($1, 'Seed Learner', 'ko')",
    )
    .bind(user)
    .execute(pool)
    .await
    .unwrap();
    for t in ["audio_processing", "model_training"] {
        sqlx::query(
            "INSERT INTO consents (user_id, consent_type, policy_version) VALUES ($1, $2, 'v1')",
        )
        .bind(user)
        .bind(t)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO auth_sessions (user_id, token_hash, csrf_hash, expires_at) VALUES ($1, sha256($2::bytea), sha256($3::bytea), now() + interval '1 day')")
        .bind(user).bind(format!("tok{tag}").into_bytes()).bind(format!("csrf{tag}").into_bytes())
        .execute(pool).await.unwrap();
    sqlx::query(
        "INSERT INTO oauth_identities (user_id, provider, subject) VALUES ($1, 'google', $2)",
    )
    .bind(user)
    .bind(format!("sub-{tag}"))
    .execute(pool)
    .await
    .unwrap();
    let item: Uuid = sqlx::query_scalar(
        "INSERT INTO items (content_id, kind, text, level) VALUES ($1, 'word', 'think', 'A2') RETURNING id",
    )
    .bind(format!("dsar-test-{tag}"))
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO sessions (user_id, kind) VALUES ($1, 'practice')")
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO attempts (id, user_id, item_id, status, audio_key, audio_mime, scored_at) VALUES ($1, $2, $3, 'scored', $4, 'audio/wav', now())")
        .bind(attempt).bind(user).bind(item).bind(&prefix).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO attempt_results (attempt_id, result, overall_score, model_version) VALUES ($1, jsonb_build_object('attempt_id', $1::text, 'overall_0_100', 80, 'model_version', 'm1'), 80, 'm1')")
        .bind(attempt).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO phone_results (attempt_id, user_id, skill_id, word_index, phone_index, expected, recognized, score, gop, confidence) VALUES ($1, $2, 'phone:TH', 0, 0, 'TH', 'S', 40, -2.0, 0.9)")
        .bind(attempt).bind(user).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO mastery_states (user_id, skill_id, state, p_mastery) VALUES ($1, 'phone:TH', jsonb_build_object('skill_id', 'phone:TH'), 0.3)")
        .bind(user).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO skill_evidence (attempt_id, skill_id, user_id, evidence, p_after, observed_at) VALUES ($1, 'phone:TH', $2, '{}', 0.3, now())")
        .bind(attempt).bind(user).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO mastery_daily (user_id, skill_id, day, p_mastery, attempts) VALUES ($1, 'phone:TH', current_date, 0.3, 1)")
        .bind(user).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO attempt_prosody (attempt_id, detail) VALUES ($1, jsonb_build_object('attempt_id', $1::text))")
        .bind(attempt).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO coach_messages (attempt_id, text, source) VALUES ($1, 'Try putting your tongue between your teeth.', 'template')")
        .bind(attempt).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO analytics_events (dedupe_key, subject, user_id, payload) VALUES ($1, 'attempt.scored', $2, '{}')")
        .bind(format!("ae-{tag}")).bind(user).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO idempotency_keys (user_id, key, request_hash, attempt_id) VALUES ($1, $2, sha256('x'::bytea), $3)")
        .bind(user).bind(format!("idem-{tag}")).bind(attempt).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO event_outbox (dedupe_key, subject, payload) VALUES ($1, 'attempt.scored', jsonb_build_object('user_id', $2::text))")
        .bind(format!("ob-{tag}")).bind(user).execute(pool).await.unwrap();

    sqlx::query("INSERT INTO billing_customers (user_id, provider_customer_id) VALUES ($1, $2)")
        .bind(user)
        .bind(format!("cus_{tag}"))
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO subscriptions (user_id, plan_id, status, interval, current_period_end, last_event_at) VALUES ($1, 'plus', 'active', 'month', now() + interval '30 days', now())")
        .bind(user).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO usage_daily (user_id, day, kind, used) VALUES ($1, current_date, 'attempts', 3)")
        .bind(user).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO billing_events (provider_event_id, event_type, user_id) VALUES ($1, 'invoice.paid', $2)")
        .bind(format!("evt_{tag}")).bind(user).execute(pool).await.unwrap();

    blobs
        .put(
            &format!("{prefix}original"),
            Bytes::from_static(b"ORIGINAL-AUDIO"),
            "audio/webm",
        )
        .await
        .unwrap();
    blobs
        .put(
            &format!("{prefix}normalised.wav"),
            Bytes::from_static(b"RIFF-NORMALISED"),
            "audio/wav",
        )
        .await
        .unwrap();
    let mut turn_audio = None;
    let has = |t: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, bool>("SELECT to_regclass($1) IS NOT NULL")
                .bind(t)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    if has("conversations").await {
        let conv: Uuid = sqlx::query_scalar("INSERT INTO conversations (user_id, scenario_id) VALUES ($1, 'cafe-order') RETURNING id")
            .bind(user).fetch_one(pool).await.unwrap();
        let key = format!("conversations/{user}/{conv}/0.wav");
        sqlx::query("INSERT INTO conversation_turns (conversation_id, turn_index, user_id, role, text, audio_key) VALUES ($1, 0, $2, 'partner', 'Hello!', $3)")
            .bind(conv).bind(user).bind(&key).execute(pool).await.unwrap();
        blobs
            .put(&key, Bytes::from_static(b"PARTNER-TTS"), "audio/wav")
            .await
            .unwrap();
        turn_audio = Some(key);
    }
    if has("attempt_free_speech").await {
        sqlx::query("INSERT INTO attempt_free_speech (attempt_id, user_id, task, result, duration_ms, model_version) VALUES ($1, $2, 'open_question', jsonb_build_object('attempt_id', $1::text), 5000, 'm1')")
            .bind(attempt).bind(user).execute(pool).await.unwrap();
    }
    if has("weekly_reports").await {
        sqlx::query("INSERT INTO weekly_reports (user_id, week, report) VALUES ($1, '2026-W48', jsonb_build_object('week', '2026-W48'))")
            .bind(user).execute(pool).await.unwrap();
        sqlx::query("INSERT INTO goals (user_id, week, kind, target) VALUES ($1, '2026-W48', 'active_days', 4)")
            .bind(user).execute(pool).await.unwrap();
    }
    Seeded {
        user,
        email,
        attempt,
        prefix,
        turn_audio,
    }
}

/// Remove rows a failed test left behind (best effort).
pub async fn cleanup(pool: &PgPool, users: &[Uuid]) {
    for u in users {
        let _ = sqlx::query("DELETE FROM event_outbox WHERE payload ->> 'user_id' = $1::text")
            .bind(u)
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM billing_events WHERE user_id = $1")
            .bind(u)
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM dsar_jobs WHERE user_id = $1")
            .bind(u)
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(u)
            .execute(pool)
            .await;
    }
}
