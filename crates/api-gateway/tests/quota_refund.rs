//! FIX-004 / FIX-005 / FIX-010: the daily quota is charged only for takes that reach
//! scoring, refunded when scoring fails, never spent by placement items, and a
//! `quota_exceeded` problem carries structured data for the client.

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use clearspeak_core::fakes::{FakeScorer, FakeScorerMode};
use common::{Opts, Session, TestApp, app, contract, seed_item};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const AUDIO: &[u8] = b"RIFF-fake-audio-bytes-for-the-passthrough-normaliser-0123456789";

async fn setup(pool: &PgPool, opts: Opts) -> (TestApp, Session, Uuid) {
    let t = app(pool.clone(), opts);
    let item = seed_item(
        pool,
        "mp-th-s-0001",
        "minimal_pair",
        "think / sink",
        &["contrast:TH-S", "phone:TH"],
        &["ja", "zh"],
    )
    .await;
    for (cid, kind, text, skills) in [
        ("w-th-0001", "word", "thin", &["phone:TH"][..]),
        ("w-ih-0001", "word", "sit", &["phone:IH"][..]),
        (
            "p-th-0001",
            "phrase",
            "thank you",
            &["phone:TH", "phone:IH"][..],
        ),
    ] {
        seed_item(pool, cid, kind, text, skills, &["ja"]).await;
    }
    let s = t.register("quota@example.com").await;
    (t, s, item)
}

/// Today's `attempts` counter in the profile zone (UTC here).
async fn used(pool: &PgPool, user: Uuid) -> i32 {
    sqlx::query_scalar(
        "SELECT coalesce(sum(used), 0)::int FROM usage_daily WHERE user_id = $1 AND kind = 'attempts'",
    )
    .bind(user)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn attempt(
    t: &TestApp,
    s: &Session,
    item: Uuid,
    audio: &[u8],
    session: Option<&str>,
    key: Option<&str>,
) -> common::Resp {
    let boundary = "XcsBoundary9";
    let mut body = Vec::new();
    let mut fields = vec![("item_id", item.to_string())];
    if let Some(sid) = session {
        fields.push(("session_id", sid.to_owned()));
    }
    for (k, v) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let mut b = Request::builder()
        .method(Method::POST)
        .uri("/v1/attempts")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        );
    if let Some(k) = key {
        b = b.header("idempotency-key", k);
    }
    t.send(b.body(Body::from(body)).unwrap()).await
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn silent_and_too_long_takes_cost_nothing(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    attempt(&t, &s, item, b"SILENT....", None, None)
        .await
        .assert_problem(422, "audio_silent");
    // Far longer than "think / sink" needs (fake audio: 32 bytes per ms): audio_too_long,
    // not a scoring deadline that every resend would hit again (FIX-010).
    let long = vec![7u8; 32 * 20_000];
    let r = attempt(&t, &s, item, &long, None, None).await;
    r.assert_problem(422, "audio_too_long");
    assert_eq!(used(&pool, s.user_id).await, 0);
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn scored_take_counts_once_even_when_retried(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = attempt(&t, &s, item, AUDIO, None, Some("quota-key-0001")).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:#}", r.body);
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    assert_eq!(used(&pool, s.user_id).await, 1);
    // The same request again replays the stored answer and charges nothing.
    let again = attempt(&t, &s, item, AUDIO, None, Some("quota-key-0001")).await;
    assert_eq!(again.body["attempt_id"], id.as_str());
    assert_eq!(used(&pool, s.user_id).await, 1);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn scoring_failure_is_refunded_once(pool: PgPool) {
    let scorer = Arc::new(FakeScorer::new(FakeScorerMode::Unavailable, Duration::ZERO));
    let (t, s, item) = setup(
        &pool,
        Opts {
            scorer,
            ..Opts::default()
        },
    )
    .await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = attempt(&t, &s, item, AUDIO, None, Some("quota-key-0002")).await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let frames = TestApp::wait_done(&mut rx, &id).await;
    assert_eq!(
        frames.last().unwrap()["payload"]["failure"]["code"],
        "scoring_unavailable"
    );
    assert_eq!(used(&pool, s.user_id).await, 0);
    // A retry with the same key replays the 202 and does not charge or refund again.
    let again = attempt(&t, &s, item, AUDIO, None, Some("quota-key-0002")).await;
    assert_eq!(again.body["attempt_id"], id.as_str());
    assert_eq!(used(&pool, s.user_id).await, 0);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn presigned_take_is_charged_then_refunded_when_it_fails_validation(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let c = t
        .json(
            Method::POST,
            "/v1/attempts",
            Some(&s),
            json!({"item_id": item, "audio": {"content_type": "audio/webm"}}),
        )
        .await;
    assert_eq!(c.status, StatusCode::CREATED, "{:#}", c.body);
    assert_eq!(used(&pool, s.user_id).await, 1);
    let id = c.body["attempt_id"].as_str().unwrap().to_owned();
    let path = c.body["upload"]["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://127.0.0.1:8080")
        .unwrap()
        .to_owned();
    let put = Request::builder()
        .method(Method::PUT)
        .uri(path)
        .header(header::CONTENT_TYPE, "audio/webm")
        .body(Body::from("SILENT-audio"))
        .unwrap();
    assert_eq!(t.send(put).await.status, StatusCode::OK);
    let done = || {
        Request::builder()
            .method(Method::POST)
            .uri(format!("/v1/attempts/{id}/upload-complete"))
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .body(Body::empty())
            .unwrap()
    };
    t.send(done()).await.assert_problem(422, "audio_silent");
    assert_eq!(used(&pool, s.user_id).await, 0);
    // Completing again is refused (failed) and refunds nothing more.
    t.send(done()).await.assert_problem(409, "invalid_state");
    assert_eq!(used(&pool, s.user_id).await, 0);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn placement_items_do_not_count(pool: PgPool) {
    let (t, s, _) = setup(&pool, Opts::default()).await;
    let start = t
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/placement")
                .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(start.status, StatusCode::CREATED, "{:#}", start.body);
    let pid = start.body["placement_id"].as_str().unwrap().to_owned();
    let item = Uuid::parse_str(start.body["choice"]["item_id"].as_str().unwrap()).unwrap();
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = attempt(&t, &s, item, AUDIO, Some(&pid), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:#}", r.body);
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    assert_eq!(used(&pool, s.user_id).await, 0);
    // The same item outside the placement does count.
    let r = attempt(&t, &s, item, AUDIO, None, None).await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    assert_eq!(used(&pool, s.user_id).await, 1);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn quota_problem_carries_limit_used_and_reset(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    sqlx::query(
        "INSERT INTO usage_daily (user_id, day, kind, used) VALUES ($1, (now() AT TIME ZONE 'UTC')::date, 'attempts', 30)",
    )
    .bind(s.user_id)
    .execute(&pool)
    .await
    .unwrap();
    let r = attempt(&t, &s, item, AUDIO, None, None).await;
    r.assert_problem(402, "quota_exceeded");
    let q: &Value = &r.body["quota"];
    assert_eq!(q["kind"], "attempts");
    assert_eq!(q["used"], 30);
    assert_eq!(q["limit"], 30);
    assert!(q["resets_at"].as_str().is_some_and(|x| x.ends_with('Z')));
    contract().assert_schema("QuotaDetail", q);
}
