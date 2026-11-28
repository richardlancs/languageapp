//! `api-gateway` binary: reads env, applies migrations, serves HTTP + WebSocket.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use clearspeak_api_gateway::adapters::{GrpcScorer, WavNormaliser};
use clearspeak_api_gateway::ws::WsHub;
use clearspeak_api_gateway::{AppState, GatewayConfig, build_router};
use clearspeak_core::fakes::{MemoryBlobStore, RuleFeedback};
use clearspeak_core::oidc::OidcClient;
use clearspeak_core::{Core, CoreConfig, CoreDeps, Limiters};
use clearspeak_events::LogPublisher;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info")),
        )
        .json()
        .init();

    let cfg = GatewayConfig::from_env()?;
    let pool = clearspeak_store::connect(&cfg.database_url, 20).await?;
    clearspeak_store::migrate(&pool).await?;
    tracing::info!("migrations applied");

    let hub = Arc::new(WsHub::default());
    // TODO(P1-BE-2): swap in the S3 store from clearspeak-blobstore.
    let blobs = Arc::new(MemoryBlobStore::new(cfg.public_base_url.clone()));
    let mut oidc = HashMap::new();
    for p in &cfg.oidc {
        oidc.insert(p.provider.clone(), OidcClient::new(p.clone())?);
        tracing::info!(provider = %p.provider, "oidc provider enabled");
    }
    let core = Core::new(CoreDeps {
        pool,
        blobs: blobs.clone(),
        // TODO(P1-BE-2): swap in clearspeak-audio.
        audio: Arc::new(WavNormaliser::default()),
        scorer: Arc::new(GrpcScorer::new(&cfg.scoring_addr, cfg.scoring_timeout)?),
        // TODO(P1-ENG-1): swap in clearspeak-engine's FeedbackComposer.
        feedback: Arc::new(RuleFeedback),
        notifier: hub.clone(),
        events: Arc::new(LogPublisher),
        oidc,
        config: CoreConfig {
            scoring_timeout: cfg.scoring_timeout,
            ..CoreConfig::default()
        },
        limiters: Limiters::default(),
    });

    let addr: SocketAddr = cfg.bind_addr.parse()?;
    let state = AppState {
        core,
        hub,
        cfg: Arc::new(cfg),
        dev_blobs: Some(blobs),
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
