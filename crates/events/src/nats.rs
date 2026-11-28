//! NATS JetStream transport: the publisher and the durable pull consumers.
//!
//! One stream ([`crate::jetstream::STREAM`]) holds every subject. Publishes carry
//! `Nats-Msg-Id = Event::dedupe_key()`, so a retried publish within
//! [`crate::jetstream::DUPLICATE_WINDOW_S`] is dropped by the server. Consumers are
//! durable pull consumers with explicit acks: a handler success acks, a
//! retryable failure naks (redelivered after a backoff), anything else terms.
//! Redelivery after a lost ack is expected; handlers are idempotent.

use std::sync::Arc;
use std::time::Duration;

use async_nats::HeaderMap;
use async_nats::jetstream::{self, AckKind, consumer, stream};
use futures_util::StreamExt;

use crate::jetstream as js;
use crate::{Event, EventHandler, EventPublisher, PublishError, subjects};

/// Stream name and subject prefix. Production uses [`Layout::default`]; tests use
/// a unique stream and prefix so they can share one NATS server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// Stream name.
    pub stream: String,
    /// Prefix put in front of every subject (empty in production).
    pub prefix: String,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            stream: js::STREAM.to_owned(),
            prefix: String::new(),
        }
    }
}

impl Layout {
    /// The NATS subject for an event subject.
    pub fn subject(&self, subject: &str) -> String {
        format!("{}{subject}", self.prefix)
    }

    /// The event subject for a NATS subject (strips the prefix).
    pub fn event_subject<'a>(&self, nats_subject: &'a str) -> &'a str {
        nats_subject
            .strip_prefix(self.prefix.as_str())
            .unwrap_or(nats_subject)
    }
}

/// A connection to JetStream: publisher plus consumer factory.
#[derive(Clone)]
pub struct NatsBus {
    context: jetstream::Context,
    layout: Layout,
}

impl std::fmt::Debug for NatsBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NatsBus")
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

fn err(e: impl std::fmt::Display) -> PublishError {
    PublishError(e.to_string())
}

impl NatsBus {
    /// Connect and create the stream if it does not exist.
    pub async fn connect(url: &str, layout: Layout) -> Result<Self, PublishError> {
        let client = async_nats::connect(url).await.map_err(err)?;
        let bus = Self {
            context: jetstream::new(client),
            layout,
        };
        bus.ensure_stream().await?;
        Ok(bus)
    }

    /// The layout.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The JetStream context (tests and tools).
    pub fn context(&self) -> &jetstream::Context {
        &self.context
    }

    /// Create the stream, or update an existing one in place (limits retention, file
    /// storage, 30 days). Updating lets dev streams created by an earlier phase gain the
    /// subjects added since; stored messages are kept.
    pub async fn ensure_stream(&self) -> Result<(), PublishError> {
        self.context
            .create_or_update_stream(stream::Config {
                name: self.layout.stream.clone(),
                subjects: js::STREAM_SUBJECTS
                    .iter()
                    .map(|s| self.layout.subject(s))
                    .collect(),
                retention: stream::RetentionPolicy::Limits,
                storage: stream::StorageType::File,
                max_age: Duration::from_secs(u64::from(js::MAX_AGE_DAYS) * 24 * 3600),
                duplicate_window: Duration::from_secs(js::DUPLICATE_WINDOW_S),
                ..Default::default()
            })
            .await
            .map_err(err)?;
        Ok(())
    }

    /// Messages currently in the stream.
    pub async fn stream_messages(&self) -> Result<u64, PublishError> {
        let mut s = self
            .context
            .get_stream(&self.layout.stream)
            .await
            .map_err(err)?;
        Ok(s.info().await.map_err(err)?.state.messages)
    }

    /// Delete the stream (tests).
    pub async fn delete_stream(&self) -> Result<(), PublishError> {
        self.context
            .delete_stream(&self.layout.stream)
            .await
            .map_err(err)?;
        Ok(())
    }

    /// Create the durable pull consumer for a handler, or update it in place (so a
    /// consumer created by an earlier phase picks up the handler's new filter subjects).
    pub async fn ensure_consumer(
        &self,
        handler: &dyn EventHandler,
    ) -> Result<consumer::PullConsumer, PublishError> {
        let stream = self
            .context
            .get_stream(&self.layout.stream)
            .await
            .map_err(err)?;
        let filters: Vec<String> = handler
            .subjects()
            .iter()
            .map(|s| self.layout.subject(s))
            .collect();
        stream
            .create_consumer(consumer::pull::Config {
                durable_name: Some(handler.consumer().to_owned()),
                ack_policy: consumer::AckPolicy::Explicit,
                ack_wait: Duration::from_secs(js::ACK_WAIT_S),
                max_deliver: js::MAX_DELIVER,
                filter_subjects: filters,
                ..Default::default()
            })
            .await
            .map_err(err)
    }

