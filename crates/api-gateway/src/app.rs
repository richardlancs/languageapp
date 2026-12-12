//! Router, middleware stack and shared state.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request};
use axum::http::{HeaderName, HeaderValue, Method, header};
use axum::middleware;
use axum::routing::{get, post, put};
use clearspeak_core::Core;
use clearspeak_core::fakes::MemoryBlobStore;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::request_id::{
    MakeRequestId, PropagateRequestIdLayer, RequestId, SetRequestIdLayer,
};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use uuid::Uuid;

use crate::config::GatewayConfig;
use crate::problem::{REQUEST_ID, fill_problem, not_found};
use crate::routes;
use crate::ws::{self, WsHub};

/// Shared state for handlers.
#[derive(Clone)]
pub struct AppState {
    /// Business logic.
    pub core: Arc<Core>,
    /// WebSocket hub (also the core's notifier).
    pub hub: Arc<WsHub>,
    /// Gateway settings.
    pub cfg: Arc<GatewayConfig>,
    /// Test-only: an in-memory store whose presigned PUTs the gateway serves at
    /// `/_dev/blobs/{token}`. The binary always sets `None`.
    pub dev_blobs: Option<Arc<MemoryBlobStore>>,
}

#[derive(Debug, Clone, Copy)]
struct MakeReqId;

impl MakeRequestId for MakeReqId {
    fn make_request_id<B>(&mut self, _: &axum::http::Request<B>) -> Option<RequestId> {
        HeaderValue::from_str(&format!("req_{}", Uuid::new_v4().simple()))
            .ok()
            .map(RequestId::new)
    }
}

/// Body limit: 2 MiB of audio plus multipart overhead.
const BODY_LIMIT: usize = 2 * 1024 * 1024 + 64 * 1024;

