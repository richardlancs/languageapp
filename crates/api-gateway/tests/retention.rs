//! Security hardening: audio retention enforcement, consent-revocation purge and the
//! upload size check.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use bytes::Bytes;
use clearspeak_core::ports::BlobStore as _;
use common::{Opts, POLICY, Session, TestApp, app, seed_item};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

const AUDIO: &[u8] = b"RIFF-fake-audio-bytes-for-the-passthrough-normaliser-0123456789";

async fn setup(pool: &PgPool) -> (TestApp, Session, Uuid) {
    let t = app(pool.clone(), Opts::default());
    let item = seed_item(
        pool,
        "mp-th-s-0001",
        "minimal_pair",
        "think / sink",
        &["contrast:TH-S", "phone:TH"],
        &["ja"],
    )
    .await;
    let s = t.register("learner@example.com").await;
    (t, s, item)
}

async fn consent(t: &TestApp, s: &Session, kind: &str, granted: bool) -> StatusCode {
    let patch = Request::builder()
        .method(Method::PATCH)
        .uri("/v1/me")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(header::CONTENT_TYPE, "application/merge-patch+json")
        .body(Body::from(
            json!({"consents": [{"type": kind, "policy_version": POLICY, "granted": granted}]})
                .to_string(),
        ))
        .unwrap();
    t.send(patch).await.status
}

/// Record with `audio_storage` consent so the recordings are kept after scoring.
async fn keep_one_recording(t: &TestApp, s: &Session, item: Uuid) -> String {
    assert_eq!(consent(t, s, "audio_storage", true).await, StatusCode::OK);
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(s, item, AUDIO, "audio/webm", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    assert_eq!(t.blobs.len(), 2, "original + normalised kept");
    id
}

async fn deleted_at_set(pool: &PgPool, id: &str) -> bool {
    sqlx::query_scalar("SELECT audio_deleted_at IS NOT NULL FROM attempts WHERE id = $1::uuid")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn revoking_audio_storage_deletes_stored_blobs(pool: PgPool) {
    let (t, s, item) = setup(&pool).await;
    let id = keep_one_recording(&t, &s, item).await;
    assert_eq!(
        consent(&t, &s, "audio_storage", false).await,
        StatusCode::OK
    );
    assert!(t.blobs.is_empty(), "blobs must be gone right away");
    assert!(deleted_at_set(&pool, &id).await);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn revoking_audio_processing_deletes_stored_blobs(pool: PgPool) {
    let (t, s, item) = setup(&pool).await;
    let id = keep_one_recording(&t, &s, item).await;
    assert_eq!(
        consent(&t, &s, "audio_processing", false).await,
        StatusCode::OK
    );
    assert!(t.blobs.is_empty());
    assert!(deleted_at_set(&pool, &id).await);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn sweeper_deletes_expired_audio_and_is_idempotent(pool: PgPool) {
    let (t, s, item) = setup(&pool).await;
    let expired = keep_one_recording(&t, &s, item).await;
    // A second recording that is still within retention must survive the sweep.
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(&s, item, AUDIO, "audio/webm", None)
        .await;
    let fresh = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &fresh).await;
    assert_eq!(t.blobs.len(), 4);

    sqlx::query(
        "UPDATE attempts SET audio_retain_until = now() - interval '1 minute' WHERE id = $1::uuid",
    )
    .bind(&expired)
    .execute(&pool)
    .await
    .unwrap();

    let stats = t.state.core.sweep_retention().await.unwrap();
    assert_eq!((stats.deleted, stats.failed), (1, 0));
    assert_eq!(t.blobs.len(), 2);
    assert!(deleted_at_set(&pool, &expired).await);
    assert!(!deleted_at_set(&pool, &fresh).await);

    let again = t.state.core.sweep_retention().await.unwrap();
    assert_eq!((again.deleted, again.failed), (0, 0));
    assert_eq!(t.blobs.len(), 2);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn sweeper_removes_abandoned_created_attempts(pool: PgPool) {
    let (t, s, item) = setup(&pool).await;
    let r = t
        .json(Method::POST, "/v1/attempts", Some(&s), json!({"item_id": item, "session_id": null, "audio": {"content_type": "audio/webm", "size_bytes": AUDIO.len()}}))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    t.blobs
        .put(
            &format!("audio/{}/{id}/original", s.user_id),
            Bytes::from_static(AUDIO),
            "audio/webm",
        )
        .await
        .unwrap();

    // Too young: untouched.
    assert_eq!(t.state.core.sweep_retention().await.unwrap().deleted, 0);
    assert_eq!(t.blobs.len(), 1);

    sqlx::query("UPDATE attempts SET created_at = now() - interval '2 hours' WHERE id = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(t.state.core.sweep_retention().await.unwrap().deleted, 1);
    assert!(t.blobs.is_empty());
    assert!(deleted_at_set(&pool, &id).await);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn oversized_upload_is_rejected_by_size_and_deleted(pool: PgPool) {
    let (t, s, item) = setup(&pool).await;
    let r = t
        .json(Method::POST, "/v1/attempts", Some(&s), json!({"item_id": item, "session_id": null, "audio": {"content_type": "audio/webm", "size_bytes": AUDIO.len()}}))
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    // The presigned PUT cannot cap the size on S3, so the object may be arbitrarily large.
    t.blobs
        .put(
            &format!("audio/{}/{id}/original", s.user_id),
            Bytes::from(vec![0u8; 3 * 1024 * 1024]),
            "audio/webm",
        )
        .await
        .unwrap();
    let complete = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/attempts/{id}/upload-complete"))
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .body(Body::empty())
        .unwrap();
    t.send(complete)
        .await
        .assert_problem(413, "payload_too_large");
    assert!(t.blobs.is_empty(), "oversized object must be deleted");
    assert!(deleted_at_set(&pool, &id).await);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn responses_carry_hardening_headers(pool: PgPool) {
    let (t, s, _) = setup(&pool).await;
    let health = t
        .send(Request::get("/healthz").body(Body::empty()).unwrap())
        .await;
    assert_eq!(health.headers["x-content-type-options"], "nosniff");
    let me = t.get("/v1/me", &s).await;
    assert_eq!(me.headers["x-content-type-options"], "nosniff");
    assert_eq!(me.headers["cache-control"], "no-store");
    let missing = t
        .send(Request::get("/nope").body(Body::empty()).unwrap())
        .await;
    assert_eq!(missing.headers["x-content-type-options"], "nosniff");
}
