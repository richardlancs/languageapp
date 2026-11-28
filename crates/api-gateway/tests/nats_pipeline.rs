//! The event pipeline over a real NATS JetStream: outbox -> JetStream ->
//! `engine-learner` durable consumer -> mastery_states -> `mastery.updated`.
//! Skipped unless `NATS_TEST_URL` is set (start only `nats` from
//! `infra/docker-compose.yml`, for example on 54222).

mod common;

use std::time::Duration;

use async_nats::HeaderMap;
use axum::http::StatusCode;
use clearspeak_core::pipeline::{AnalyticsSink, LearnerConsumer};
use clearspeak_events::nats::{Layout, NatsBus};
use clearspeak_events::{Event, EventPublisher, jetstream, subjects};
use common::{Opts, TestApp, app, seed_item};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

const AUDIO: &[u8] = b"RIFF-fake-audio-bytes-for-the-passthrough-normaliser-0123456789";

async fn wait_for(pool: &PgPool, sql: &str, want: i64) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let (n,): (i64,) = sqlx::query_as(sql).fetch_one(pool).await.unwrap();
        if n == want {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out: {sql} = {n}, want {want}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn snapshot(pool: &PgPool) -> Vec<(String, Value)> {
    sqlx::query_as("SELECT skill_id::text, state FROM mastery_states ORDER BY skill_id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn jetstream_pipeline_is_idempotent_under_duplicates_and_redelivery(pool: PgPool) {
    let Some(url) = std::env::var("NATS_TEST_URL")
        .ok()
        .filter(|s| !s.is_empty())
    else {
        eprintln!("SKIP: NATS_TEST_URL unset");
        return;
    };
    let id = Uuid::new_v4().simple().to_string();
    let layout = Layout {
        stream: format!("T_{id}"),
        prefix: format!("t{id}."),
    };
    let bus = NatsBus::connect(&url, layout.clone()).await.expect("nats");
    let t: TestApp = app(
        pool.clone(),
        Opts {
            publisher: Some(std::sync::Arc::new(bus.clone())),
            consumers: false,
            ..Opts::default()
        },
    );
    let c1 = bus.spawn_consumer(LearnerConsumer::new(&t.state.core));
    let c2 = bus.spawn_consumer(AnalyticsSink::new(&t.state.core));
    let item = seed_item(
        &pool,
        "mp-th-s-0001",
        "minimal_pair",
        "think / sink",
        &["contrast:TH-S", "phone:TH"],
        &["ja"],
    )
    .await;
    let s = t.register("learner@example.com").await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(&s, item, AUDIO, "audio/wav", None)
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let attempt = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &attempt).await;

    wait_for(
        &pool,
        "SELECT count(*) FROM processed_events WHERE consumer = 'engine-learner'",
        1,
    )
    .await;
    wait_for(&pool, "SELECT count(*) FROM mastery_states", 2).await;
    wait_for(
        &pool,
        "SELECT count(*) FROM event_outbox WHERE published_at IS NULL",
        0,
    )
    .await;
    let before = snapshot(&pool).await;
    // attempt.scored + 2 mastery.updated in the stream.
    assert_eq!(bus.stream_messages().await.unwrap(), 3);

    // Publish dedupe: re-relaying the same outbox event is dropped by JetStream.
    let (payload,): (Value,) =
        sqlx::query_as("SELECT payload FROM event_outbox WHERE subject = 'attempt.scored'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let ev: Event = serde_json::from_value(payload).unwrap();
    bus.publish(ev.clone()).await.unwrap();
    assert_eq!(bus.stream_messages().await.unwrap(), 3);

    // Redelivery: the same event under a new message ID (outside the dedupe window
    // in effect) reaches the consumer, which skips it via processed_events.
    let mut h = HeaderMap::new();
    h.insert(
        jetstream::HEADER_MSG_ID,
        format!("redelivery-{id}").as_str(),
    );
    bus.context()
        .publish_with_headers(
            layout.subject(subjects::ATTEMPT_SCORED),
            h,
            ev.to_json_bytes().unwrap().into(),
        )
        .await
        .unwrap()
        .await
        .unwrap();
    assert_eq!(bus.stream_messages().await.unwrap(), 4);
    // Wait until the durable consumer has acked everything.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let mut c = bus
            .context()
            .get_stream(&layout.stream)
            .await
            .unwrap()
            .get_consumer::<async_nats::jetstream::consumer::pull::Config>(
                jetstream::CONSUMER_ENGINE,
            )
            .await
            .unwrap();
        let info = c.info().await.unwrap();
        if info.num_pending == 0 && info.num_ack_pending == 0 && info.delivered.stream_sequence >= 4
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "consumer did not catch up"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(snapshot(&pool).await, before, "redelivery changed nothing");
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM skill_evidence")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 2);
    c1.abort();
    c2.abort();
    bus.delete_stream().await.unwrap();
}
