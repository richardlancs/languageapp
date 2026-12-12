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
pub mod billing;
pub mod coach;
pub mod conversation;
pub mod courses;
pub mod devices;
pub mod drillpack;
pub mod dsar;
pub mod engine;
pub mod error;
pub mod fakes;
pub mod freespeech;
pub mod items;
pub mod lifecycle;
pub mod offline;
pub mod oidc;
pub mod outbox;
pub mod pipeline;
pub mod placement;
pub mod ports;
pub mod profile;
pub mod progress;
pub mod push;
pub mod ratelimit;
pub mod reminders;
pub mod reports;
pub mod security;
pub mod sessions;
pub mod ui_events;
pub mod validate;
pub mod views;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use clearspeak_events::EventPublisher;
use clearspeak_llm::Coach;
use clearspeak_store::PgPool;
use tokio::sync::{Notify, Semaphore};

pub use error::{CoreError, CoreResult, ErrorCode, FieldError, QuotaDetail};

use engine::{BankCache, Engine};
use ports::{
    AttemptNotifier, AudioNormaliser, BlobStore, FeedbackComposer, FreeSpeechService, Scorer,
};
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
    /// Hard limit on scoring one uploaded free-speech answer (Phase 3).
    pub free_speech_timeout: Duration,
    /// Time allowed for the final result after end of speech on a stream (Phase 3).
    pub stream_final_timeout: Duration,
    /// Hard limit on one partner reply (Phase 3).
    pub partner_timeout: Duration,
    /// Hard limit on synthesising one partner turn (Phase 3).
    pub tts_timeout: Duration,
    /// Lifetime of the presigned reference-audio URLs in a drill pack (Phase 4).
    pub drill_pack_url_ttl: Duration,
    /// How long after the chosen local time a reminder may still go out (Phase 4).
    pub reminder_window: Duration,
    /// Authored courses (API 1.4): `CONTENT_DIR/courses` in the binary, the copy
    /// compiled into `clearspeak-engine` by default.
    pub courses: Arc<clearspeak_engine::courses::CourseCatalog>,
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
            free_speech_timeout: Duration::from_secs(30),
            stream_final_timeout: Duration::from_secs(15),
            partner_timeout: Duration::from_secs(20),
            tts_timeout: Duration::from_secs(20),
            drill_pack_url_ttl: Duration::from_secs(3600),
            reminder_window: Duration::from_secs(3 * 3600),
            courses: Arc::new(clearspeak_engine::courses::CourseCatalog::builtin()),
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

/// Phase 3 dependencies. [`Default`] wires the deterministic fakes (tests, local dev
/// without the feature services): fake free speech, in-memory billing and DSAR, the
/// fake partner and fake TTS, no scenarios and no payment provider.
pub struct Phase3Deps {
    /// Free-speech scoring (gRPC `clearspeak.freespeech.v1`).
    pub free_speech: Arc<dyn FreeSpeechService>,
    /// Hosted checkout and portal (Stripe test mode or stripe-mock; the fake by default).
    pub payments: Arc<dyn clearspeak_billing::PaymentProvider>,
    /// Whether a real payment provider is configured (`PublicConfig.billing`).
    pub billing_configured: bool,
    /// `STRIPE_WEBHOOK_SECRET` (empty = every webhook is refused).
    pub webhook_secret: String,
    /// Mail transport for weekly reports (`None` = no email).
    pub email: Option<Arc<dyn clearspeak_reports::EmailSender>>,
    /// Weekly report narrative writer (template by default).
    pub report_writer: Arc<dyn clearspeak_reports::ReportWriter>,
    /// Export and deletion jobs (`None` = a service over an in-memory archive store,
    /// for tests and local dev).
    pub dsar: Option<Arc<clearspeak_dsar::DsarService>>,
    /// Conversation partner.
    pub partner: Arc<dyn clearspeak_conversation::ConversationProvider>,
    /// Partner speech (`None` = TTS off: partner turns have text only).
    pub tts: Option<Arc<dyn clearspeak_tts::Tts>>,
    /// Conversation scenarios.
    pub scenarios: clearspeak_conversation::ScenarioBank,
    /// Plan catalogue (`clearspeak_billing::catalogue_from_env` in the binary).
    pub plans: Vec<clearspeak_domain::Plan>,
}

