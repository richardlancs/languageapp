//! Event schemas and publishing.
//!
//! Owns: `attempt.scored`, `consent.revoked` (and later `mastery.updated`,
//! `session.completed`) payloads and the [`EventPublisher`] port. Phase 1 runs
//! without NATS, so the gateway uses [`LogPublisher`]; a JetStream publisher
//! implements the same trait when NATS joins the local stack. Consumers must be
//! idempotent (dedupe on [`Event::dedupe_key`]).

#![forbid(unsafe_code)]

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// `attempt.scored { user_id, item_id, scoring_result_ref, ts }`
/// (docs/02-system-architecture.md, contract 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptScored {
    /// Learner.
    pub user_id: Uuid,
    /// Item practised.
    pub item_id: Uuid,
    /// The attempt.
    pub attempt_id: Uuid,
    /// Reference to the stored result (`attempt_results/<attempt_id>`).
    pub scoring_result_ref: String,
    /// Overall score, for cheap consumers.
    pub overall_0_100: u8,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `consent.revoked { user_id, consent_type, consent_id, ts }` (consent model §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentRevoked {
    /// Learner.
    pub user_id: Uuid,
    /// Consent type string.
    pub consent_type: String,
    /// The revoked `consents` row.
    pub consent_id: Uuid,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// Every event the backend publishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "subject", content = "data")]
pub enum Event {
    /// An attempt result was persisted.
    #[serde(rename = "attempt.scored")]
    AttemptScored(AttemptScored),
    /// A consent was revoked.
    #[serde(rename = "consent.revoked")]
    ConsentRevoked(ConsentRevoked),
}

impl Event {
    /// The subject (NATS subject name).
    pub fn subject(&self) -> &'static str {
        match self {
            Event::AttemptScored(_) => "attempt.scored",
            Event::ConsentRevoked(_) => "consent.revoked",
        }
    }

    /// Stable dedupe key for consumers.
    pub fn dedupe_key(&self) -> String {
        match self {
            Event::AttemptScored(e) => format!("attempt.scored:{}", e.attempt_id),
            Event::ConsentRevoked(e) => format!("consent.revoked:{}", e.consent_id),
        }
    }
}

/// A publish failure.
#[derive(Debug, Clone)]
pub struct PublishError(pub String);

impl std::fmt::Display for PublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "publish failed: {}", self.0)
    }
}

impl std::error::Error for PublishError {}

/// Publishes events. Publishing is best effort from the request path: a failure
/// is logged and never fails the learner's request.
#[async_trait::async_trait]
pub trait EventPublisher: Send + Sync + 'static {
    /// Publish one event.
    async fn publish(&self, event: Event) -> Result<(), PublishError>;
}

/// Logs events at `info` (IDs only). Used until NATS is wired.
#[derive(Debug, Default, Clone, Copy)]
pub struct LogPublisher;

#[async_trait::async_trait]
impl EventPublisher for LogPublisher {
    async fn publish(&self, event: Event) -> Result<(), PublishError> {
        tracing::info!(subject = event.subject(), key = %event.dedupe_key(), "event published");
        Ok(())
    }
}

/// Collects events in memory (tests).
#[derive(Debug, Default)]
pub struct MemoryPublisher {
    events: Mutex<Vec<Event>>,
}

impl MemoryPublisher {
    /// Events published so far.
    pub fn events(&self) -> Vec<Event> {
        self.events.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

#[async_trait::async_trait]
impl EventPublisher for MemoryPublisher {
    async fn publish(&self, event: Event) -> Result<(), PublishError> {
        self.events
            .lock()
            .map_err(|_| PublishError("poisoned lock".into()))?
            .push(event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_publisher_collects_and_serialises() {
        let p = MemoryPublisher::default();
        let ev = Event::AttemptScored(AttemptScored {
            user_id: Uuid::nil(),
            item_id: Uuid::nil(),
            attempt_id: Uuid::nil(),
            scoring_result_ref: "attempt_results/0".into(),
            overall_0_100: 50,
            ts: OffsetDateTime::UNIX_EPOCH,
        });
        p.publish(ev.clone()).await.unwrap();
        assert_eq!(p.events(), vec![ev.clone()]);
        let json = serde_json::to_value(&ev).unwrap();
        assert_eq!(json["subject"], "attempt.scored");
        assert_eq!(ev.subject(), "attempt.scored");
        assert!(ev.dedupe_key().ends_with(&Uuid::nil().to_string()));
    }
}
