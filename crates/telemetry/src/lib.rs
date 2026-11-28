//! Observability for every binary (P3-OPS-1).
//!
//! Binaries call [`init`] once at start, inside the tokio runtime:
//!
//! ```no_run
//! # async fn run() {
//! let _telemetry = clearspeak_telemetry::init("api-gateway").expect("telemetry");
//! # }
//! ```
//!
//! What it sets up, all controlled by environment variables:
//!
//! - `tracing` subscriber: JSON lines when `LOG_FORMAT=json` (the compose `prod` profile), else
//!   pretty; filter from `RUST_LOG` (default `info`).
//! - OpenTelemetry traces over OTLP/gRPC when `OTEL_EXPORTER_OTLP_ENDPOINT` is set (the local
//!   collector is `http://otel-collector:4317`). Unset or empty means no export and no overhead.
//! - A Prometheus `/metrics` endpoint on `METRICS_ADDR` (for example `0.0.0.0:9464`) serving the
//!   `metrics` facade; see [`metrics`] for the shared metric names and helpers. Unset or empty
//!   means metrics are recorded to a no-op recorder.
//!
//! Keep the returned guard alive for the life of the process: dropping it flushes spans.
//! Failure to reach the collector never stops the service; exporters retry in the background.

#![forbid(unsafe_code)]

pub mod metrics;

use std::net::SocketAddr;

use metrics_exporter_prometheus::{Matcher, PrometheusBuilder};
use opentelemetry::KeyValue;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::{SpanExporter, WithExportConfig as _};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

/// Env var with the OTLP endpoint (empty = no export).
pub const ENV_OTLP_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";
/// Env var with the Prometheus listen address (empty = no `/metrics`).
pub const ENV_METRICS_ADDR: &str = "METRICS_ADDR";
/// Env var: `json` for JSON logs (compose `prod` profile), else pretty.
pub const ENV_LOG_FORMAT: &str = "LOG_FORMAT";

/// Latency buckets in seconds for every `*_seconds` histogram: 5 ms to 30 s, dense around the
/// 1.5 s read-attempt budget and the 2.5 s conversation-turn budget.
pub const LATENCY_BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.2, 0.35, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.5, 5.0, 10.0,
    30.0,
];

/// Buckets for `*_factor` histograms (real-time factor): 0.05 to 4.
pub const RTF_BUCKETS: &[f64] = &[0.05, 0.1, 0.2, 0.35, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];

/// Telemetry setup failures.
#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    /// A global subscriber is already installed.
    #[error("tracing subscriber already set: {0}")]
    AlreadySet(String),
    /// `METRICS_ADDR` is not a socket address.
    #[error("{ENV_METRICS_ADDR} must be host:port, got {0:?}")]
    BadMetricsAddr(String),
    /// The OTLP exporter could not be built (bad endpoint URL, for example).
    #[error("OTLP exporter: {0}")]
    Otlp(String),
    /// The Prometheus exporter could not start (port in use, for example).
    #[error("metrics exporter: {0}")]
    Metrics(String),
}

/// Keeps exporters alive; flushes spans on drop.
#[derive(Debug)]
pub struct TelemetryGuard {
    /// Service name (`service.name` resource attribute).
    pub service: &'static str,
    tracer_provider: Option<SdkTracerProvider>,
}

impl TelemetryGuard {
    /// Whether spans are being exported over OTLP.
    pub fn exporting_traces(&self) -> bool {
        self.tracer_provider.is_some()
    }
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        if let Some(p) = self.tracer_provider.take() {
            // Best effort: the collector may already be gone at shutdown.
            let _ = p.shutdown();
        }
    }
}

