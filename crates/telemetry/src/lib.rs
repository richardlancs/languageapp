//! Observability for every binary (P3-OPS-1).
//!
//! Phase 3 target (implemented by `phase3/ops`): `tracing` spans exported over
//! OTLP to a local OpenTelemetry collector (`OTEL_EXPORTER_OTLP_ENDPOINT`),
//! which feeds Tempo (traces), Loki (logs) and Prometheus (metrics), shown in
//! Grafana; plus a Prometheus `/metrics` endpoint on `METRICS_ADDR`. Until
//! then [`init`] installs the same JSON/pretty `fmt` subscriber the binaries
//! use today. Binaries call `clearspeak_telemetry::init(<service>)` once at start.

#![forbid(unsafe_code)]

use tracing_subscriber::EnvFilter;

/// Env var with the OTLP endpoint (empty = no export).
pub const ENV_OTLP_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";
/// Env var with the Prometheus listen address (empty = no `/metrics`).
pub const ENV_METRICS_ADDR: &str = "METRICS_ADDR";
/// Env var: `json` for JSON logs (compose `prod` profile), else pretty.
pub const ENV_LOG_FORMAT: &str = "LOG_FORMAT";

/// Telemetry setup failures.
#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    /// A global subscriber is already installed.
    #[error("tracing subscriber already set: {0}")]
    AlreadySet(String),
}

/// Keeps exporters alive; flushes on drop (no-op until OTLP export lands).
#[derive(Debug)]
pub struct TelemetryGuard {
    /// Service name (`service.name` resource attribute).
    pub service: &'static str,
}

/// Install the global subscriber for `service` (`api-gateway`, `scoring`, ...).
pub fn init(service: &'static str) -> Result<TelemetryGuard, TelemetryError> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let json = std::env::var(ENV_LOG_FORMAT).is_ok_and(|v| v == "json");
    let res = if json {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .try_init()
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).try_init()
    };
    res.map_err(|e| TelemetryError::AlreadySet(e.to_string()))?;
    Ok(TelemetryGuard { service })
}
