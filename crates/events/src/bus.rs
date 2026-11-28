//! In-process stand-in for JetStream, used when `NATS_URL` is empty and in tests.
//!
//! Same delivery contract as [`crate::nats::NatsBus`]: publishes are deduped on
//! [`Event::dedupe_key`] within the duplicate window, every registered handler
//! whose subjects match gets the event (at least once), a retryable failure is
//! redelivered after a short delay up to `max_deliver` times, and a permanent
//! failure is dropped. Deliveries run on one background task per bus, in
//! publish order. [`InProcessBus::redeliver`] simulates a redelivery after a
//! lost ack, to test handler idempotency.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use tokio::sync::{Notify, mpsc};

use crate::jetstream as js;
use crate::{Event, EventHandler, EventPublisher, PublishError};

/// Bus tunables.
#[derive(Debug, Clone)]
pub struct BusConfig {
    /// Publish dedupe window.
    pub duplicate_window: Duration,
    /// Deliveries before an event is dropped.
    pub max_deliver: u32,
    /// Delay before a redelivery.
    pub redelivery_delay: Duration,
}

impl Default for BusConfig {
    fn default() -> Self {
        Self {
            duplicate_window: Duration::from_secs(js::DUPLICATE_WINDOW_S),
            max_deliver: u32::try_from(js::MAX_DELIVER).unwrap_or(10),
            redelivery_delay: Duration::from_millis(20),
        }
    }
}

struct Delivery {
    handler: Arc<dyn EventHandler>,
    event: Event,
    attempt: u32,
}

struct Inner {
    cfg: BusConfig,
    handlers: RwLock<Vec<Arc<dyn EventHandler>>>,
    seen: Mutex<HashMap<String, Instant>>,
    log: Mutex<Vec<Event>>,
    tx: OnceLock<mpsc::UnboundedSender<Delivery>>,
    pending: AtomicUsize,
    idle: Notify,
    deliveries: AtomicUsize,
}

/// The in-process bus. Cheap to clone.
#[derive(Clone)]
pub struct InProcessBus {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for InProcessBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InProcessBus")
            .field("pending", &self.inner.pending.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl Default for InProcessBus {
    fn default() -> Self {
        Self::new(BusConfig::default())
    }
}

impl InProcessBus {
    /// A bus with no handlers.
    pub fn new(cfg: BusConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                cfg,
                handlers: RwLock::new(Vec::new()),
                seen: Mutex::new(HashMap::new()),
                log: Mutex::new(Vec::new()),
                tx: OnceLock::new(),
                pending: AtomicUsize::new(0),
                idle: Notify::new(),
                deliveries: AtomicUsize::new(0),
            }),
        }
    }

    /// Register a consumer. Events published afterwards reach it.
    pub fn register(&self, handler: Arc<dyn EventHandler>) {
        self.inner
            .handlers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(handler);
    }

    /// Every event accepted (after publish dedupe), in order.
    pub fn events(&self) -> Vec<Event> {
        self.inner
            .log
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default()
    }

    /// Handler invocations so far (including redeliveries).
    pub fn deliveries(&self) -> usize {
        self.inner.deliveries.load(Ordering::SeqCst)
    }

    /// Deliver an event again to its handlers, bypassing publish dedupe
    /// (what JetStream does when an ack is lost).
    pub fn redeliver(&self, event: Event) {
        self.dispatch(event);
    }

    /// Wait until no delivery is queued or running (including redeliveries).
    pub async fn drain(&self) {
        loop {
            let notified = self.inner.idle.notified();
            if self.inner.pending.load(Ordering::SeqCst) == 0 {
                return;
            }
            notified.await;
        }
    }

    fn sender(&self) -> &mpsc::UnboundedSender<Delivery> {
        self.inner.tx.get_or_init(|| {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(worker(Arc::downgrade(&self.inner), rx));
            tx
        })
    }

    fn dispatch(&self, event: Event) {
        let handlers: Vec<Arc<dyn EventHandler>> = self
            .inner
            .handlers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|h| h.subjects().contains(&event.subject()))
            .cloned()
            .collect();
        for handler in handlers {
            self.inner.pending.fetch_add(1, Ordering::SeqCst);
            let d = Delivery {
                handler,
                event: event.clone(),
                attempt: 1,
            };
            if self.sender().send(d).is_err() {
                done(&self.inner);
            }
        }
    }
}

fn done(inner: &Inner) {
    if inner.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
        inner.idle.notify_waiters();
    }
}