impl Default for Phase3Deps {
    fn default() -> Self {
        Phase3Deps {
            free_speech: Arc::new(fakes::FakeFreeSpeech::default()),
            payments: Arc::new(clearspeak_billing::FakePaymentProvider),
            billing_configured: false,
            webhook_secret: String::new(),
            email: None,
            report_writer: Arc::new(clearspeak_reports::TemplateWriter),
            dsar: None,
            partner: Arc::new(clearspeak_conversation::FakePartner),
            tts: Some(Arc::new(clearspeak_tts::FakeTts)),
            scenarios: clearspeak_conversation::ScenarioBank::new(Vec::new()),
            plans: clearspeak_billing::catalogue(),
        }
    }
}

/// Phase 4 dependencies. [`Default`]: no push sender is configured (reminders are computed but
/// nothing is delivered), the default Web Push endpoint policy, no VAPID public key.
pub struct Phase4Deps {
    /// Push senders per platform.
    pub push: push::PushHub,
    /// Which Web Push endpoints may be registered.
    pub push_policy: push::PushPolicy,
    /// The VAPID public key browsers subscribe with (`/v1/config`); `None` = Web Push off.
    pub web_push_public_key: Option<String>,
}

impl Default for Phase4Deps {
    fn default() -> Self {
        Phase4Deps {
            push: push::PushHub::unconfigured(),
            push_policy: push::PushPolicy::default(),
            web_push_public_key: None,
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
    /// Phase 3 services.
    pub phase3: Phase3Deps,
    /// Phase 4 services (push).
    pub phase4: Phase4Deps,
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
    pub(crate) p3: Phase3Deps,
    pub(crate) p4: Phase4Deps,
    pub(crate) billing: Arc<clearspeak_billing::BillingService>,
    pub(crate) dsar: Arc<clearspeak_dsar::DsarService>,
}

impl Core {
    /// Build the core.
    pub fn new(d: CoreDeps) -> Arc<Self> {
        let billing = Arc::new(clearspeak_billing::BillingService::new(
            d.pool.clone(),
            d.phase3.payments.clone(),
            d.phase3.webhook_secret.clone(),
            d.phase3.plans.clone(),
        ));
        let dsar = d.phase3.dsar.clone().unwrap_or_else(|| {
            Arc::new(
                clearspeak_dsar::DsarService::new(
                    d.pool.clone(),
                    Arc::new(clearspeak_blobstore::InMemoryBlobStore::new()),
                    clearspeak_dsar::DsarConfig::new("dev-only-dsar-salt-0000")
                        .expect("static salt is long enough"),
                )
                .with_sink(Arc::new(dsar::OutboxSink(d.pool.clone()))),
            )
        });
        Arc::new(Core {
            billing,
            dsar,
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
            p3: d.phase3,
            p4: d.phase4,
        })
    }

    /// The pool (health checks and tests).
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// The billing service (the gateway mounts its webhook route).
    pub fn billing(&self) -> &Arc<clearspeak_billing::BillingService> {
        &self.billing
    }

    /// The audio normaliser (the gateway decodes compressed streams with it).
    pub fn audio(&self) -> &Arc<dyn AudioNormaliser> {
        &self.audio
    }

    /// The DSAR service (the gateway runs its worker).
    pub fn dsar(&self) -> &Arc<clearspeak_dsar::DsarService> {
        &self.dsar
    }

    /// The VAPID public key for browser push subscriptions (`None` = Web Push is off).
    pub fn web_push_public_key(&self) -> Option<&str> {
        self.p4.web_push_public_key.as_deref()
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
