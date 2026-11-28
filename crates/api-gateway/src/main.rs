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
use clearspeak_api_gateway::adapters::{AudioAdapter, BlobAdapter, EngineFeedback, GrpcScorer};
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
use tracing_subscriber::EnvFilter;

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
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info")),
        )
        .json()
        .init();

    let cmd = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "serve".to_owned());
    let cfg = GatewayConfig::from_env()?;
    let pool = clearspeak_store::connect(&cfg.database_url, 20).await?;
    clearspeak_store::migrate(&pool).await?;
    tracing::info!("migrations applied");
    match cmd.as_str() {
        "migrate" => return Ok(()),
        "serve" => {}
        other => anyhow::bail!("unknown command {other:?} (serve | migrate)"),
    }

    let hub = Arc::new(WsHub::default());
    let blobs = blob_store(cfg.audio_bucket.as_deref(), "audio").await?;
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
            ..CoreConfig::default()
        },
        limiters: Limiters::default(),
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
