//! Core business logic for Clearspeak.
//!
//! Owns: users, auth sessions, profiles, consents, the item catalogue, the
//! attempt lifecycle (`created -> uploaded -> scoring -> scored | failed`, see
//! [`lifecycle`]) and, from Phase 2, engine-planned sessions ([`sessions`]),
//! the placement diagnostic ([`placement`]), real progress ([`progress`]), the
//! coach stream ([`coach`]) and the event pipeline: a transactional outbox
//! ([`outbox`]) and the consumers that keep the learner model current
//! ([`pipeline`]). Persists through `clearspeak-store`, publishes through
//! `clearspeak-events`, and reaches audio, blob storage, scoring, the feedback
//! composer and the adaptive engine through the traits in [`ports`] and
//! [`engine`].
//!
//! Handlers in `clearspeak-api-gateway` hold no business logic: they parse
//! requests, call a method on [`Core`], and render the result.

#![forbid(unsafe_code)]

pub mod attempts;
pub mod auth;
pub mod coach;
pub mod engine;
pub mod error;
pub mod fakes;
pub mod items;
pub mod lifecycle;
pub mod oidc;
pub mod outbox;
pub mod pipeline;
pub mod placement;
pub mod ports;
pub mod profile;
pub mod progress;
pub mod ratelimit;
pub mod security;
pub mod sessions;
pub mod validate;
pub mod views;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use clearspeak_events::EventPublisher;
use clearspeak_llm::Coach;
use clearspeak_store::PgPool;
use tokio::sync::{Notify, Semaphore};

pub use error::{CoreError, CoreResult, ErrorCode, FieldError};

use engine::{BankCache, Engine};
use ports::{AttemptNotifier, AudioNormaliser, BlobStore, FeedbackComposer, Scorer};
use ratelimit::RateLimiter;

/// Tunables. Defaults follow the spec and the security policy.
#[derive(Debug, Clone)]
pub struct CoreConfig {
    /// Session lifetime (30 days).
    pub session_ttl: Duration,
    /// Hard limit on one scoring call (1.5 s, the Phase 1 budget).
    pub scoring_timeout: Duration,
    /// Upload size limit (2 MiB).
    pub max_audio_bytes: u64,
    /// Presigned upload lifetime.
    pub upload_url_ttl: Duration,
    /// Presigned reference-audio lifetime.
    pub reference_url_ttl: Duration,
    /// Default audio retention in days (30).
    pub audio_retention_days: i32,
    /// Retention with `audio_storage` consent in days (365).
    pub audio_storage_retention_days: i32,
    /// UI language for feedback until profiles carry one.
    pub ui_lang: String,
    /// Idempotency-Key replay window in hours (24).
    pub idempotency_window_hours: i32,
    /// Attempts left in `created` longer than this have their audio removed (1 hour).
    pub abandoned_attempt_ttl: Duration,
    /// Coach calls running at once (the local LLM is slow; the rest queue).
    pub coach_concurrency: usize,
}

impl Default for CoreConfig {
    fn default() -> Self {
        CoreConfig {
            session_ttl: Duration::from_secs(30 * 24 * 3600),
            scoring_timeout: Duration::from_millis(1500),
            max_audio_bytes: 2 * 1024 * 1024,
            upload_url_ttl: Duration::from_secs(300),
            reference_url_ttl: Duration::from_secs(900),
            audio_retention_days: 30,
            audio_storage_retention_days: 365,
            ui_lang: "en".to_owned(),
            idempotency_window_hours: 24,
            abandoned_attempt_ttl: Duration::from_secs(3600),
            coach_concurrency: 2,
        }
    }
}

/// Per-process rate limiters.
#[derive(Debug)]
pub struct Limiters {
    /// Failed logins per account (10 / 15 min).
    pub login_account: RateLimiter,
    /// Login attempts per client (30 / 15 min).
    pub login_client: RateLimiter,
    /// Registrations per client (10 / hour).
    pub register_client: RateLimiter,
    /// Attempts per user (60 / min).
    pub attempts_user: RateLimiter,
}