/// Build the HTTP router.
pub fn build_router(state: AppState) -> Router {
    let rid = HeaderName::from_static(REQUEST_ID);
    let origins: Vec<HeaderValue> = state
        .cfg
        .allowed_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            HeaderName::from_static(crate::auth::CSRF_HEADER),
            HeaderName::from_static("idempotency-key"),
        ])
        .expose_headers([rid.clone(), header::RETRY_AFTER])
        .max_age(Duration::from_secs(600));

    // Credentials, sessions and profile data must never be cached.
    let no_store = SetResponseHeaderLayer::overriding(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    let sensitive = Router::new()
        .route("/v1/auth/register", post(routes::auth::register))
        .route("/v1/auth/login", post(routes::auth::login))
        .route("/v1/auth/logout", post(routes::auth::logout))
        .route("/v1/auth/oauth/{provider}/start", get(routes::oauth::start))
        .route(
            "/v1/auth/oauth/{provider}/callback",
            get(routes::oauth::callback).post(routes::oauth::callback_post),
        )
        .route("/v1/auth/apple/native", post(routes::mobile::apple_native))
        .route(
            "/v1/me",
            get(routes::me::get_me).patch(routes::me::patch_me),
        )
        .layer(no_store);

    let mut router = Router::new()
        .merge(sensitive)
        .route("/healthz", get(routes::health))
        .route("/v1/config", get(routes::public_config))
        .route("/v1/items", get(routes::items::list))
        .route("/v1/items/{item_id}", get(routes::items::get_one))
        .route("/v1/attempts", post(routes::attempts::create))
        .route(
            "/v1/attempts/batch",
            post(routes::mobile::attempts_batch)
                .layer(DefaultBodyLimit::max(routes::mobile::BATCH_BODY_LIMIT)),
        )
        .route("/v1/drill-packs", get(routes::mobile::drill_pack))
        .route(
            "/v1/devices",
            get(routes::mobile::list_devices).post(routes::mobile::register_device),
        )
        .route(
            "/v1/devices/{device_id}",
            axum::routing::delete(routes::mobile::delete_device),
        )
        .route(
            "/v1/me/reminders",
            get(routes::mobile::get_reminders).put(routes::mobile::put_reminders),
        )
        .route("/v1/attempts/{attempt_id}", get(routes::attempts::get_one))
        .route(
            "/v1/attempts/{attempt_id}/upload-complete",
            post(routes::attempts::upload_complete),
        )
        .route(
            "/v1/attempts/{attempt_id}/prosody",
            get(routes::attempts::prosody),
        )
        .route(
            "/v1/attempts/{attempt_id}/coach",
            get(routes::attempts::coach),
        )
        .route("/v1/sessions", post(routes::sessions::start))
        .route("/v1/sessions/{session_id}", get(routes::sessions::get_one))
        .route(
            "/v1/sessions/{session_id}/next",
            get(routes::sessions::next),
        )
        .route(
            "/v1/sessions/{session_id}/skip",
            post(routes::sessions::skip),
        )
        .route("/v1/sessions/{session_id}/end", post(routes::sessions::end))
        .route("/v1/courses", get(routes::courses::list))
        .route("/v1/courses/{course_id}", get(routes::courses::get_one))
        .route(
            "/v1/lessons/{lesson_id}/start",
            post(routes::courses::start_lesson),
        )
        .route(
            "/v1/me/practice-words",
            get(routes::courses::practice_words),
        )
        .route("/v1/placement", post(routes::placement::start))
        .route(
            "/v1/placement/{placement_id}",
            get(routes::placement::get_one),
        )
        .route(
            "/v1/placement/{placement_id}/answers",
            post(routes::placement::answer),
        )
        .route("/v1/progress/summary", get(routes::progress::summary))
        .route("/v1/progress/skills", get(routes::progress::skills))
        .route(
            "/v1/progress/skills/{skill_id}/history",
            get(routes::progress::history),
        )
        .route("/v1/progress/activity", get(routes::progress::activity))
        .route(
            "/v1/me/recent-attempts",
            get(routes::progress::recent_attempts),
        )
        .route("/v1/events", post(routes::progress::ui_event))
        .route(
            "/v1/attempts/{attempt_id}/free-speech",
            get(routes::phase3::free_speech),
        )
        .route(
            "/v1/progress/intelligibility",
            get(routes::phase3::intelligibility),
        )
        .route("/v1/scenarios", get(routes::phase3::scenarios))
        .route(
            "/v1/conversations",
            post(routes::phase3::start_conversation),
        )
        .route(
            "/v1/conversations/{conversation_id}",
            get(routes::phase3::get_conversation),
        )
        .route(
            "/v1/conversations/{conversation_id}/turns",
            post(routes::phase3::create_turn),
        )
        .route(
            "/v1/conversations/{conversation_id}/turns/{turn_index}/audio",
            get(routes::phase3::turn_audio),
        )
        .route(
            "/v1/conversations/{conversation_id}/end",
            post(routes::phase3::end_conversation),
        )
        .route("/v1/reports/weekly", get(routes::phase3::list_reports))
        .route("/v1/reports/weekly/{week}", get(routes::phase3::get_report))
        .route(
            "/v1/goals/current",
            get(routes::phase3::get_goal).put(routes::phase3::put_goal),
        )
        .route("/v1/plans", get(routes::phase3::plans))
        .route(
            "/v1/billing/entitlements",
            get(routes::phase3::entitlements),
        )
        .route("/v1/billing/checkout", post(routes::phase3::checkout))
        .route("/v1/billing/portal", post(routes::phase3::portal))
        .route("/v1/ws", get(ws::upgrade));
    let privacy = Router::new()
        .route(
            "/v1/me/dsar",
            get(routes::phase3::dsar_list).post(routes::phase3::dsar_create),
        )
        .route("/v1/me/dsar/{job_id}", get(routes::phase3::dsar_get))
        .route(
            "/v1/me/dsar/{job_id}/download",
            get(routes::phase3::dsar_download),
        )
        .route(
            "/v1/me/dsar/{job_id}/cancel",
            post(routes::phase3::dsar_cancel),
        )
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ));
    router = router.merge(privacy);
    if state.dev_blobs.is_some() {
        router = router.route("/_dev/blobs/{token}", put(routes::dev_blob_put));
    }
    // Server-to-server webhook: signature auth only, its own small body limit, no CORS,
    // no cookie or CSRF extractor (security review F-06).
    let webhook = Router::new()
        .route(
            "/v1/billing/webhooks/stripe",
            post(routes::phase3::stripe_webhook),
        )
        .layer(DefaultBodyLimit::max(WEBHOOK_BODY_LIMIT))
        .layer(middleware::from_fn(fill_problem))
        .layer(SetRequestIdLayer::new(
            HeaderName::from_static(REQUEST_ID),
            MakeReqId,
        ))
        .with_state(state.clone());
    router
        .fallback(not_found)
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(cors)
        .layer(PropagateRequestIdLayer::new(rid.clone()))
        .layer(TraceLayer::new_for_http().make_span_with(|req: &Request| {
            let id = req.headers().get(REQUEST_ID).and_then(|v| v.to_str().ok()).unwrap_or("-");
            // Path only: query strings can carry OAuth codes.
            tracing::info_span!("request", method = %req.method(), path = %req.uri().path(), request_id = %id)
        })
        .on_response(DefaultOnResponse::new().level(tracing::Level::INFO)))
        .layer(middleware::from_fn(fill_problem))
        .layer(middleware::from_fn(clearspeak_telemetry::metrics::http_metrics))
        .layer(SetRequestIdLayer::new(rid, MakeReqId))
        .with_state(state)
        .merge(webhook)
}

/// Body limit of the Stripe webhook (events are a few KiB).
pub const WEBHOOK_BODY_LIMIT: usize = 256 * 1024;
