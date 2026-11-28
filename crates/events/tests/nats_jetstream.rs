//! Against a real NATS JetStream server. Skipped unless `NATS_TEST_URL` is set:
//! `NATS_TEST_URL=nats://127.0.0.1:54222 cargo test -p clearspeak-events --test nats_jetstream`
//! (start only `nats` from `infra/docker-compose.yml`).
#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clearspeak_events::nats::{Layout, NatsBus};
use clearspeak_events::{
    AttemptScored, Event, EventHandler, EventPublisher, HandleError, jetstream, subjects,
};
use time::OffsetDateTime;
use uuid::Uuid;

fn url() -> Option<String> {
    std::env::var("NATS_TEST_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

fn layout() -> Layout {
    let id = Uuid::new_v4().simple().to_string();
    Layout {
        stream: format!("T_{id}"),
        prefix: format!("t{id}."),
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

/// Fails the first delivery of every event (retryable), then applies it once.
#[derive(Default)]
struct Recorder {
    calls: AtomicU32,
    deliveries: Mutex<HashMap<String, u32>>,
    applied: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl EventHandler for Recorder {
    fn consumer(&self) -> &'static str {
        jetstream::CONSUMER_ENGINE
    }
    fn subjects(&self) -> &'static [&'static str] {
        &[subjects::ATTEMPT_SCORED]
    }
    async fn handle(&self, event: &Event) -> Result<(), HandleError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let key = event.dedupe_key();
        let n = {
            let mut d = self.deliveries.lock().unwrap();
            let n = d.entry(key.clone()).or_default();
            *n += 1;
            *n
        };
        if n == 1 {
            return Err(HandleError {
                message: "first delivery fails".into(),
                retryable: true,
            });
        }
        let mut a = self.applied.lock().unwrap();
        if !a.contains(&key) {
            a.push(key);
        }
        Ok(())
    }
}

async fn wait_until(mut f: impl FnMut() -> bool, secs: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    while !f() {
        assert!(tokio::time::Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn publish_dedupe_nak_redelivery_and_durable_resume() {
    let Some(url) = url() else {
        eprintln!("SKIP: NATS_TEST_URL unset");
        return;
    };
    let bus = NatsBus::connect(&url, layout()).await.expect("connect");

    // Publish dedupe: the same event three times is stored once.
    let a = scored(Uuid::new_v4());
    for _ in 0..3 {
        bus.publish(a.clone()).await.unwrap();
    }
    assert_eq!(bus.stream_messages().await.unwrap(), 1);

    // First delivery naks; JetStream redelivers; applied exactly once.
    let h = Arc::new(Recorder::default());
    let task = bus.spawn_consumer(h.clone());
    wait_until(|| h.applied.lock().unwrap().len() == 1, 10).await;
    assert_eq!(h.deliveries.lock().unwrap()[&a.dedupe_key()], 2);
    task.abort();
    let _ = task.await;

    // Durable: events published while no consumer runs are delivered on restart,
    // and the already-acked one is not delivered again.
    let b = scored(Uuid::new_v4());
    bus.publish(b.clone()).await.unwrap();
    let task = bus.spawn_consumer(h.clone());
    wait_until(|| h.applied.lock().unwrap().len() == 2, 10).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(h.deliveries.lock().unwrap()[&a.dedupe_key()], 2);
    assert_eq!(h.deliveries.lock().unwrap()[&b.dedupe_key()], 2);
    task.abort();
    bus.delete_stream().await.unwrap();
}

#[tokio::test]
async fn undecodable_messages_are_terminated_not_redelivered() {
    let Some(url) = url() else {
        eprintln!("SKIP: NATS_TEST_URL unset");
        return;
    };
    let layout = layout();
    let bus = NatsBus::connect(&url, layout.clone())
        .await
        .expect("connect");
    bus.context()
        .publish(layout.subject(subjects::ATTEMPT_SCORED), "not json".into())
        .await
        .unwrap()
        .await
        .unwrap();
    let good = scored(Uuid::new_v4());
    bus.publish(good.clone()).await.unwrap();
    let h = Arc::new(Recorder::default());
    let task = bus.spawn_consumer(h.clone());
    wait_until(|| h.applied.lock().unwrap().len() == 1, 10).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Only the good event reached the handler (twice: nak then ack).
    assert_eq!(h.calls.load(Ordering::SeqCst), 2);
    task.abort();
    bus.delete_stream().await.unwrap();
}

/// A stream created by an earlier phase (fewer subjects) gains the new subjects and
/// keeps its messages when the bus connects again.
#[tokio::test]
async fn ensure_stream_updates_an_older_stream_in_place() {
    let Some(url) = url() else { return };
    let layout = layout();
    let client = async_nats::connect(&url).await.unwrap();
    let ctx = async_nats::jetstream::new(client);
    ctx.create_stream(async_nats::jetstream::stream::Config {
        name: layout.stream.clone(),
        subjects: subjects::ALL[..5]
            .iter()
            .map(|s| layout.subject(s))
            .collect(),
        ..Default::default()
    })
    .await
    .unwrap();
    let bus = NatsBus::connect(&url, layout.clone()).await.unwrap();
    bus.publish(scored(Uuid::new_v4())).await.unwrap();
    let mut s = ctx.get_stream(&layout.stream).await.unwrap();
    let info = s.info().await.unwrap();
    assert_eq!(info.config.subjects.len(), subjects::ALL.len());
    for subj in subjects::ALL {
        assert!(
            info.config.subjects.contains(&layout.subject(subj)),
            "{subj}"
        );
    }
    assert_eq!(info.state.messages, 1);
    // Idempotent on an up-to-date stream.
    bus.ensure_stream().await.unwrap();
    // A durable consumer from an earlier phase gains the handler's new filter subjects.
    bus.ensure_consumer(&Recorder::default()).await.unwrap();
    let mut c = bus.ensure_consumer(&TwoSubjects).await.unwrap();
    assert_eq!(c.info().await.unwrap().config.filter_subjects.len(), 2);
    bus.delete_stream().await.unwrap();
}

struct TwoSubjects;

#[async_trait::async_trait]
impl EventHandler for TwoSubjects {
    fn consumer(&self) -> &'static str {
        jetstream::CONSUMER_ENGINE
    }
    fn subjects(&self) -> &'static [&'static str] {
        &[subjects::ATTEMPT_SCORED, subjects::FREE_SPEECH_SCORED]
    }
    async fn handle(&self, _event: &Event) -> Result<(), HandleError> {
        Ok(())
    }
}