impl Default for Limiters {
    fn default() -> Self {
        Limiters {
            login_account: RateLimiter::new(10, Duration::from_secs(900)),
            login_client: RateLimiter::new(30, Duration::from_secs(900)),
            register_client: RateLimiter::new(10, Duration::from_secs(3600)),
            attempts_user: RateLimiter::new(60, Duration::from_secs(60)),
        }
    }
}

/// The dependencies a [`Core`] is built from.
pub struct CoreDeps {
    /// Postgres.
    pub pool: PgPool,
    /// Object storage for learner recordings (`S3_BUCKET_AUDIO`).
    pub blobs: Arc<dyn BlobStore>,
    /// Object storage for reference audio (`S3_BUCKET_REFERENCE`).
    pub reference_blobs: Arc<dyn BlobStore>,
    /// Audio decode + normalise.
    pub audio: Arc<dyn AudioNormaliser>,
    /// Scoring service.
    pub scorer: Arc<dyn Scorer>,
    /// Feedback composer.
    pub feedback: Arc<dyn FeedbackComposer>,
    /// WebSocket hub.
    pub notifier: Arc<dyn AttemptNotifier>,
    /// Event bus: the outbox relay publishes here (JetStream or the in-process bus).
    pub events: Arc<dyn EventPublisher>,
    /// The adaptive engine.
    pub engine: Arc<dyn Engine>,
    /// The LLM coach (`None` = coach off: no `coach.*` messages).
    pub coach: Option<Arc<Coach>>,
    /// Configured OIDC providers by name (`google`, later `apple`).
    pub oidc: HashMap<String, oidc::OidcClient>,
    /// Tunables.
    pub config: CoreConfig,
    /// Rate limiters.
    pub limiters: Limiters,
}

/// The application core. Share it as `Arc<Core>`.
pub struct Core {
    pub(crate) pool: PgPool,
    pub(crate) blobs: Arc<dyn BlobStore>,
    pub(crate) reference_blobs: Arc<dyn BlobStore>,
    pub(crate) audio: Arc<dyn AudioNormaliser>,
    pub(crate) scorer: Arc<dyn Scorer>,
    pub(crate) feedback: Arc<dyn FeedbackComposer>,
    pub(crate) notifier: Arc<dyn AttemptNotifier>,
    pub(crate) events: Arc<dyn EventPublisher>,
    pub(crate) engine: Arc<dyn Engine>,
    pub(crate) coach: Option<Arc<Coach>>,
    pub(crate) coach_slots: Semaphore,
    pub(crate) bank: BankCache,
    pub(crate) outbox_kick: Arc<Notify>,
    pub(crate) oidc: HashMap<String, oidc::OidcClient>,
    pub(crate) cfg: CoreConfig,
    pub(crate) limits: Limiters,
}

impl Core {
    /// Build the core.
    pub fn new(d: CoreDeps) -> Arc<Self> {
        Arc::new(Core {
            pool: d.pool,
            blobs: d.blobs,
            reference_blobs: d.reference_blobs,
            audio: d.audio,
            scorer: d.scorer,
            feedback: d.feedback,
            notifier: d.notifier,
            events: d.events,
            engine: d.engine,
            coach: d.coach,
            coach_slots: Semaphore::new(d.config.coach_concurrency.max(1)),
            bank: BankCache::default(),
            outbox_kick: Arc::new(Notify::new()),
            oidc: d.oidc,
            cfg: d.config,
            limits: d.limiters,
        })
    }

    /// The pool (health checks and tests).
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// The configuration.
    pub fn config(&self) -> &CoreConfig {
        &self.cfg
    }

    /// Publish an event outside a transaction: write it to the outbox and flush.
    /// Failures are logged (never propagated); the relay retries.
    pub(crate) async fn publish(&self, ev: clearspeak_events::Event) {
        if let Err(e) = outbox::enqueue(&self.pool, &ev).await {
            tracing::warn!(error = %e, "event enqueue failed");
            return;
        }
        self.flush_outbox_logged().await;
    }
}
