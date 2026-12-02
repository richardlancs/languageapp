//! A free-speech take that fails before it is scored (silent, undecodable, a scoring
//! error) does not use up the learner's free-speech allowance, as for read drills
//! (`quota_refund.rs`).

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use clearspeak_core::Phase3Deps;
use clearspeak_core::fakes::{FakeFreeSpeech, FakeFreeSpeechMode};
use common::{Opts, Session, TestApp, app, seed_item};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

const AUDIO: &[u8] = b"RIFF-fake-audio-bytes-for-the-passthrough-normaliser-0123456789";

async fn setup(pool: &PgPool, fs: Arc<FakeFreeSpeech>) -> (TestApp, Session, Uuid) {
    let t = app(
        pool.clone(),
        Opts {
            phase3: Phase3Deps {
                free_speech: fs,
                ..Phase3Deps::default()
            },
            ..Opts::default()
        },
    );
    let item = seed_item(
        pool,
        "pr-open-0001",
        "prompt",
        "Tell me about a project you worked on",
        &["phone:TH"],
        &["ja"],
    )
    .await;
    let s = t.register("freespeech-quota@example.com").await;
    (t, s, item)
}

async fn used(pool: &PgPool, user: Uuid) -> i32 {
    sqlx::query_scalar(
        "SELECT coalesce(sum(used), 0)::int FROM usage_daily WHERE user_id = $1 AND kind = 'free_speech_seconds'",
    )
    .bind(user)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn upload(s: &Session, item: Uuid, audio: &[u8]) -> Request<Body> {
    let boundary = "XcsBoundary7";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"item_id\"\r\n\r\n{item}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Request::builder()
        .method(Method::POST)
        .uri("/v1/attempts")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn silent_upload_is_never_charged(pool: PgPool) {
    let (t, s, item) = setup(&pool, Arc::new(FakeFreeSpeech::default())).await;
    t.send(upload(&s, item, b"SILENT...."))
        .await
        .assert_problem(422, "audio_silent");
    assert_eq!(used(&pool, s.user_id).await, 0);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn scoring_error_gives_the_second_back_once(pool: PgPool) {
    let fs = Arc::new(FakeFreeSpeech::default());
    fs.set_mode(FakeFreeSpeechMode::Unavailable);
    let (t, s, item) = setup(&pool, fs).await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t.send(upload(&s, item, AUDIO)).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:#}", r.body);
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    let (status,): (String,) = sqlx::query_as("SELECT status FROM attempts WHERE id = $1::uuid")
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "failed");
    // The refund runs right after the failure is saved.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(used(&pool, s.user_id).await, 0);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn presigned_free_speech_take_is_refunded_when_it_fails_validation(pool: PgPool) {
    let (t, s, item) = setup(&pool, Arc::new(FakeFreeSpeech::default())).await;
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
    // Completing again is refused and refunds nothing more.
    t.send(done()).await.assert_problem(409, "invalid_state");
    assert_eq!(used(&pool, s.user_id).await, 0);
}