    /// Run a handler's consumer until the connection fails. Use [`NatsBus::spawn_consumer`]
    /// to keep it running.
    pub async fn run_consumer(&self, handler: Arc<dyn EventHandler>) -> Result<(), PublishError> {
        let consumer = self.ensure_consumer(handler.as_ref()).await?;
        let mut messages = consumer.messages().await.map_err(err)?;
        while let Some(msg) = messages.next().await {
            let msg = match msg {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!(consumer = handler.consumer(), error = %e, "consumer stream error");
                    continue;
                }
            };
            let delivered = msg.info().map(|i| i.delivered).unwrap_or(1);
            let ack = match decode(&self.layout, msg.subject.as_str(), &msg.payload) {
                Some(event) => match handler.handle(&event).await {
                    Ok(()) => AckKind::Ack,
                    Err(e) if e.retryable => {
                        tracing::warn!(consumer = handler.consumer(), key = %event.dedupe_key(), delivered, error = %e, "handler failed, will redeliver");
                        AckKind::Nak(Some(backoff(delivered)))
                    }
                    Err(e) => {
                        tracing::error!(consumer = handler.consumer(), key = %event.dedupe_key(), error = %e, "handler failed permanently");
                        AckKind::Term
                    }
                },
                None => {
                    tracing::error!(consumer = handler.consumer(), subject = %msg.subject, "undecodable event, terminating");
                    AckKind::Term
                }
            };
            if let Err(e) = msg.ack_with(ack).await {
                // The message will be redelivered after ack_wait; handlers are idempotent.
                tracing::warn!(consumer = handler.consumer(), error = %e, "ack failed");
            }
        }
        Ok(())
    }

    /// Keep a consumer running in the background, reconnecting with a backoff.
    pub fn spawn_consumer(&self, handler: Arc<dyn EventHandler>) -> tokio::task::JoinHandle<()> {
        let bus = self.clone();
        tokio::spawn(async move {
            let mut failures = 0u32;
            loop {
                match bus.run_consumer(handler.clone()).await {
                    Ok(()) => failures = 0,
                    Err(e) => {
                        failures = failures.saturating_add(1);
                        tracing::warn!(consumer = handler.consumer(), error = %e, "consumer stopped");
                    }
                }
                tokio::time::sleep(Duration::from_millis(
                    200 * u64::from(failures.clamp(1, 25)),
                ))
                .await;
            }
        })
    }
}

/// Redelivery backoff: 0.5 s, 1 s, 2 s, ... capped at 30 s.
pub fn backoff(delivered: i64) -> Duration {
    let exp = u32::try_from(delivered.clamp(1, 7) - 1).unwrap_or(0);
    Duration::from_millis((500u64 << exp).min(30_000))
}

fn decode(layout: &Layout, nats_subject: &str, payload: &[u8]) -> Option<Event> {
    let event = Event::from_json_bytes(payload).ok()?;
    let subject = layout.event_subject(nats_subject);
    (subjects::ALL.contains(&subject) && event.subject() == subject).then_some(event)
}

#[async_trait::async_trait]
impl EventPublisher for NatsBus {
    async fn publish(&self, event: Event) -> Result<(), PublishError> {
        let body = event.to_json_bytes().map_err(err)?;
        let mut headers = HeaderMap::new();
        headers.insert(js::HEADER_MSG_ID, event.dedupe_key().as_str());
        headers.insert(js::HEADER_SCHEMA_VERSION, js::SCHEMA_VERSION);
        let ack = self
            .context
            .publish_with_headers(
                self.layout.subject(event.subject()),
                headers,
                bytes::Bytes::from(body),
            )
            .await
            .map_err(err)?
            .await
            .map_err(err)?;
        if ack.duplicate {
            tracing::debug!(key = %event.dedupe_key(), "duplicate publish dropped by JetStream");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_prefixes_and_strips() {
        let l = Layout {
            stream: "T".into(),
            prefix: "t1.".into(),
        };
        assert_eq!(l.subject("attempt.scored"), "t1.attempt.scored");
        assert_eq!(l.event_subject("t1.attempt.scored"), "attempt.scored");
        assert_eq!(Layout::default().subject("x"), "x");
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff(1), Duration::from_millis(500));
        assert_eq!(backoff(2), Duration::from_millis(1000));
        assert_eq!(backoff(100), Duration::from_millis(30_000));
    }
}
