//! P1-BE-3: items, attempt creation (presigned + multipart), lifecycle,
//! idempotency, consent gating, scoring failures and audio retention.

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use clearspeak_core::fakes::{FakeScorer, FakeScorerMode};
use clearspeak_events::Event;
use common::{Opts, POLICY, Session, TestApp, app, contract, seed_item};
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
    let s = t.register("learner@example.com").await;
    (t, s, item)
}

async fn attempt_row(
    pool: &PgPool,
    id: &str,
) -> (String, Option<String>, bool, Option<time::OffsetDateTime>) {
    sqlx::query_as(
        "SELECT status, failure_code, audio_deleted_at IS NOT NULL, audio_retain_until FROM attempts WHERE id = $1::uuid",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn items_list_filter_paginate_and_get(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    seed_item(
        &pool,
        "w-l-0001",
        "word",
        "light",
        &["phone:L@onset"],
        &["ja", "ko"],
    )
    .await;
    seed_item(
        &pool,
        "s-r-0001",
        "sentence",
        "Red roses",
        &["contrast:L-R", "phone:R"],
        &["zh"],
    )
    .await;

    let all = t.get("/v1/items", &s).await;
    assert_eq!(all.status, StatusCode::OK);
    contract().assert_schema("ItemPage", &all.body);
    assert_eq!(all.body["items"].as_array().unwrap().len(), 3);
    assert_eq!(all.body["items"][0]["content_id"], "mp-th-s-0001");
    assert_eq!(all.body["next_cursor"], Value::Null);

    let ids = |r: &common::Resp| -> Vec<String> {
        r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["content_id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&t.get("/v1/items?type=word", &s).await), ["w-l-0001"]);
    assert_eq!(
        ids(&t.get("/v1/items?phoneme=TH", &s).await),
        ["mp-th-s-0001"]
    );
    assert_eq!(
        ids(&t.get("/v1/items?phoneme=L", &s).await),
        ["s-r-0001", "w-l-0001"]
    );
    assert_eq!(ids(&t.get("/v1/items?l1=ko", &s).await), ["w-l-0001"]);
    assert_eq!(
        ids(&t.get("/v1/items?skill=contrast:L-R", &s).await),
        ["s-r-0001"]
    );
    assert_eq!(
        ids(&t.get("/v1/items?l1=zh&type=sentence", &s).await),
        ["s-r-0001"]
    );

    let p1 = t.get("/v1/items?limit=2", &s).await;
    assert_eq!(ids(&p1).len(), 2);
    let cursor = p1.body["next_cursor"].as_str().unwrap().to_owned();
    let p2 = t
        .get(&format!("/v1/items?limit=2&cursor={cursor}"), &s)
        .await;
    assert_eq!(ids(&p2), ["w-l-0001"]);
    assert_eq!(p2.body["next_cursor"], Value::Null);

    for bad in [
        "type=song",
        "level=D1",
        "phoneme=XX",
        "limit=0",
        "limit=101",
        "skill=phone:th",
        "cursor=%%%",
        "cursor=",
    ] {
        t.get(&format!("/v1/items?{bad}"), &s)
            .await
            .assert_problem(400, "bad_request");
    }

    let one = t.get(&format!("/v1/items/{item}"), &s).await;
    assert_eq!(one.status, StatusCode::OK);
    contract().assert_schema("Item", &one.body);
    assert_eq!(one.body["words"][0]["us"], json!(["TH", "IH1", "NG", "K"]));
    assert_eq!(one.body["meta"]["contrast"]["a"], "TH");
    assert_eq!(one.body["meta"]["uk_needs_review"], true);
    assert_eq!(one.body["phones_uk"], "TH IH1 NG K / S IH1 NG K");
    let cfg = t
        .send(
            Request::builder()
                .uri("/v1/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(cfg.status, StatusCode::OK);
    contract().assert_schema("PublicConfig", &cfg.body);
    assert_eq!(cfg.body["oauth"]["google"], false);
    assert_eq!(one.body["reference_audio"][0]["voice"], "us-a");
    t.get(&format!("/v1/items/{}", Uuid::new_v4()), &s)
        .await
        .assert_problem(404, "not_found");
    t.get("/v1/items/not-a-uuid", &s)
        .await
        .assert_problem(400, "bad_request");
    let anon = t
        .send(
            Request::builder()
                .uri("/v1/items")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    anon.assert_problem(401, "unauthenticated");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn multipart_attempt_is_scored_pushed_persisted_and_audio_deleted(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(&s, item, AUDIO, "audio/webm;codecs=opus", None)
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:#}", r.body);
    contract().assert_schema("AttemptCreated", &r.body);
    assert_eq!(r.body["status"], "uploaded");
    assert_eq!(r.body["upload"], Value::Null);
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();

    let frames = TestApp::wait_done(&mut rx, &id).await;
    for f in &frames {
        contract().assert_ws(f);
    }
    let statuses: Vec<&str> = frames
        .iter()
        .filter_map(|f| f["payload"]["status"].as_str())
        .collect();
    assert_eq!(statuses, ["uploaded", "scoring", "scored"]);
    let result = frames.last().unwrap();
    assert_eq!(result["type"], "attempt.result");
    assert_eq!(result["payload"]["feedback"][0]["skill_id"], "phone:TH");

    let a = t.get(&format!("/v1/attempts/{id}"), &s).await;
    assert_eq!(a.status, StatusCode::OK);
    contract().assert_schema("Attempt", &a.body);
    assert_eq!(a.body["status"], "scored");
    assert_eq!(a.body["result"]["attempt_id"], id);
    assert_eq!(a.body["feedback"], result["payload"]["feedback"]);

    // Phone rows: phone:TH and contrast:TH-S for each TH, phone:IH for each IH (2 words).
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM phone_results")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 6);
    // No audio_storage consent: audio deleted after scoring. Deletion runs after
    // the result push, so wait for background work first.
    t.settle().await;
    let mut row = attempt_row(&pool, &id).await;
    for _ in 0..200 {
        if row.2 && t.blobs.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        row = attempt_row(&pool, &id).await;
    }
    let (status, _, deleted, retain) = row;
    assert_eq!(status, "scored");
    assert!(deleted);
    assert!(retain.unwrap() < time::OffsetDateTime::now_utc() + time::Duration::days(31));
    assert!(t.blobs.is_empty(), "blobs left: {}", t.blobs.len());
    assert!(
        t.events
            .events()
            .iter()
            .any(|e| matches!(e, Event::AttemptScored(x) if x.attempt_id.to_string() == id))
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn presigned_flow_upload_complete_is_idempotent(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .json(Method::POST, "/v1/attempts", Some(&s), json!({"item_id": item, "session_id": null, "audio": {"content_type": "audio/webm", "size_bytes": AUDIO.len()}}))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    contract().assert_schema("AttemptCreated", &r.body);
    assert_eq!(r.body["status"], "created");
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let complete = |id: &str| {
        Request::builder()
            .method(Method::POST)
            .uri(format!("/v1/attempts/{id}/upload-complete"))
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .body(Body::empty())
            .unwrap()
    };
    // Nothing uploaded yet.
    t.send(complete(&id))
        .await
        .assert_problem(409, "invalid_state");

    let url = r.body["upload"]["url"].as_str().unwrap();
    let path = url.strip_prefix("http://127.0.0.1:8080").unwrap();
    let put = |ct: &str, body: &'static [u8]| {
        Request::builder()
            .method(Method::PUT)
            .uri(path)
            .header(header::CONTENT_TYPE, ct)
            .body(Body::from(body))
            .unwrap()
    };
    t.send(put("audio/ogg", AUDIO))
        .await
        .assert_problem(403, "forbidden");
    assert_eq!(
        t.send(put("audio/webm", AUDIO)).await.status,
        StatusCode::OK
    );

    let c = t.send(complete(&id)).await;
    assert_eq!(c.status, StatusCode::ACCEPTED, "{:#}", c.body);
    contract().assert_schema("Attempt", &c.body);
    TestApp::wait_done(&mut rx, &id).await;
    let again = t.send(complete(&id)).await;
    assert_eq!(again.status, StatusCode::OK);
    contract().assert_schema("Attempt", &again.body);
    assert_eq!(again.body["status"], "scored");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn idempotency_key_replays_and_detects_reuse(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let body = json!({"item_id": item, "audio": {"content_type": "audio/wav", "size_bytes": 1000}});
    let send = |b: Value, key: &str| {
        Request::builder()
            .method(Method::POST)
            .uri("/v1/attempts")
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .header(header::CONTENT_TYPE, "application/json")
            .header("idempotency-key", key)
            .body(Body::from(b.to_string()))
            .unwrap()
    };
    let a = t.send(send(body.clone(), "key-0000001")).await;
    let b = t.send(send(body.clone(), "key-0000001")).await;
    assert_eq!(a.status, StatusCode::CREATED);
    assert_eq!(b.status, StatusCode::CREATED);
    assert_eq!(a.body["attempt_id"], b.body["attempt_id"]);
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let mut other = body.clone();
    other["audio"]["size_bytes"] = json!(2000);
    t.send(send(other, "key-0000001"))
        .await
        .assert_problem(409, "idempotency_key_reused");
    t.send(send(body, "short"))
        .await
        .assert_problem(400, "bad_request");

    // Multipart replay: same key and bytes -> same attempt, scored once.
    let mut rx = t.state.hub.subscribe(s.user_id);
    let m1 = t
        .multipart_attempt(&s, item, AUDIO, "audio/webm", Some("mp-key-0001"))
        .await;
    assert_eq!(m1.status, StatusCode::ACCEPTED);
    let id = m1.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    let m2 = t
        .multipart_attempt(&s, item, AUDIO, "audio/webm", Some("mp-key-0001"))
        .await;
    assert_eq!(m2.status, StatusCode::ACCEPTED);
    assert_eq!(m2.body["attempt_id"], m1.body["attempt_id"]);
    let (results,): (i64,) = sqlx::query_as("SELECT count(*) FROM attempt_results")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(results, 1);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn consent_and_age_gate_recording(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let body = json!({"item_id": item, "audio": {"content_type": "audio/webm"}});
    sqlx::query("UPDATE users SET age_confirmed_at = NULL")
        .execute(&pool)
        .await
        .unwrap();
    t.json(Method::POST, "/v1/attempts", Some(&s), body.clone())
        .await
        .assert_problem(403, "age_not_confirmed");
    t.multipart_attempt(&s, item, AUDIO, "audio/webm", None)
        .await
        .assert_problem(403, "age_not_confirmed");

    let patch = |b: Value| {
        Request::builder()
            .method(Method::PATCH)
            .uri("/v1/me")
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .header(header::CONTENT_TYPE, "application/merge-patch+json")
            .body(Body::from(b.to_string()))
            .unwrap()
    };
    let r = t.send(patch(json!({"age_confirmed": true}))).await;
    assert_eq!(r.body["age_confirmed"], true);
    assert_eq!(
        t.json(Method::POST, "/v1/attempts", Some(&s), body.clone())
            .await
            .status,
        StatusCode::CREATED
    );

    t.send(patch(json!({"consents": [{"type": "audio_processing", "policy_version": POLICY, "granted": false}]}))).await;
    t.json(Method::POST, "/v1/attempts", Some(&s), body.clone())
        .await
        .assert_problem(403, "consent_required");
    t.send(patch(json!({"consents": [{"type": "audio_processing", "policy_version": POLICY, "granted": true}]}))).await;
    assert_eq!(
        t.json(Method::POST, "/v1/attempts", Some(&s), body)
            .await
            .status,
        StatusCode::CREATED
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn attempts_are_private_and_inputs_are_checked(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let r = t
        .json(
            Method::POST,
            "/v1/attempts",
            Some(&s),
            json!({"item_id": item, "audio": {"content_type": "audio/webm"}}),
        )
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let other = t.register("other@example.com").await;
    t.get(&format!("/v1/attempts/{id}"), &other)
        .await
        .assert_problem(404, "not_found");
    let own = t.get(&format!("/v1/attempts/{id}"), &s).await;
    contract().assert_schema("Attempt", &own.body);
    assert_eq!(own.body["status"], "created");

    let post = |b: Value| t.json(Method::POST, "/v1/attempts", Some(&s), b);
    post(json!({"item_id": item, "audio": {"content_type": "audio/mpeg"}}))
        .await
        .assert_problem(415, "unsupported_media_type");
    post(
        json!({"item_id": item, "audio": {"content_type": "audio/webm", "size_bytes": 3_000_000}}),
    )
    .await
    .assert_problem(422, "validation_failed");
    post(json!({"item_id": Uuid::new_v4(), "audio": {"content_type": "audio/webm"}}))
        .await
        .assert_problem(404, "not_found");
    post(json!({"item_id": item, "session_id": Uuid::new_v4(), "audio": {"content_type": "audio/webm"}}))
        .await
        .assert_problem(404, "not_found");
    post(json!({"audio": {"content_type": "audio/webm"}}))
        .await
        .assert_problem(422, "validation_failed");
    t.multipart_attempt(&s, item, AUDIO, "audio/mpeg", None)
        .await
        .assert_problem(415, "unsupported_media_type");
    let big = vec![1u8; 2 * 1024 * 1024 + 1];
    let r = t
        .multipart_attempt(&s, item, &big, "audio/webm", None)
        .await;
    r.assert_problem(413, "payload_too_large");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn rejected_audio_fails_cleanly(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    // Multipart: rejected before any attempt row exists.
    let r = t
        .multipart_attempt(&s, item, b"SILENT....", "audio/webm", None)
        .await;
    r.assert_problem(422, "audio_silent");
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // Presigned: the attempt moves to failed and its audio is deleted.
    let c = t
        .json(
            Method::POST,
            "/v1/attempts",
            Some(&s),
            json!({"item_id": item, "audio": {"content_type": "audio/webm"}}),
        )
        .await;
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
    let done = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/attempts/{id}/upload-complete"))
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .body(Body::empty())
        .unwrap();
    t.send(done).await.assert_problem(422, "audio_silent");
    let a = t.get(&format!("/v1/attempts/{id}"), &s).await;
    contract().assert_schema("Attempt", &a.body);
    assert_eq!(a.body["status"], "failed");
    assert_eq!(a.body["failure"]["code"], "audio_silent");
    let (_, code, deleted, _) = attempt_row(&pool, &id).await;
    assert_eq!(code.as_deref(), Some("audio_silent"));
    assert!(deleted);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn scoring_timeout_and_unavailable_fail_with_retry_message(pool: PgPool) {
    let scorer = Arc::new(FakeScorer::new(FakeScorerMode::Hang, Duration::ZERO));
    let opts = Opts {
        scorer: scorer.clone(),
        scoring_timeout: Duration::from_millis(150),
        ..Opts::default()
    };
    let (t, s, item) = setup(&pool, opts).await;
    let mut rx = t.state.hub.subscribe(s.user_id);

    let r = t
        .multipart_attempt(&s, item, AUDIO, "audio/webm", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let frames = TestApp::wait_done(&mut rx, &id).await;
    let last = frames.last().unwrap();
    contract().assert_ws(last);
    assert_eq!(last["payload"]["failure"]["code"], "scoring_timeout");
    assert_eq!(last["payload"]["failure"]["retryable"], true);
    let a = t.get(&format!("/v1/attempts/{id}"), &s).await;
    contract().assert_schema("Attempt", &a.body);
    assert_eq!(
        a.body["failure"]["detail"],
        "Scoring took too long. Please try again."
    );
    assert!(
        attempt_row(&pool, &id).await.2,
        "failed attempts keep no audio"
    );

    scorer.set_mode(FakeScorerMode::Unavailable);
    let r = t
        .multipart_attempt(&s, item, AUDIO, "audio/webm", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let frames = TestApp::wait_done(&mut rx, &id).await;
    assert_eq!(
        frames.last().unwrap()["payload"]["failure"]["code"],
        "scoring_unavailable"
    );
    assert_eq!(
        attempt_row(&pool, &id).await.1.as_deref(),
        Some("scoring_unavailable")
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn audio_storage_consent_keeps_audio(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    let patch = Request::builder()
        .method(Method::PATCH)
        .uri("/v1/me")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(header::CONTENT_TYPE, "application/merge-patch+json")
        .body(Body::from(json!({"consents": [{"type": "audio_storage", "policy_version": POLICY, "granted": true}]}).to_string()))
        .unwrap();
    assert_eq!(t.send(patch).await.status, StatusCode::OK);
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(&s, item, AUDIO, "audio/webm", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    let (status, _, deleted, retain) = attempt_row(&pool, &id).await;
    assert_eq!(status, "scored");
    assert!(!deleted);
    assert!(retain.unwrap() > time::OffsetDateTime::now_utc() + time::Duration::days(300));
    assert_eq!(t.blobs.len(), 2, "original + normalised kept");

    // Revoking audio_storage shortens retention back to 30 days.
    let revoke = Request::builder()
        .method(Method::PATCH)
        .uri("/v1/me")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(header::CONTENT_TYPE, "application/merge-patch+json")
        .body(Body::from(json!({"consents": [{"type": "audio_storage", "policy_version": POLICY, "granted": false}]}).to_string()))
        .unwrap();
    t.send(revoke).await;
    let retain = attempt_row(&pool, &id).await.3.unwrap();
    assert!(retain < time::OffsetDateTime::now_utc() + time::Duration::days(31));
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn progress_counts_attempts(pool: PgPool) {
    let (t, s, item) = setup(&pool, Opts::default()).await;
    t.json(
        Method::POST,
        "/v1/attempts",
        Some(&s),
        json!({"item_id": item, "audio": {"content_type": "audio/webm"}}),
    )
    .await;
    let p = t.get("/v1/progress/summary", &s).await;
    contract().assert_schema("ProgressSummary", &p.body);
    assert_eq!(p.body["attempts_total"], 1);
    assert_eq!(p.body["is_stub"], false);
    let k = t.get("/v1/progress/skills", &s).await;
    contract().assert_schema("SkillProgressList", &k.body);
}
