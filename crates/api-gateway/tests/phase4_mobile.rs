//! Phase 4 backend: drill packs (interface 1), offline attempt batches (2), devices and
//! review reminders (3). Apple sign-in (4) is in `oidc.rs`.

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Method, Request, StatusCode, header};
use clearspeak_core::Phase4Deps;
use clearspeak_core::ports::BlobStore;
use clearspeak_core::push::{FakePush, PushError, PushHub, PushTarget};
use common::{Opts, Session, TestApp, app, contract, seed_item};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const AUDIO: &[u8] = b"RIFF-fake-audio-bytes-for-the-passthrough-normaliser-0123456789";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

async fn put_ref(t: &TestApp, content_id: &str, bytes: &'static [u8]) {
    t.blobs
        .put(
            &format!("ref/{content_id}/us-a.wav"),
            Bytes::from_static(bytes),
            "audio/wav",
        )
        .await
        .unwrap();
}

// ---------------------------------------------------------------- interface 1: drill packs

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn drill_pack_is_immutable_per_version_and_audio_is_verifiable(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("pack@example.com").await;
    for (i, (cid, skill)) in [
        ("a-0001", "phone:TH"),
        ("a-0002", "phone:S"),
        ("a-0003", "phone:R"),
    ]
    .into_iter()
    .enumerate()
    {
        seed_item(&pool, cid, "word", cid, &[skill], &["ja"]).await;
        put_ref(&t, cid, [&b"one"[..], &b"two"[..], &b"three"[..]][i]).await;
    }

    let r = t.get("/v1/drill-packs?size=5", &s).await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    contract().assert_schema("DrillPack", &r.body);
    assert_eq!(
        r.headers.get(header::CACHE_CONTROL).unwrap(),
        "private, no-store"
    );
    assert_eq!(r.body["items"].as_array().unwrap().len(), 3);
    assert_eq!(r.body["audio"].as_array().unwrap().len(), 3);
    for a in r.body["audio"].as_array().unwrap() {
        // The digest matches the stored object.
        let item = r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == a["item_id"])
            .unwrap();
        let bytes: &[u8] = match item["content_id"].as_str().unwrap() {
            "a-0001" => b"one",
            "a-0002" => b"two",
            _ => b"three",
        };
        assert_eq!(a["bytes"], bytes.len());
        assert_eq!(
            a["sha256"],
            hex(&clearspeak_core::security::sha256(bytes)),
            "{a:#}"
        );
        assert_eq!(a["accent"], "us");
    }
    assert!(
        r.body["items"][0]["reference_audio"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Same inputs: same pack and version, same creation time.
    let again = t.get("/v1/drill-packs?size=5", &s).await;
    assert_eq!(again.body["pack_id"], r.body["pack_id"]);
    assert_eq!(again.body["version"], r.body["version"]);
    assert_eq!(again.body["created_at"], r.body["created_at"]);
    assert_eq!(again.body["items"], r.body["items"]);

    // The stored manifest never changes: still one row, and it holds no URLs.
    let (n, manifest): (i64, Value) =
        sqlx::query_as("SELECT count(*), min(manifest::text)::jsonb FROM drill_packs")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(n, 1);
    assert!(!manifest.to_string().contains("http"), "{manifest}");

    // A new item changes the version (same pack_id); the old version stays stored.
    seed_item(&pool, "a-0004", "word", "a-0004", &["phone:L"], &["ja"]).await;
    put_ref(&t, "a-0004", b"four").await;
    let v2 = t.get("/v1/drill-packs?size=5", &s).await;
    assert_eq!(v2.body["pack_id"], r.body["pack_id"]);
    assert_ne!(v2.body["version"], r.body["version"]);
    assert_eq!(v2.body["items"].as_array().unwrap().len(), 4);
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM drill_packs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 2);

    // Another size or accent is another pack; the UK accent has no seeded audio.
    let other = t.get("/v1/drill-packs?size=6", &s).await;
    assert_ne!(other.body["pack_id"], r.body["pack_id"]);
    let uk = t.get("/v1/drill-packs?accent=uk&size=5", &s).await;
    assert_eq!(uk.status, StatusCode::OK);
    assert!(uk.body["audio"].as_array().unwrap().is_empty());

    // Packs are per learner.
    let s2 = t.register("pack2@example.com").await;
    let theirs = t.get("/v1/drill-packs?size=5", &s2).await;
    assert_ne!(theirs.body["pack_id"], r.body["pack_id"]);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn drill_pack_uses_due_skills_then_the_fixed_fallback(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("due@example.com").await;
    for n in 1..=8 {
        let cid = format!("w-{n:04}");
        let skill = if n == 8 { "phone:R" } else { "phone:S" };
        seed_item(&pool, &cid, "word", &cid, &[skill], &["ja"]).await;
        put_ref(&t, &cid, b"x").await;
    }
    make_due(&pool, s.user_id, "phone:R").await;

    let ids = |r: &common::Resp| -> Vec<String> {
        r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["content_id"].as_str().unwrap().to_owned())
            .collect()
    };
    let r = t.get("/v1/drill-packs?size=5", &s).await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    let got = ids(&r);
    assert_eq!(got.len(), 5);
    // The last item is the only one for the due skill: it is in the pack even though the
    // content-ID order alone would leave it out.
    assert!(got.contains(&"w-0008".to_owned()), "{got:?}");
    // The rest is the fixed fallback in content-ID order.
    assert_eq!(&got[..4], ["w-0001", "w-0002", "w-0003", "w-0004"]);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn drill_pack_validates_input_and_needs_a_session(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("v@example.com").await;
    t.send(
        Request::builder()
            .uri("/v1/drill-packs")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .assert_problem(401, "unauthenticated");
    for bad in ["size=4", "size=51", "size=x", "accent=fr", "l1=JA", "l1=1"] {
        t.get(&format!("/v1/drill-packs?{bad}"), &s)
            .await
            .assert_problem(400, "bad_request");
    }
    // No items at all.
    t.get("/v1/drill-packs", &s)
        .await
        .assert_problem(404, "not_found");
}

async fn make_due(pool: &PgPool, user_id: Uuid, skill: &str) {
    let state: clearspeak_domain::MasteryState = serde_json::from_value(json!({
        "user_id": user_id, "skill_id": skill, "p_mastery": 0.3, "uncertainty": 0.2,
        "stability": 1.0, "difficulty": 5.0, "attempts": 3,
        "last_practiced_at": "2026-11-20T10:00:00Z", "due_at": "2026-11-21T10:00:00Z",
        "alpha": 1.0, "beta": 2.0, "reps": 1, "lapses": 0, "trend": null
    }))
    .unwrap();
    clearspeak_store::repo::learner::upsert_state(pool, &state)
        .await
        .unwrap();
}

// ---------------------------------------------------------------- interface 2: offline batch

struct Part<'a> {
    name: String,
    ct: Option<&'a str>,
    body: Vec<u8>,
}

async fn batch(t: &TestApp, s: &Session, parts: Vec<Part<'_>>) -> common::Resp {
    let boundary = "XcsBatch9";
    let mut body = Vec::new();
    for p in parts {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n",
                p.name
            )
            .as_bytes(),
        );
        if let Some(ct) = p.ct {
            body.extend_from_slice(format!("Content-Type: {ct}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(&p.body);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    t.send(
        Request::builder()
            .method(Method::POST)
            .uri("/v1/attempts/batch")
            .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(body))
            .unwrap(),
    )
    .await
}

fn attempts_part(v: Value) -> Part<'static> {
    Part {
        name: "attempts".into(),
        ct: Some("application/json"),
        body: v.to_string().into_bytes(),
    }
}

