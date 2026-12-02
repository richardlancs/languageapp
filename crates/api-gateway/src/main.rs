//! `api-gateway` binary.
//!
//! - `api-gateway` (or `api-gateway serve`): apply migrations, then serve HTTP + WebSocket.
//! - `api-gateway migrate`: apply migrations and exit (used by `scripts/dev.sh`).
//!
//! Env: see `.env.example` and [`clearspeak_api_gateway::GatewayConfig`]. Phase 2:
//! `NATS_URL` (JetStream; empty = in-process bus), `LLM_PROVIDER` (`off` turns the
//! coach off; default local Ollama), `CONTENT_DIR` (skill table for the engine).

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use clearspeak_api_gateway::adapters::{
    AudioAdapter, BlobAdapter, EngineFeedback, GrpcFreeSpeech, GrpcScorer, SharedBlob, StripeEraser,
};
use clearspeak_api_gateway::ws::WsHub;
use clearspeak_api_gateway::{AppState, GatewayConfig, build_router};
use clearspeak_blobstore::{BlobStore as _, InMemoryBlobStore, S3BlobStore, S3Config};
use clearspeak_core::engine::{RealEngine, load_skill_table};
use clearspeak_core::oidc::OidcClient;
use clearspeak_core::pipeline::{AnalyticsSink, LearnerConsumer};
use clearspeak_core::ports::BlobStore;
use clearspeak_core::{Core, CoreConfig, CoreDeps, Limiters};
use clearspeak_events::bus::InProcessBus;
use clearspeak_events::nats::{Layout, NatsBus};
use clearspeak_events::{EventHandler, EventPublisher, jetstream};
use clearspeak_llm::{Coach, CoachConfig};

async fn raw_blob_store(
    bucket: Option<&str>,
    what: &str,
) -> anyhow::Result<Arc<dyn clearspeak_blobstore::BlobStore>> {
    match (
        std::env::var("S3_ENDPOINT").ok().filter(|v| !v.is_empty()),
        bucket,
    ) {
        (Some(_), Some(bucket)) => {
            let store = S3BlobStore::new(&S3Config::from_env()?, bucket)?;
            store
                .ensure_bucket()
                .await
                .with_context(|| format!("S3 bucket {bucket}"))?;
            tracing::info!(bucket, what, "using S3 bucket");
            Ok(Arc::new(store))
        }
        _ => {
            tracing::warn!(
                what,
                "S3_ENDPOINT or bucket unset: using an in-memory store"
            );
            Ok(Arc::new(InMemoryBlobStore::new()))
        }
    }
}