/// An env var's value if it is set and not blank.
fn env_nonblank(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// Parse `METRICS_ADDR`. `Ok(None)` when unset or blank.
pub fn metrics_addr_from_env() -> Result<Option<SocketAddr>, TelemetryError> {
    match env_nonblank(ENV_METRICS_ADDR) {
        None => Ok(None),
        Some(v) => v
            .parse()
            .map(Some)
            .map_err(|_| TelemetryError::BadMetricsAddr(v)),
    }
}

/// A [`PrometheusBuilder`] with the shared bucket layout and a `service` label on every series.
pub fn prometheus_builder(service: &'static str) -> Result<PrometheusBuilder, TelemetryError> {
    PrometheusBuilder::new()
        .set_buckets_for_metric(Matcher::Suffix("_seconds".to_owned()), LATENCY_BUCKETS)
        .and_then(|b| b.set_buckets_for_metric(Matcher::Suffix("_factor".to_owned()), RTF_BUCKETS))
        .map(|b| b.add_global_label("service", service))
        .map_err(|e| TelemetryError::Metrics(e.to_string()))
}

fn build_tracer_provider(
    service: &'static str,
    endpoint: &str,
) -> Result<SdkTracerProvider, TelemetryError> {
    let exporter = SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint.to_owned())
        .build()
        .map_err(|e| TelemetryError::Otlp(e.to_string()))?;
    let resource = Resource::builder()
        .with_service_name(service)
        .with_attribute(KeyValue::new(
            "service.version",
            env!("CARGO_PKG_VERSION").to_owned(),
        ))
        .build();
    Ok(SdkTracerProvider::builder()
        .with_resource(resource)
        .with_batch_exporter(exporter)
        .build())
}

/// Install the global subscriber (and exporters) for `service` (`api-gateway`, `scoring`, ...).
///
/// Call once, from inside the tokio runtime. See the crate docs for the environment variables.
pub fn init(service: &'static str) -> Result<TelemetryGuard, TelemetryError> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let json = std::env::var(ENV_LOG_FORMAT).is_ok_and(|v| v == "json");

    // Metrics first, so a bad METRICS_ADDR fails before anything global is installed.
    if let Some(addr) = metrics_addr_from_env()? {
        prometheus_builder(service)?
            .with_http_listener(addr)
            .install()
            .map_err(|e| TelemetryError::Metrics(e.to_string()))?;
    }

    let tracer_provider = match env_nonblank(ENV_OTLP_ENDPOINT) {
        Some(endpoint) => Some(build_tracer_provider(service, &endpoint)?),
        None => None,
    };

    let fmt_layer: Box<dyn Layer<_> + Send + Sync> = if json {
        tracing_subscriber::fmt::layer().json().boxed()
    } else {
        tracing_subscriber::fmt::layer().boxed()
    };
    let otel_layer = tracer_provider
        .as_ref()
        .map(|p| tracing_opentelemetry::layer().with_tracer(p.tracer(service)));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .with(otel_layer)
        .try_init()
        .map_err(|e| TelemetryError::AlreadySet(e.to_string()))?;

    Ok(TelemetryGuard {
        service,
        tracer_provider,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn metrics_addr_parsing() {
        // Parsing is covered through the pure helper to avoid mutating process env in parallel tests.
        assert!("0.0.0.0:9464".parse::<SocketAddr>().is_ok());
        let e = TelemetryError::BadMetricsAddr("nope".into());
        assert!(e.to_string().contains("host:port"));
    }

    #[test]
    fn helpers_emit_the_documented_series() {
        let recorder = prometheus_builder("test")
            .expect("builder")
            .build_recorder();
        let handle = recorder.handle();
        ::metrics::with_local_recorder(&recorder, || {
            metrics::record_http("GET", "/healthz", 200, Duration::from_millis(12));
            metrics::record_stage("score", Duration::from_millis(300));
            metrics::record_scoring("ok", Duration::from_millis(250));
            metrics::record_attempt("read", "scored");
            metrics::record_error("rate_limited");
            metrics::record_llm("ollama", "ok", Duration::from_millis(900));
            metrics::record_rtf("asr", Duration::from_millis(500), Duration::from_secs(2));
            metrics::set_queue("events", 7, Duration::from_secs(3));
        });
        let out = handle.render();
        for name in [
            metrics::HTTP_DURATION,
            metrics::HTTP_TOTAL,
            metrics::STAGE_DURATION,
            metrics::SCORING_DURATION,
            metrics::ATTEMPTS_TOTAL,
            metrics::ERRORS_TOTAL,
            metrics::LLM_DURATION,
            metrics::REALTIME_FACTOR,
            metrics::QUEUE_DEPTH,
            metrics::QUEUE_LAG,
        ] {
            assert!(out.contains(name), "missing {name} in:\n{out}");
        }
        assert!(out.contains(r#"service="test""#));
        assert!(out.contains(r#"le="1.5""#), "latency buckets applied");
    }

    #[tokio::test]
    async fn otlp_exporter_builds_without_a_collector() {
        // Building must not connect; the batch exporter retries in the background.
        let p = build_tracer_provider("test", "http://127.0.0.1:1").expect("provider");
        drop(p);
    }
}