fn audio_part(id: Uuid) -> Part<'static> {
    Part {
        name: format!("audio_{id}"),
        ct: Some("audio/wav"),
        body: AUDIO.to_vec(),
    }
}

async fn wait_scored(t: &TestApp, s: &Session, attempt_id: &str) -> Value {
    for _ in 0..200 {
        let r = t.get(&format!("/v1/attempts/{attempt_id}"), s).await;
        if r.body["status"] == "scored" || r.body["status"] == "failed" {
            return r.body;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("attempt {attempt_id} not scored");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn offline_batch_is_idempotent_and_the_server_rescores(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("batch@example.com").await;
    let item = seed_item(&pool, "w-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    let (c1, c2) = (Uuid::new_v4(), Uuid::new_v4());
    let local = json!({ "model_version": "mobile-0", "first_pass": true, "phones": [{ "phone": "TH", "verdict": "correct" }] });
    let list = json!([
        { "client_attempt_id": c1, "item_id": item, "recorded_at": "2026-11-27T10:00:00Z", "local_result": local },
        { "client_attempt_id": c2, "item_id": item, "recorded_at": "2026-11-27T10:01:00Z" },
    ]);

    let r = batch(
        &t,
        &s,
        vec![attempts_part(list.clone()), audio_part(c1), audio_part(c2)],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    let res = r.body.as_array().unwrap();
    assert_eq!(res.len(), 2);
    for (x, c) in res.iter().zip([c1, c2]) {
        contract().assert_schema("OfflineAttemptResult", x);
        assert_eq!(x["client_attempt_id"], c.to_string());
        assert_eq!(x["error"], Value::Null);
        assert!(x["attempt_id"].is_string());
    }
    assert_ne!(res[0]["attempt_id"], res[1]["attempt_id"]);

    // Scored by the server through the normal pipeline; the local verdicts are not in it.
    let a1 = res[0]["attempt_id"].as_str().unwrap().to_owned();
    let done = wait_scored(&t, &s, &a1).await;
    assert_eq!(done["status"], "scored", "{done:#}");
    contract().assert_schema("Attempt", &done);
    assert!(!done.to_string().contains("mobile-0"));
    let (stored,): (Value,) =
        sqlx::query_as("SELECT local_result FROM offline_attempts WHERE client_attempt_id = $1")
            .bind(c1)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, local);

    // Resending the whole batch (and without audio) gives the same attempts, no new rows.
    let again = batch(&t, &s, vec![attempts_part(list.clone())]).await;
    assert_eq!(again.status, StatusCode::OK, "{:#}", again.body);
    for (x, y) in again.body.as_array().unwrap().iter().zip(res) {
        assert_eq!(x["attempt_id"], y["attempt_id"]);
        assert_ne!(x["status"], "rejected");
    }
    let (n_attempts,): (i64,) = sqlx::query_as("SELECT count(*) FROM attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    let (n_links,): (i64,) = sqlx::query_as("SELECT count(*) FROM offline_attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((n_attempts, n_links), (2, 2));

    // Another learner cannot see or reuse them.
    let s2 = t.register("batch2@example.com").await;
    t.get(&format!("/v1/attempts/{a1}"), &s2)
        .await
        .assert_problem(404, "not_found");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn offline_batch_reports_per_entry_errors_and_rejects_malformed_batches(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("bad@example.com").await;
    let item = seed_item(&pool, "w-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    let (ok, no_audio, bad_item, bad_type) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let list = json!([
        { "client_attempt_id": ok, "item_id": item, "recorded_at": "2026-11-27T10:00:00Z" },
        { "client_attempt_id": no_audio, "item_id": item, "recorded_at": "2026-11-27T10:00:00Z" },
        { "client_attempt_id": bad_item, "item_id": Uuid::new_v4(), "recorded_at": "2026-11-27T10:00:00Z" },
        { "client_attempt_id": bad_type, "item_id": item, "recorded_at": "2026-11-27T10:00:00Z" },
    ]);
    let r = batch(
        &t,
        &s,
        vec![
            attempts_part(list),
            audio_part(ok),
            audio_part(bad_item),
            Part {
                name: format!("audio_{bad_type}"),
                ct: Some("text/plain"),
                body: b"nope".to_vec(),
            },
        ],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    let res = r.body.as_array().unwrap();
    for x in res {
        contract().assert_schema("OfflineAttemptResult", x);
    }
    assert!(res[0]["attempt_id"].is_string());
    let rejected = |i: usize, code: &str| {
        assert_eq!(res[i]["status"], "rejected", "{:#}", res[i]);
        assert_eq!(res[i]["attempt_id"], Value::Null);
        assert_eq!(res[i]["error"]["code"], code, "{:#}", res[i]);
    };
    rejected(1, "validation_failed");
    rejected(2, "not_found");
    rejected(3, "unsupported_media_type");
    assert_eq!(res[1]["error"]["retryable"], false);
    // A rejected entry leaves no link, so a corrected resend is accepted.
    let fixed = batch(
        &t,
        &s,
        vec![
            attempts_part(json!([{ "client_attempt_id": no_audio, "item_id": item, "recorded_at": "2026-11-27T10:00:00Z" }])),
            audio_part(no_audio),
        ],
    )
    .await;
    assert!(fixed.body[0]["attempt_id"].is_string(), "{:#}", fixed.body);

    // Whole-request errors.
    let one = |id: Uuid| json!({ "client_attempt_id": id, "item_id": item, "recorded_at": "2026-11-27T10:00:00Z" });
    let dup = Uuid::new_v4();
    batch(&t, &s, vec![attempts_part(json!([one(dup), one(dup)]))])
        .await
        .assert_problem(422, "validation_failed");
    let many: Vec<Value> = (0..21).map(|_| one(Uuid::new_v4())).collect();
    batch(&t, &s, vec![attempts_part(Value::Array(many))])
        .await
        .assert_problem(422, "validation_failed");
    batch(&t, &s, vec![attempts_part(json!([]))])
        .await
        .assert_problem(422, "validation_failed");
    batch(&t, &s, vec![audio_part(Uuid::new_v4())])
        .await
        .assert_problem(422, "validation_failed");
    batch(
        &t,
        &s,
        vec![Part {
            name: "attempts".into(),
            ct: Some("application/json"),
            body: b"{".to_vec(),
        }],
    )
    .await
    .assert_problem(400, "bad_request");
    batch(
        &t,
        &s,
        vec![attempts_part(json!([{ "client_attempt_id": "x", "item_id": item, "recorded_at": "2026-11-27T10:00:00Z" }]))],
    )
    .await
    .assert_problem(422, "validation_failed");
    batch(
        &t,
        &s,
        vec![attempts_part(json!([{ "client_attempt_id": Uuid::new_v4(), "item_id": item, "recorded_at": "2026-11-27T10:00:00Z", "local_result": "text" }]))],
    )
    .await
    .assert_problem(422, "validation_failed");
    let future = Uuid::new_v4();
    let r = batch(
        &t,
        &s,
        vec![
            attempts_part(json!([{ "client_attempt_id": future, "item_id": item, "recorded_at": "2999-01-01T00:00:00Z" }])),
            audio_part(future),
        ],
    )
    .await;
    assert_eq!(r.body[0]["status"], "rejected");
    // Unauthenticated.
    t.send(
        Request::builder()
            .method(Method::POST)
            .uri("/v1/attempts/batch")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
            .body(Body::from("--x--\r\n"))
            .unwrap(),
    )
    .await
    .assert_problem(401, "unauthenticated");
}

// ---------------------------------------------------------------- interface 3: devices

fn ios(token: &str) -> Value {
    json!({ "platform": "ios", "token": token, "locale": "ja", "time_zone": "Asia/Tokyo" })
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn devices_register_refresh_list_and_delete_with_ownership(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("dev@example.com").await;
    let other = t.register("dev2@example.com").await;

    let r = t
        .json(Method::POST, "/v1/devices", Some(&s), ios("tok-aaaaaaaa"))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    contract().assert_schema("Device", &r.body);
    assert_eq!(r.body["platform"], "ios");
    assert_eq!(r.body["locale"], "ja");
    assert!(!r.body.to_string().contains("tok-aaaaaaaa"));
    let id = r.body["id"].as_str().unwrap().to_owned();

    // Same token again refreshes it.
    let again = t
        .json(Method::POST, "/v1/devices", Some(&s), ios("tok-aaaaaaaa"))
        .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.body["id"], id);

    let list = t.get("/v1/devices", &s).await;
    assert_eq!(list.body["devices"].as_array().unwrap().len(), 1);
    assert_eq!(
        t.get("/v1/devices", &other).await.body["devices"],
        json!([])
    );

    // Another learner cannot delete it.
    t.json(
        Method::DELETE,
        &format!("/v1/devices/{id}"),
        Some(&other),
        Value::Null,
    )
    .await
    .assert_problem(404, "not_found");
    assert_eq!(
        t.get("/v1/devices", &s).await.body["devices"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let del = t
        .json(
            Method::DELETE,
            &format!("/v1/devices/{id}"),
            Some(&s),
            Value::Null,
        )
        .await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    t.json(
        Method::DELETE,
        &format!("/v1/devices/{id}"),
        Some(&s),
        Value::Null,
    )
    .await
    .assert_problem(404, "not_found");

    // Validation.
    for bad in [
        json!({ "platform": "windows", "token": "tok-bbbbbbbb" }),
        json!({ "platform": "ios" }),
        json!({ "platform": "ios", "token": "tok-bbbbbbbb", "locale": "fr" }),
        json!({ "platform": "ios", "token": "tok-bbbbbbbb", "time_zone": "Mars/Base" }),
        json!({ "platform": "web" }),
        json!({ "platform": "web", "web_push_subscription": { "endpoint": "https://evil.example/push", "keys": { "p256dh": "AAAA", "auth": "AAAA" } } }),
        json!({ "platform": "web", "web_push_subscription": { "endpoint": "http://fcm.googleapis.com/x", "keys": { "p256dh": "AAAA", "auth": "AAAA" } } }),
    ] {
        t.json(Method::POST, "/v1/devices", Some(&s), bad)
            .await
            .assert_problem(422, "validation_failed");
    }
    t.json(Method::POST, "/v1/devices", None, ios("tok-cccccccc"))
        .await
        .assert_problem(401, "unauthenticated");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn web_push_subscriptions_are_checked_against_the_endpoint_policy(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("web@example.com").await;
    let ua = ring_free_key();
    let sub = json!({ "platform": "web", "web_push_subscription": {
        "endpoint": "https://fcm.googleapis.com/fcm/send/abc",
        "keys": { "p256dh": ua.0, "auth": ua.1 } }, "locale": "en", "time_zone": "UTC" });
    let r = t.json(Method::POST, "/v1/devices", Some(&s), sub).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    assert_eq!(r.body["platform"], "web");
}

/// A syntactically valid subscription key pair: 65 bytes starting 0x04 and 16 bytes.
fn ring_free_key() -> (String, String) {
    let mut p = vec![4u8];
    p.extend((1..=64).map(|i| i as u8));
    (
        clearspeak_core::security::b64url(&p),
        clearspeak_core::security::b64url(&[7u8; 16]),
    )
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn reminder_settings_default_off_and_validate(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let s = t.register("rem@example.com").await;
    let g = t.get("/v1/me/reminders", &s).await;
    contract().assert_schema("ReminderSettings", &g.body);
    assert_eq!(g.body, json!({ "enabled": false, "local_time": "19:00" }));
    let p = t
        .json(
            Method::PUT,
            "/v1/me/reminders",
            Some(&s),
            json!({ "enabled": true, "local_time": "07:30" }),
        )
        .await;
    assert_eq!(p.status, StatusCode::OK, "{:#}", p.body);
    assert_eq!(
        t.get("/v1/me/reminders", &s).await.body,
        json!({ "enabled": true, "local_time": "07:30" })
    );
    for bad in ["7:30", "24:00", "07:60", "noon", ""] {
        t.json(
            Method::PUT,
            "/v1/me/reminders",
            Some(&s),
            json!({ "enabled": true, "local_time": bad }),
        )
        .await
        .assert_problem(422, "validation_failed");
    }
    // Opting out keeps the time.
    t.json(
        Method::PUT,
        "/v1/me/reminders",
        Some(&s),
        json!({ "enabled": false, "local_time": "07:30" }),
    )
    .await;
    assert_eq!(t.get("/v1/me/reminders", &s).await.body["enabled"], false);
}

// ---------------------------------------------------------------- reminder scheduler

fn push_app(pool: PgPool) -> (TestApp, Arc<FakePush>) {
    let fake = Arc::new(FakePush::default());
    let t = app(
        pool,
        Opts {
            phase4: Phase4Deps {
                push: PushHub::fake(fake.clone()),
                ..Phase4Deps::default()
            },
            ..Opts::default()
        },
    );
    (t, fake)
}

fn at(s: &str) -> time::OffsetDateTime {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).unwrap()
}

async fn opt_in(t: &TestApp, s: &Session, time: &str, tz: &str, token: &str) {
    t.json(
        Method::PUT,
        "/v1/me/reminders",
        Some(s),
        json!({ "enabled": true, "local_time": time }),
    )
    .await;
    let r = t
        .json(
            Method::POST,
            "/v1/devices",
            Some(s),
            json!({ "platform": "ios", "token": token, "locale": "ja", "time_zone": tz }),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
}

/// A scored take by `user_id` at the instant `when` (RFC 3339), on a fresh item.
async fn practiced(pool: &PgPool, user_id: Uuid, when: &str) {
    let item = seed_item(
        pool,
        &format!("w-r-{}", Uuid::new_v4().simple()),
        "word",
        "think",
        &["phone:TH"],
        &["ja"],
    )
    .await;
    // A scored take has a result; the streak counts takes scored above 0.
    sqlx::query(
        "WITH a AS (
             INSERT INTO attempts (user_id, item_id, status, scored_at)
             VALUES ($1, $2, 'scored', $3) RETURNING id
         )
         INSERT INTO attempt_results (attempt_id, result, overall_score, model_version, utterance_status)
         SELECT id, jsonb_build_object('attempt_id', id::text, 'overall_0_100', 70, 'model_version', 'm'), 70, 'm', 'matched'
         FROM a",
    )
    .bind(user_id)
    .bind(item)
    .bind(at(when))
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn reminders_go_out_once_a_day_at_the_learners_local_time_with_opt_in(pool: PgPool) {
    let (t, fake) = push_app(pool.clone());
    let core = &t.state.core;
    let s = t.register("r1@example.com").await;
    let quiet = t.register("r2@example.com").await;
    make_due(&pool, s.user_id, "phone:TH").await;
    make_due(&pool, quiet.user_id, "phone:TH").await;
    // A 1-day streak (Nov 27 in Tokyo) that Nov 28 can keep.
    practiced(&pool, s.user_id, "2026-11-27T03:00:00Z").await;
    practiced(&pool, quiet.user_id, "2026-11-27T03:00:00Z").await;
    opt_in(&t, &s, "19:00", "Asia/Tokyo", "tok-tokyo-001").await;
    // `quiet` has a device and due skills but never opted in.
    t.json(
        Method::POST,
        "/v1/devices",
        Some(&quiet),
        ios("tok-quiet-001"),
    )
    .await;

    // 09:30 UTC is 18:30 in Tokyo: not yet.
    let r = core
        .run_reminders(at("2026-11-28T09:30:00Z"))
        .await
        .unwrap();
    assert_eq!((r.considered, r.reminded), (0, 0));
    assert!(fake.sent().is_empty());

    // 10:05 UTC is 19:05 in Tokyo: sent, in the device's locale, to the opted-in learner only.
    let r = core
        .run_reminders(at("2026-11-28T10:05:00Z"))
        .await
        .unwrap();
    assert_eq!((r.considered, r.reminded, r.delivered), (1, 1, 1), "{r:?}");
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].0,
        PushTarget::Ios {
            token: "tok-tokyo-001".into()
        }
    );
    assert!(sent[0].1.title.contains("練習"), "{:?}", sent[0].1);
    assert!(sent[0].1.body.contains("1日連続"), "{:?}", sent[0].1);
    assert_eq!(sent[0].1.url, "/today");
    assert_eq!(sent[0].1.due_count, 1);

    // Later the same local day (and again): nothing more.
    for when in ["2026-11-28T10:06:00Z", "2026-11-28T11:30:00Z"] {
        let r = core.run_reminders(at(when)).await.unwrap();
        assert_eq!(r.reminded, 0, "{when}");
    }
    assert_eq!(fake.sent().len(), 1);
    let (log,): (i64,) = sqlx::query_as("SELECT count(*) FROM reminder_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(log, 1);

    // After the window closes (3 h) a missed day is not sent late.
    let r = core
        .run_reminders(at("2026-11-29T13:30:00Z"))
        .await
        .unwrap();
    assert_eq!(r.reminded, 0);
    // The next local day it is sent again: Nov 28 was missed, the week's freeze covers
    // it, so the streak is still alive and at risk.
    let r = core
        .run_reminders(at("2026-11-29T10:10:00Z"))
        .await
        .unwrap();
    assert_eq!(r.reminded, 1);
    assert_eq!(fake.sent().len(), 2);

    // Opting out stops it.
    t.json(
        Method::PUT,
        "/v1/me/reminders",
        Some(&s),
        json!({ "enabled": false, "local_time": "19:00" }),
    )
    .await;
    let r = core
        .run_reminders(at("2026-11-30T10:10:00Z"))
        .await
        .unwrap();
    assert_eq!(r.considered, 0);
    assert_eq!(fake.sent().len(), 2);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn a_late_evening_reminder_still_goes_out_after_local_midnight(pool: PgPool) {
    let (t, fake) = push_app(pool.clone());
    let core = &t.state.core;
    let s = t.register("late@example.com").await;
    make_due(&pool, s.user_id, "phone:TH").await;
    practiced(&pool, s.user_id, "2026-11-27T03:00:00Z").await;
    opt_in(&t, &s, "22:30", "Asia/Tokyo", "tok-late-0001").await;

    // 15:15 UTC is 00:15 the next day in Tokyo, 1 h 45 min after 22:30: inside the window.
    let r = core
        .run_reminders(at("2026-11-28T15:15:00Z"))
        .await
        .unwrap();
    assert_eq!(r.reminded, 1, "{r:?}");
    // It counts for the evening it was scheduled (Nov 28 local), not the new date.
    let (d,): (time::Date,) = sqlx::query_as("SELECT local_date FROM reminder_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(d.to_string(), "2026-11-28");
    // Not repeated later that night.
    let r = core
        .run_reminders(at("2026-11-28T15:40:00Z"))
        .await
        .unwrap();
    assert_eq!(r.reminded, 0);
    // The next evening's 22:30 slot is a new day.
    let r = core
        .run_reminders(at("2026-11-29T13:35:00Z"))
        .await
        .unwrap();
    assert_eq!(r.reminded, 1);
    assert_eq!(fake.sent().len(), 2);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn reminders_wait_for_an_alive_streak_and_drop_dead_devices(pool: PgPool) {
    let (t, fake) = push_app(pool.clone());
    let core = &t.state.core;
    let s = t.register("r3@example.com").await;
    opt_in(&t, &s, "19:00", "Asia/Tokyo", "tok-gone-0001").await;

    // No streak: not claimed, so a later pass the same day can decide again.
    let r = core
        .run_reminders(at("2026-11-28T10:05:00Z"))
        .await
        .unwrap();
    assert_eq!((r.considered, r.not_at_risk, r.reminded), (1, 1, 0));
    practiced(&pool, s.user_id, "2026-11-27T03:00:00Z").await;
    fake.fail_with(Some(PushError::Gone));
    let r = core
        .run_reminders(at("2026-11-28T10:20:00Z"))
        .await
        .unwrap();
    assert_eq!((r.reminded, r.delivered, r.removed), (1, 0, 1), "{r:?}");
    assert_eq!(t.get("/v1/devices", &s).await.body["devices"], json!([]));

    // A transient failure keeps the device and still counts as the day's attempt.
    let s2 = t.register("r4@example.com").await;
    practiced(&pool, s2.user_id, "2026-11-27T03:00:00Z").await;
    opt_in(&t, &s2, "19:00", "Asia/Tokyo", "tok-flaky-001").await;
    fake.fail_with(Some(PushError::Transport("down".into())));
    let r = core
        .run_reminders(at("2026-11-28T10:30:00Z"))
        .await
        .unwrap();
    assert_eq!((r.reminded, r.delivered, r.removed), (1, 0, 0), "{r:?}");
    assert_eq!(
        t.get("/v1/devices", &s2).await.body["devices"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// P5-UX-8 with a fake clock: a reminder only for an alive streak not yet kept today,
/// and at most one a day.
#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn reminders_only_go_out_when_the_streak_is_at_risk(pool: PgPool) {
    let (t, fake) = push_app(pool.clone());
    let core = &t.state.core;
    let done = t.register("ux8-done@example.com").await;
    let none = t.register("ux8-none@example.com").await;
    let lapsed = t.register("ux8-lapsed@example.com").await;
    let risk = t.register("ux8-risk@example.com").await;
    // Nov 27 12:00 and Nov 28 11:00 in Tokyo: practiced today.
    practiced(&pool, done.user_id, "2026-11-27T03:00:00Z").await;
    practiced(&pool, done.user_id, "2026-11-28T02:00:00Z").await;
    // `none` never practiced. `lapsed` stopped on Nov 20 (25 and 26 uncovered).
    practiced(&pool, lapsed.user_id, "2026-11-20T03:00:00Z").await;
    // Practiced yesterday (Nov 27) only: alive and at risk today.
    practiced(&pool, risk.user_id, "2026-11-26T03:00:00Z").await;
    practiced(&pool, risk.user_id, "2026-11-27T03:00:00Z").await;
    for (i, s) in [&done, &none, &lapsed, &risk].into_iter().enumerate() {
        opt_in(&t, s, "19:00", "Asia/Tokyo", &format!("tok-ux8-{i:05}")).await;
    }

    // Before the chosen time: nothing.
    let r = core
        .run_reminders(at("2026-11-28T09:55:00Z"))
        .await
        .unwrap();
    assert_eq!((r.considered, r.reminded), (0, 0));

    // 19:05 in Tokyo: exactly one reminder, for the at-risk streak.
    let r = core
        .run_reminders(at("2026-11-28T10:05:00Z"))
        .await
        .unwrap();
    assert_eq!(
        (r.considered, r.not_at_risk, r.reminded),
        (4, 3, 1),
        "{r:?}"
    );
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].0,
        PushTarget::Ios {
            token: "tok-ux8-00003".into()
        }
    );
    assert!(sent[0].1.body.contains("2日連続"), "{:?}", sent[0].1);

    // A second check the same day sends nothing more.
    let r = core
        .run_reminders(at("2026-11-28T10:35:00Z"))
        .await
        .unwrap();
    assert_eq!((r.considered, r.reminded), (3, 0), "{r:?}");
    assert_eq!(fake.sent().len(), 1);
    let (log,): (i64,) = sqlx::query_as("SELECT count(*) FROM reminder_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(log, 1);
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn config_reports_push_and_apple(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let r = t
        .send(
            Request::builder()
                .uri("/v1/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    contract().assert_schema("PublicConfig", &r.body);
    assert_eq!(r.body["oauth"]["apple"], false);
    assert_eq!(
        r.body["push"],
        json!({ "web": false, "web_push_public_key": null })
    );
    t.send(
        Request::builder()
            .method(Method::POST)
            .uri("/v1/auth/apple/native")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "identity_token": "x", "nonce": "12345678" }).to_string(),
            ))
            .unwrap(),
    )
    .await
    .assert_problem(404, "not_found");

    let on = app(
        pool,
        Opts {
            phase4: Phase4Deps {
                web_push_public_key: Some("BPublicKey".into()),
                ..Phase4Deps::default()
            },
            ..Opts::default()
        },
    );
    let r = on
        .send(
            Request::builder()
                .uri("/v1/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    contract().assert_schema("PublicConfig", &r.body);
    assert_eq!(
        r.body["push"],
        json!({ "web": true, "web_push_public_key": "BPublicKey" })
    );
}