#[allow(dead_code)]
async fn blob_store(bucket: Option<&str>, what: &str) -> anyhow::Result<Arc<dyn BlobStore>> {
    match (
        std::env::var("S3_ENDPOINT").ok().filter(|v| !v.is_empty()),
        bucket,
    ) {
        (Some(_), Some(bucket)) => {
            let store = S3BlobStore::new(&S3Config::from_env()?, bucket)?;
            store
                .ensure_bucket()
                .await
                .with_context(|| format!("S3 bucket {bucket}"))?;
            tracing::info!(bucket, what, "using S3 bucket");
            Ok(Arc::new(BlobAdapter(store)))
        }
        _ => {
            tracing::warn!(
                what,
                "S3_ENDPOINT or bucket unset: using an in-memory store (presigned URLs will not work)"
            );
            Ok(Arc::new(BlobAdapter(InMemoryBlobStore::new())))
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _telemetry = clearspeak_telemetry::init("api-gateway")?;

    let cmd = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "serve".to_owned());
    if cmd == "vapid-keygen" {
        // Prints a fresh Web Push key pair for the environment (no database needed).
        let k = clearspeak_core::push::generate_vapid_keys()?;
        println!("WEB_PUSH_VAPID_PUBLIC_KEY={}", k.public);
        println!("WEB_PUSH_VAPID_PRIVATE_KEY={}", k.private);
        return Ok(());
    }
    let cfg = GatewayConfig::from_env()?;
    let pool = clearspeak_store::connect(&cfg.database_url, 20).await?;
    clearspeak_store::migrate(&pool).await?;
    tracing::info!("migrations applied");
    match cmd.as_str() {
        "migrate" => return Ok(()),
        "serve" => {}
        other => anyhow::bail!("unknown command {other:?} (serve | migrate | vapid-keygen)"),
    }

    let hub = Arc::new(WsHub::default());
    let audio_raw = raw_blob_store(cfg.audio_bucket.as_deref(), "audio").await?;
    let blobs: Arc<dyn BlobStore> = Arc::new(BlobAdapter(SharedBlob(audio_raw.clone())));
    let reference_blobs = blob_store(cfg.reference_bucket.as_deref(), "reference").await?;
    let composer = clearspeak_engine::FeedbackComposer::load(Path::new(&cfg.content_dir))
        .with_context(|| {
            format!(
                "loading feedback content from CONTENT_DIR={}",
                cfg.content_dir
            )
        })?;
    let mut oidc = HashMap::new();
    for p in &cfg.oidc {
        oidc.insert(p.provider.clone(), OidcClient::new(p.clone())?);
        tracing::info!(provider = %p.provider, "oidc provider enabled");
    }
    let skills = load_skill_table(Path::new(&cfg.content_dir));
    tracing::info!(skills = skills.len(), "skill table loaded");
    let courses = match clearspeak_engine::courses::CourseCatalog::load(Path::new(&cfg.content_dir))
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "courses unavailable in CONTENT_DIR, using the built-in catalog");
            clearspeak_engine::courses::CourseCatalog::builtin()
        }
    };
    let unknown_skills = courses.validate(&skills, |_| true);
    if !unknown_skills.is_empty() && !skills.is_empty() {
        tracing::warn!(problems = ?unknown_skills, "courses name skills missing from skills.yaml");
    }
    tracing::info!(courses = courses.courses().len(), "courses loaded");
    let engine = Arc::new(RealEngine::new(
        skills,
        clearspeak_engine::EngineConfig::default(),
    ));
    let coach = clearspeak_llm::provider_from_env().map(|p| {
        tracing::info!(
            provider = p.name(),
            model = p.model(),
            paid = p.is_paid(),
            "coach enabled"
        );
        Arc::new(Coach::new(Some(p), CoachConfig::default()))
    });
    if coach.is_none() {
        tracing::info!("coach off (LLM_PROVIDER)");
    }
    let nats_url = std::env::var(jetstream::ENV_NATS_URL)
        .ok()
        .filter(|v| !v.trim().is_empty());
    let (events, nats, local): (
        Arc<dyn EventPublisher>,
        Option<NatsBus>,
        Option<InProcessBus>,
    ) = match &nats_url {
        Some(url) => {
            let bus = NatsBus::connect(url, Layout::default())
                .await
                .map_err(|e| anyhow::anyhow!("NATS_URL: {e}"))?;
            tracing::info!(stream = jetstream::STREAM, "JetStream connected");
            (Arc::new(bus.clone()), Some(bus), None)
        }
        None => {
            tracing::warn!("NATS_URL unset: events use the in-process bus");
            let bus = InProcessBus::default();
            (Arc::new(bus.clone()), None, Some(bus))
        }
    };
    let pool_for_dsar = pool.clone();
    let core = Core::new(CoreDeps {
        pool,
        blobs,
        reference_blobs,
        audio: Arc::new(AudioAdapter::default()),
        scorer: Arc::new(
            GrpcScorer::new(&cfg.scoring_addr, cfg.scoring_timeout)?
                .with_secret(cfg.scoring_secret.as_deref())?,
        ),
        feedback: Arc::new(EngineFeedback(composer)),
        notifier: hub.clone(),
        events,
        engine,
        coach,
        oidc,
        config: CoreConfig {
            scoring_timeout: cfg.scoring_timeout,
            courses: Arc::new(courses),
            ..CoreConfig::default()
        },
        limiters: Limiters::default(),
        phase3: phase3_deps(&cfg, audio_raw.clone(), pool_for_dsar)?,
        phase4: phase4_deps(&cfg)?,
    });

    if !cfg.retention_sweep.is_zero() {
        let core = core.clone();
        let every = cfg.retention_sweep;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                match core.sweep_retention().await {
                    Ok(s) if s.deleted + s.failed > 0 => {
                        tracing::info!(deleted = s.deleted, failed = s.failed, "retention sweep");
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "retention sweep failed"),
                }
            }
        });
    }
    let handlers: [Arc<dyn EventHandler>; 2] =
        [LearnerConsumer::new(&core), AnalyticsSink::new(&core)];
    for h in handlers {
        match (&nats, &local) {
            (Some(bus), _) => {
                bus.spawn_consumer(h);
            }
            (None, Some(bus)) => bus.register(h),
            (None, None) => {}
        }
    }
    let _relay = core.spawn_outbox_relay(std::time::Duration::from_secs(2));
    // DSAR worker: exports, deletions after the grace period, `dsar.completed`.
    let (_stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    {
        let dsar = core.dsar().clone();
        tokio::spawn(async move {
            dsar.run_forever(std::time::Duration::from_secs(30), stop_rx)
                .await
        });
    }
    // Weekly reports: Mondays 06:00 learner time for the previous ISO week.
    {
        let core = core.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(600));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                match core
                    .run_weekly_reports(time::OffsetDateTime::now_utc())
                    .await
                {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(reports = n, "weekly reports generated"),
                    Err(e) => tracing::warn!(error = %e, "weekly report run failed"),
                }
            }
        });
    }

    // Review reminders: at most one per learner per local day (claimed in the database, so
    // several gateway processes are safe).
    if !cfg.reminder_scan.is_zero() {
        let core = core.clone();
        let every = cfg.reminder_scan;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                match core.run_reminders(time::OffsetDateTime::now_utc()).await {
                    Ok(r) if r.reminded > 0 => {
                        tracing::info!(
                            reminded = r.reminded,
                            delivered = r.delivered,
                            removed = r.removed,
                            "review reminders"
                        );
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "reminder run failed"),
                }
            }
        });
    }

    let addr: SocketAddr = cfg.bind_addr.parse()?;
    let state = AppState {
        core,
        hub,
        cfg: Arc::new(cfg),
        dev_blobs: None,
    };
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "api-gateway listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}

