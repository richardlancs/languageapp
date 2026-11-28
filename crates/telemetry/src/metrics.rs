//! Metric names and recording helpers shared by every binary.
//!
//! All histograms are in seconds and end in `_seconds`, so [`crate::init`] gives them latency
//! buckets. The Grafana dashboards and Prometheus alert rules under `infra/observability/` read
//! exactly these names; change them together.
//!
//! | Metric | Type | Labels |
//! |---|---|---|
//! | `clearspeak_http_request_duration_seconds` | histogram | `method`, `route`, `status` |
//! | `clearspeak_http_requests_total` | counter | `method`, `route`, `status` |
//! | `clearspeak_stage_duration_seconds` | histogram | `stage` (latency budget stage) |
//! | `clearspeak_scoring_duration_seconds` | histogram | `outcome` |
//! | `clearspeak_attempts_total` | counter | `kind`, `outcome` |
//! | `clearspeak_errors_total` | counter | `code` |
//! | `clearspeak_llm_duration_seconds` | histogram | `provider`, `outcome` |
//! | `clearspeak_realtime_factor` | histogram | `component` (`asr`, `tts`) |
//! | `clearspeak_queue_depth` | gauge | `queue` |
//! | `clearspeak_queue_lag_seconds` | gauge | `queue` |

use std::time::Duration;

/// HTTP request latency (use [`record_http`]).
pub const HTTP_DURATION: &str = "clearspeak_http_request_duration_seconds";
/// HTTP request count.
pub const HTTP_TOTAL: &str = "clearspeak_http_requests_total";
/// Latency per stage of the attempt latency budget.
pub const STAGE_DURATION: &str = "clearspeak_stage_duration_seconds";
/// Gateway-side wall time of one scoring RPC.
pub const SCORING_DURATION: &str = "clearspeak_scoring_duration_seconds";
/// Attempts finished, by kind (`read`, `free_speech`, `conversation_turn`) and outcome.
pub const ATTEMPTS_TOTAL: &str = "clearspeak_attempts_total";
/// Errors by stable API error code.
pub const ERRORS_TOTAL: &str = "clearspeak_errors_total";
/// LLM call latency.
pub const LLM_DURATION: &str = "clearspeak_llm_duration_seconds";
/// Processing time divided by audio duration (below 1 is faster than real time).
pub const REALTIME_FACTOR: &str = "clearspeak_realtime_factor";
/// Messages waiting in a work queue or consumer.
pub const QUEUE_DEPTH: &str = "clearspeak_queue_depth";
/// Age in seconds of the oldest unprocessed message in a queue.
pub const QUEUE_LAG: &str = "clearspeak_queue_lag_seconds";

/// Record one finished HTTP request. `route` must be the route template
/// (`/v1/attempts/{attempt_id}`), never the concrete path, to keep label cardinality bounded.
pub fn record_http(method: &str, route: &str, status: u16, elapsed: Duration) {
    let labels = [
        ("method", method.to_owned()),
        ("route", route.to_owned()),
        ("status", status.to_string()),
    ];
    metrics::histogram!(HTTP_DURATION, &labels).record(elapsed.as_secs_f64());
    metrics::counter!(HTTP_TOTAL, &labels).increment(1);
}

/// Record the time spent in one stage of the latency budget (`upload`, `decode`, `score`,
/// `feedback`, `persist`, `asr`, `llm`, `tts`, ...).
pub fn record_stage(stage: &'static str, elapsed: Duration) {
    metrics::histogram!(STAGE_DURATION, "stage" => stage).record(elapsed.as_secs_f64());
}

/// Record one scoring RPC (`outcome`: `ok`, `timeout`, `unavailable`, `invalid`).
pub fn record_scoring(outcome: &'static str, elapsed: Duration) {
    metrics::histogram!(SCORING_DURATION, "outcome" => outcome).record(elapsed.as_secs_f64());
}

/// Count a finished attempt.
pub fn record_attempt(kind: &'static str, outcome: &'static str) {
    metrics::counter!(ATTEMPTS_TOTAL, "kind" => kind, "outcome" => outcome).increment(1);
}

/// Count an API error by its stable code (`rate_limited`, `scoring_unavailable`, ...).
pub fn record_error(code: &str) {
    metrics::counter!(ERRORS_TOTAL, "code" => code.to_owned()).increment(1);
}

/// Record an LLM call.
pub fn record_llm(provider: &str, outcome: &'static str, elapsed: Duration) {
    metrics::histogram!(LLM_DURATION, "provider" => provider.to_owned(), "outcome" => outcome)
        .record(elapsed.as_secs_f64());
}

/// Record a real-time factor sample for `component` (`asr` or `tts`).
pub fn record_rtf(component: &'static str, processing: Duration, audio: Duration) {
    if audio.is_zero() {
        return;
    }
    metrics::histogram!(REALTIME_FACTOR, "component" => component)
        .record(processing.as_secs_f64() / audio.as_secs_f64());
}

/// Set the depth and the oldest-message age of `queue`.
pub fn set_queue(queue: &'static str, depth: u64, oldest_age: Duration) {
    metrics::gauge!(QUEUE_DEPTH, "queue" => queue).set(depth as f64);
    metrics::gauge!(QUEUE_LAG, "queue" => queue).set(oldest_age.as_secs_f64());
}

/// Axum middleware that records [`record_http`] for every request using the matched route
/// template. Add with `axum::middleware::from_fn(clearspeak_telemetry::metrics::http_metrics)`.
#[cfg(feature = "axum")]
pub async fn http_metrics(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let start = std::time::Instant::now();
    let method = req.method().as_str().to_owned();
    let route = req
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map_or_else(|| "unmatched".to_owned(), |m| m.as_str().to_owned());
    let resp = next.run(req).await;
    record_http(&method, &route, resp.status().as_u16(), start.elapsed());
    resp
}
