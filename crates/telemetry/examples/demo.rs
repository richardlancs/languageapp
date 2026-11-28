//! Emits sample spans and metrics so the local observability stack can be checked end to end:
//!
//! ```sh
//! OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4317 METRICS_ADDR=127.0.0.1:9464 LOG_FORMAT=json \
//!   cargo run -p clearspeak-telemetry --example demo
//! ```
use std::time::Duration;

use clearspeak_telemetry::metrics;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let guard = clearspeak_telemetry::init("telemetry-demo")?;
    tracing::info!(traces = guard.exporting_traces(), "demo started");
    for i in 0..30u64 {
        let span = tracing::info_span!("demo_attempt", i);
        let _e = span.enter();
        metrics::record_http("POST", "/v1/attempts", 202, Duration::from_millis(20 + i));
        metrics::record_stage("score", Duration::from_millis(200 + 10 * i));
        metrics::record_scoring("ok", Duration::from_millis(180 + 10 * i));
        metrics::record_attempt("read", "scored");
        tracing::info!("attempt scored");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    metrics::set_queue("events", 3, Duration::from_secs(1));
    tokio::time::sleep(Duration::from_secs(
        std::env::var("DEMO_HOLD_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
    ))
    .await;
    Ok(())
}
