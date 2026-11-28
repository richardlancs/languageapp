//! Transactional outbox relay (P2-BE-2).
//!
//! State changes write their events into `event_outbox` in the same transaction
//! ([`enqueue`]). After the commit the caller flushes the outbox
//! ([`Core::flush_outbox`]): pending rows are locked (`FOR UPDATE SKIP LOCKED`),
//! published in order to the configured [`clearspeak_events::EventPublisher`]
//! (JetStream, or the in-process bus) and marked published. A background relay
//! ([`Core::spawn_outbox_relay`]) retries anything a crash or a NATS outage left
//! behind. Delivery is at-least-once: a crash between publish and commit
//! re-publishes, which JetStream drops within its duplicate window (same
//! `Nats-Msg-Id`) and consumers dedupe on anyway.

use std::sync::Arc;
use std::time::Duration;

use clearspeak_events::Event;
use clearspeak_store::repo;
use sqlx::PgExecutor;

use crate::Core;
use crate::error::{CoreError, CoreResult};

/// Rows per relay batch.
const BATCH: i64 = 100;

/// Write an event to the outbox (idempotent on its dedupe key).
pub async fn enqueue(ex: impl PgExecutor<'_>, event: &Event) -> CoreResult<()> {
    let payload = serde_json::to_value(event).map_err(CoreError::internal)?;
    repo::outbox::enqueue(ex, &event.dedupe_key(), event.subject(), &payload).await?;
    Ok(())
}

impl Core {
    /// Publish every pending outbox row now. Returns how many were published.
    /// Stops at the first publish failure (the rest stay pending, in order).
    pub async fn flush_outbox(&self) -> CoreResult<usize> {
        let mut total = 0;
        loop {
            let mut tx = self.pool.begin().await?;
            let rows = repo::outbox::claim(&mut tx, BATCH).await?;
            if rows.is_empty() {
                tx.commit().await?;
                return Ok(total);
            }
            let n = rows.len();
            let mut done = Vec::with_capacity(n);
            let mut failed = None;
            for row in rows {
                let event: Event = match serde_json::from_value(row.payload.clone()) {
                    Ok(e) => e,
                    Err(e) => {
                        // Unreadable row: park it (marked published) rather than block the queue.
                        tracing::error!(id = row.id, key = %row.dedupe_key, error = %e, "undecodable outbox row skipped");
                        done.push(row.id);
                        continue;
                    }
                };
                match self.events.publish(event).await {
                    Ok(()) => done.push(row.id),
                    Err(e) => {
                        failed = Some((row.id, e.to_string()));
                        break;
                    }
                }
            }
            repo::outbox::mark_published(&mut *tx, &done).await?;
            if let Some((id, err)) = &failed {
                repo::outbox::mark_failed(&mut *tx, *id, err).await?;
            }
            tx.commit().await?;
            total += done.len();
            if let Some((_, err)) = failed {
                return Err(CoreError::internal(format!("outbox publish failed: {err}")));
            }
            if n < BATCH as usize {
                return Ok(total);
            }
        }
    }

    /// Flush after a commit; failures are logged and left to the background relay.
    pub(crate) async fn flush_outbox_logged(&self) {
        self.outbox_kick.notify_one();
        if let Err(e) = self.flush_outbox().await {
            tracing::warn!(error = %e, "outbox flush failed; the relay will retry");
        }
    }

    /// Run the relay in the background: flush on every kick and at least every `every`.
    pub fn spawn_outbox_relay(self: &Arc<Self>, every: Duration) -> tokio::task::JoinHandle<()> {
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(c) = core.upgrade() else { return };
                if let Err(e) = c.flush_outbox().await {
                    tracing::warn!(error = %e, "outbox relay: publish failed");
                }
                let kick = c.outbox_kick.clone();
                drop(c);
                let _ = tokio::time::timeout(every, kick.notified()).await;
            }
        })
    }

    /// Unpublished outbox rows (health and tests).
    pub async fn outbox_pending(&self) -> CoreResult<i64> {
        Ok(repo::outbox::pending(&self.pool).await?)
    }
}