async fn worker(inner: std::sync::Weak<Inner>, mut rx: mpsc::UnboundedReceiver<Delivery>) {
    while let Some(mut d) = rx.recv().await {
        let Some(inner) = inner.upgrade() else { return };
        inner.deliveries.fetch_add(1, Ordering::SeqCst);
        match d.handler.handle(&d.event).await {
            Ok(()) => done(&inner),
            Err(e) if e.retryable && d.attempt < inner.cfg.max_deliver => {
                tracing::warn!(consumer = d.handler.consumer(), key = %d.event.dedupe_key(), attempt = d.attempt, error = %e, "redelivering");
                d.attempt += 1;
                let delay = inner.cfg.redelivery_delay;
                let tx = inner.tx.get().cloned();
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    if let Some(tx) = tx
                        && let Err(mpsc::error::SendError(_)) = tx.send(d)
                    {
                        // Bus dropped; nothing to wait for.
                    }
                });
            }
            Err(e) => {
                tracing::error!(consumer = d.handler.consumer(), key = %d.event.dedupe_key(), error = %e, "dropping event");
                done(&inner);
            }
        }
    }
}

#[async_trait::async_trait]
impl EventPublisher for InProcessBus {
    async fn publish(&self, event: Event) -> Result<(), PublishError> {
        let key = event.dedupe_key();
        {
            let mut seen = self
                .inner
                .seen
                .lock()
                .map_err(|_| PublishError("poisoned lock".into()))?;
            let now = Instant::now();
            let window = self.inner.cfg.duplicate_window;
            seen.retain(|_, t| now.duration_since(*t) < window);
            if seen.contains_key(&key) {
                return Ok(());
            }
            seen.insert(key, now);
        }
        self.inner
            .log
            .lock()
            .map_err(|_| PublishError("poisoned lock".into()))?
            .push(event.clone());
        self.dispatch(event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::*;
    use crate::{AttemptScored, HandleError, subjects};

    struct Flaky {
        fail_first: u32,
        calls: AtomicU32,
        applied: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl EventHandler for Flaky {
        fn consumer(&self) -> &'static str {
            js::CONSUMER_ENGINE
        }
        fn subjects(&self) -> &'static [&'static str] {
            &[subjects::ATTEMPT_SCORED]
        }
        async fn handle(&self, event: &Event) -> Result<(), HandleError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            if n < self.fail_first {
                return Err(HandleError {
                    message: "transient".into(),
                    retryable: true,
                });
            }
            let mut a = self.applied.lock().unwrap();
            let k = event.dedupe_key();
            if !a.contains(&k) {
                a.push(k);
            }
            Ok(())
        }
    }

    fn scored(id: Uuid) -> Event {
        Event::AttemptScored(AttemptScored {
            user_id: Uuid::nil(),
            item_id: Uuid::nil(),
            attempt_id: id,
            scoring_result_ref: format!("attempt_results/{id}"),
            overall_0_100: 70,
            ts: OffsetDateTime::UNIX_EPOCH,
        })
    }

    #[tokio::test]
    async fn dedupes_publishes_and_redelivers_transient_failures() {
        let bus = InProcessBus::default();
        let h = Arc::new(Flaky {
            fail_first: 2,
            calls: AtomicU32::new(0),
            applied: Mutex::new(Vec::new()),
        });
        bus.register(h.clone());
        let ev = scored(Uuid::new_v4());
        bus.publish(ev.clone()).await.unwrap();
        bus.publish(ev.clone()).await.unwrap();
        bus.drain().await;
        assert_eq!(bus.events().len(), 1, "duplicate publish dropped");
        assert_eq!(h.calls.load(Ordering::SeqCst), 3, "two failures then success");
        // A redelivery (lost ack) reaches the handler, which stays idempotent.
        bus.redeliver(ev);
        bus.drain().await;
        assert_eq!(h.calls.load(Ordering::SeqCst), 4);
        assert_eq!(h.applied.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn gives_up_after_max_deliver() {
        let bus = InProcessBus::new(BusConfig {
            max_deliver: 3,
            redelivery_delay: Duration::from_millis(1),
            ..BusConfig::default()
        });
        let h = Arc::new(Flaky {
            fail_first: 100,
            calls: AtomicU32::new(0),
            applied: Mutex::new(Vec::new()),
        });
        bus.register(h.clone());
        bus.publish(scored(Uuid::new_v4())).await.unwrap();
        bus.drain().await;
        assert_eq!(h.calls.load(Ordering::SeqCst), 3);
        assert!(h.applied.lock().unwrap().is_empty());
    }
}