/// Phase 4 services: Web Push when VAPID keys are set. APNs and FCM stay unconfigured until
/// their senders exist (they need Apple and Google accounts).
fn phase4_deps(cfg: &GatewayConfig) -> anyhow::Result<clearspeak_core::Phase4Deps> {
    use clearspeak_core::push::{PushHub, PushSender, WebPush, WebPushConfig};
    let mut d = clearspeak_core::Phase4Deps::default();
    if let Some(w) = &cfg.web_push {
        let sender = WebPush::new(WebPushConfig {
            keys: w.keys.clone(),
            subject: w.subject.clone(),
            policy: w.policy.clone(),
        })?;
        d.web_push_public_key = Some(sender.public_key().to_owned());
        d.push_policy = w.policy.clone();
        let web: Arc<dyn PushSender> = Arc::new(sender);
        d.push = PushHub {
            web,
            ..PushHub::unconfigured()
        };
        tracing::info!("web push enabled");
    } else {
        tracing::info!("web push off (WEB_PUSH_VAPID_PUBLIC_KEY / _PRIVATE_KEY unset)");
    }
    Ok(d)
}

/// Phase 3 services from the environment (see `.env.example`).
fn phase3_deps(
    cfg: &GatewayConfig,
    audio: Arc<dyn clearspeak_blobstore::BlobStore>,
    pool: clearspeak_store::PgPool,
) -> anyhow::Result<clearspeak_core::Phase3Deps> {
    let env = |k: &str| {
        std::env::var(k)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let mut d = clearspeak_core::Phase3Deps::default();
    // Free speech: the scoring service's FreeSpeech gRPC, or the in-process fake.
    match env("ASR_PROVIDER").as_deref() {
        Some("fake") => tracing::warn!("ASR_PROVIDER=fake: free speech uses the in-process fake"),
        _ => {
            d.free_speech = Arc::new(GrpcFreeSpeech::new(
                &cfg.scoring_addr,
                cfg.scoring_secret.as_deref(),
            )?);
        }
    }
    // Scenarios first: the conversation partner needs the bank.
    let scen = Path::new(&cfg.content_dir).join("scenarios");
    if scen.is_dir() {
        match clearspeak_conversation::ScenarioBank::load(&scen) {
            Ok(b) => d.scenarios = b,
            Err(e) => tracing::warn!(error = %e, "scenario bank not loaded"),
        }
    }
    // Conversation partner: `LLM_PROVIDER` (default local Ollama; `fake`/`off` = scripted).
    let bank = Arc::new(d.scenarios.clone());
    match clearspeak_conversation::partner_from_env(bank) {
        Some(p) => {
            tracing::info!(
                provider = p.name(),
                model = p.model(),
                "conversation partner"
            );
            d.partner = p;
        }
        None => tracing::warn!("LLM_PROVIDER off: conversation partner is the scripted fake"),
    }
    // TTS: Kokoro needs the `kokoro` build feature and its model files. Without them the
    // partner's replies are text only. The fake is a test tone, so it runs only when asked
    // for by name: learners must never hear it in place of a voice.
    d.tts = match env(clearspeak_tts::ENV_TTS_PROVIDER).as_deref() {
        Some("off") | Some("none") => None,
        Some("fake") => {
            tracing::warn!("TTS_PROVIDER=fake: partner replies are a test tone, not speech");
            Some(Arc::new(clearspeak_tts::FakeTts))
        }
        Some("kokoro") => Some(real_tts()?),
        // Unset: Kokoro when this binary has it and the files exist, else text only.
        _ if cfg!(feature = "kokoro") => match real_tts() {
            Ok(t) => Some(t),
            Err(e) => {
                tracing::warn!(error = %e, "Kokoro unavailable: partner replies are text only");
                None
            }
        },
        _ => {
            tracing::warn!(
                "built without the `kokoro` feature: partner replies are text only \
                 (build with --features kokoro for a spoken partner)"
            );
            None
        }
    };
    if let Some(t) = &d.tts {
        tracing::info!(
            provider = t.name(),
            model = t.model_version(),
            "partner voice"
        );
    }
    tracing::info!(
        scenarios = d.scenarios.all().count(),
        "conversation scenarios"
    );
    // Billing: Stripe test mode / stripe-mock when a test key is set; otherwise the fake.
    d.plans = clearspeak_billing::catalogue_from_env();
    if env(clearspeak_billing::ENV_STRIPE_SECRET_KEY).is_some() {
        let p = clearspeak_billing::StripeProvider::from_env(d.plans.clone())
            .map_err(|e| anyhow::anyhow!("STRIPE_SECRET_KEY: {e}"))?;
        d.payments = Arc::new(p);
        d.billing_configured = true;
    }
    d.webhook_secret = env(clearspeak_billing::ENV_STRIPE_WEBHOOK_SECRET).unwrap_or_default();
    // DSAR: archives in the audio bucket; erase the Stripe customer before local rows.
    let dsar_cfg = match clearspeak_dsar::DsarConfig::from_env() {
        Ok(c) => c,
        Err(_) => {
            tracing::warn!("DSAR_HASH_SALT unset: using a development salt");
            clearspeak_dsar::DsarConfig::new("dev-only-dsar-salt-0000")
                .map_err(|e| anyhow::anyhow!(e.to_string()))?
        }
    };
    let mut dsar = clearspeak_dsar::DsarService::new(pool.clone(), audio, dsar_cfg)
        .with_sink(Arc::new(clearspeak_core::dsar::OutboxSink(pool)));
    if let Some(key) = env(clearspeak_billing::ENV_STRIPE_SECRET_KEY) {
        let base = env(clearspeak_billing::ENV_STRIPE_API_BASE)
            .unwrap_or_else(|| clearspeak_billing::DEFAULT_STRIPE_API_BASE.to_owned());
        dsar = dsar.with_provider_eraser(Arc::new(StripeEraser::new(&base, &key)?));
    }
    d.dsar = Some(Arc::new(dsar));
    Ok(d)
}

/// Kokoro over the CMUdict at `LEXICON_PATH` (the same file the scoring service loads).
fn real_tts() -> anyhow::Result<Arc<dyn clearspeak_tts::Tts>> {
    let path = std::env::var("LEXICON_PATH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .context("TTS_PROVIDER=kokoro needs LEXICON_PATH (CMUdict)")?;
    let lex = clearspeak_speech::lexicon::Lexicon::load_cmudict(Path::new(&path))
        .map_err(|e| anyhow::anyhow!("LEXICON_PATH: {e}"))?;
    match clearspeak_tts::tts_from_env(Arc::new(lex)) {
        Ok(Some(t)) => Ok(t),
        Ok(None) => anyhow::bail!("TTS off"),
        Err(e) => Err(anyhow::anyhow!("{e}")),
    }
}
