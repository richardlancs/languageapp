//! Phase 2 (P2-BE-1, P2-BE-2): sessions, placement, real progress, prosody and
//! coach endpoints, coach streaming over the hub, and the event pipeline
//! (outbox -> bus -> learner consumer -> mastery.updated), including redelivery,
//! duplicate and replay. Uses `FakeEngine`, so nothing depends on the real
//! engine's maths.

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use clearspeak_core::pipeline::Applied;
use clearspeak_events::{Event, EventPublisher, PublishError};
use common::{Opts, POLICY, Resp, Session, TestApp, app, contract, seed_item};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const AUDIO: &[u8] = b"RIFF-fake-audio-bytes-for-the-passthrough-normaliser-0123456789";

async fn seed_bank(pool: &PgPool) -> Vec<Uuid> {
    let mut ids = Vec::new();
    for (cid, kind, text, skills) in [
        (
            "mp-th-s-0001",
            "minimal_pair",
            "think / sink",
            &["contrast:TH-S", "phone:TH"][..],
        ),
        ("w-th-0001", "word", "thin", &["phone:TH"][..]),
        ("w-ih-0001", "word", "sit", &["phone:IH"][..]),
        (
            "p-th-0001",
            "phrase",
            "thank you",
            &["phone:TH", "phone:IH"][..],
        ),
    ] {
        ids.push(seed_item(pool, cid, kind, text, skills, &["ja"]).await);
    }
    ids
}

async fn setup(pool: &PgPool, opts: Opts) -> (TestApp, Session, Vec<Uuid>) {
    let t = app(pool.clone(), opts);
    let items = seed_bank(pool).await;
    let s = t.register("learner@example.com").await;
    (t, s, items)
}

fn post(path: &str, s: &Session, body: Option<Value>, key: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token));
    if let Some(k) = key {
        b = b.header("idempotency-key", k);
    }
    match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    }
}

/// Multipart attempt for an item in a session; waits until it is scored.
async fn record(t: &TestApp, s: &Session, item: &str, session: &str) -> String {
    let mut rx = t.state.hub.subscribe(s.user_id);
    let boundary = "XcsBoundary9";
    let mut body = Vec::new();
    for (k, v) in [("item_id", item), ("session_id", session)] {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(AUDIO);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/attempts")
        .header(header::AUTHORIZATION, format!("Bearer {}", s.token))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let r = t.send(req).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:#}", r.body);
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let frames = TestApp::wait_done(&mut rx, &id).await;
    assert_eq!(frames.last().unwrap()["type"], "attempt.result");
    id
}

fn item_of(r: &Resp) -> String {
    r.body["choice"]["item_id"].as_str().unwrap().to_owned()
}

async fn count(pool: &PgPool, sql: &str) -> i64 {
    let (n,): (i64,) = sqlx::query_as(sql).fetch_one(pool).await.unwrap();
    n
}

async fn mastery_snapshot(pool: &PgPool) -> Vec<(String, Value)> {
    sqlx::query_as("SELECT skill_id::text, state FROM mastery_states ORDER BY skill_id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn session_flow_next_reserves_until_scored_then_skip_and_end(pool: PgPool) {
    let (t, s, _) = setup(&pool, Opts::default()).await;
    let r = t
        .send(post(
            "/v1/sessions",
            &s,
            Some(json!({"kind": "practice", "time_budget_s": 300})),
            Some("sess-key-0001"),
        ))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:#}", r.body);
    contract().assert_schema("Session", &r.body);
    assert_eq!(r.body["time_budget_s"], 300);
    assert_eq!(r.body["status"], "active");
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    // Idempotent replay returns the same session.
    let again = t
        .send(post(
            "/v1/sessions",
            &s,
            Some(json!({"kind": "practice", "time_budget_s": 300})),
            Some("sess-key-0001"),
        ))
        .await;
    assert_eq!(again.status, StatusCode::CREATED);
    assert_eq!(again.body["session_id"], sid.as_str());

    let n1 = t.get(&format!("/v1/sessions/{sid}/next"), &s).await;
    assert_eq!(n1.status, StatusCode::OK, "{:#}", n1.body);
    contract().assert_schema("SessionNext", &n1.body);
    assert_eq!(n1.body["done"], false);
    assert_eq!(n1.body["item"]["id"], n1.body["choice"]["item_id"]);
    // Re-served until it has a scored attempt.
    let n1b = t.get(&format!("/v1/sessions/{sid}/next"), &s).await;
    assert_eq!(item_of(&n1b), item_of(&n1));

    let first = item_of(&n1);
    let attempt = record(&t, &s, &first, &sid).await;
    let n2 = t.get(&format!("/v1/sessions/{sid}/next"), &s).await;
    assert_ne!(item_of(&n2), first);
    assert_eq!(n2.body["steps_done"], 1);
    let sess = t.get(&format!("/v1/sessions/{sid}"), &s).await;
    contract().assert_schema("Session", &sess.body);
    assert_eq!(sess.body["steps"][0]["attempt_id"], attempt.as_str());
    assert_eq!(sess.body["steps"][0]["overall_0_100"], 62);

    // Skip moves on; target is 3 items, so the third pick is the last one.
    let n3 = t
        .send(post(&format!("/v1/sessions/{sid}/skip"), &s, None, None))
        .await;
    assert_eq!(n3.status, StatusCode::OK, "{:#}", n3.body);
    contract().assert_schema("SessionNext", &n3.body);
    assert_ne!(item_of(&n3), item_of(&n2));
    let done = t
        .send(post(&format!("/v1/sessions/{sid}/skip"), &s, None, None))
        .await;
    assert_eq!(done.body["done"], true);
    assert_eq!(done.body["choice"], Value::Null);
    contract().assert_schema("SessionNext", &done.body);

    let end = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None, None))
        .await;
    assert_eq!(end.status, StatusCode::OK, "{:#}", end.body);
    contract().assert_schema("SessionSummary", &end.body);
    assert_eq!(end.body["items_completed"], 1);
    assert_eq!(end.body["average_overall_0_100"], 62);
    let end2 = t
        .send(post(&format!("/v1/sessions/{sid}/end"), &s, None, None))
        .await;
    assert_eq!(end2.body, end.body, "end is idempotent");
    t.settle().await;
    let completed = t
        .events
        .events()
        .into_iter()
        .filter(|e| matches!(e, Event::SessionCompleted(x) if x.session_id.to_string() == sid))
        .count();
    assert_eq!(completed, 1);
    t.get(&format!("/v1/sessions/{sid}/next"), &s)
        .await
        .assert_problem(409, "invalid_state");

    // A new session abandons the active one; others' sessions are 404.
    let a = t
        .send(post(
            "/v1/sessions",
            &s,
            Some(json!({"kind": "review"})),
            None,
        ))
        .await;
    let b = t
        .send(post(
            "/v1/sessions",
            &s,
            Some(json!({"kind": "practice"})),
            None,
        ))
        .await;
    let a_id = a.body["session_id"].as_str().unwrap();
    let a_now = t.get(&format!("/v1/sessions/{a_id}"), &s).await;
    assert_eq!(a_now.body["status"], "abandoned");
    contract().assert_schema("Session", &a_now.body);
    let other = t.register("other@example.com").await;
    t.get(
        &format!("/v1/sessions/{}", b.body["session_id"].as_str().unwrap()),
        &other,
    )
    .await
    .assert_problem(404, "not_found");
    let summary = t.get("/v1/progress/summary", &s).await;
    assert_eq!(summary.body["active_session_id"], b.body["session_id"]);

    // Validation.
    t.send(post(
        "/v1/sessions",
        &s,
        Some(json!({"kind": "placement"})),
        None,
    ))
    .await
    .assert_problem(422, "validation_failed");
    t.send(post(
        "/v1/sessions",
        &s,
        Some(json!({"kind": "practice", "time_budget_s": 10, "focus_skills": ["nope"]})),
        None,
    ))
    .await
    .assert_problem(422, "validation_failed");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn pipeline_updates_mastery_once_despite_redelivery_and_replays_identically(pool: PgPool) {
    let (t, s, items) = setup(&pool, Opts::default()).await;
    let r = t
        .send(post(
            "/v1/sessions",
            &s,
            Some(json!({"kind": "practice"})),
            None,
        ))
        .await;
    let sid = r.body["session_id"].as_str().unwrap().to_owned();
    let mut attempts = Vec::new();
    for _ in 0..2 {
        let n = t.get(&format!("/v1/sessions/{sid}/next"), &s).await;
        attempts.push(record(&t, &s, &item_of(&n), &sid).await);
    }
    // And one free-practice attempt outside a session.
    let free = t
        .multipart_attempt(&s, items[3], AUDIO, "audio/wav", None)
        .await;
    assert_eq!(free.status, StatusCode::ACCEPTED);
    let mut rx = t.state.hub.subscribe(s.user_id);
    let free_id = free.body["attempt_id"].as_str().unwrap().to_owned();
    let st = t.get(&format!("/v1/attempts/{free_id}"), &s).await;
    if st.body["status"] != "scored" {
        TestApp::wait_done(&mut rx, &free_id).await;
    }
    t.settle().await;

    // mastery_states for every item skill; one evidence row per (attempt, skill).
    let snap = mastery_snapshot(&pool).await;
    let skills: Vec<&str> = snap.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(skills, ["contrast:TH-S", "phone:IH", "phone:TH"]);
    let evidence = count(&pool, "SELECT count(*) FROM skill_evidence").await;
    let processed = count(
        &pool,
        "SELECT count(*) FROM processed_events WHERE consumer = 'engine-learner'",
    )
    .await;
    assert_eq!(processed, 3);
    let updates: Vec<Event> = t
        .events
        .events()
        .into_iter()
        .filter(|e| matches!(e, Event::MasteryUpdated(_)))
        .collect();
    assert_eq!(
        updates.len() as i64,
        evidence,
        "one mastery.updated per (attempt, skill)"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM event_outbox WHERE published_at IS NULL"
        )
        .await,
        0
    );

    // Redelivery (lost ack) and a duplicate publish change nothing.
    let scored: Vec<Event> = t
        .events
        .events()
        .into_iter()
        .filter(|e| matches!(e, Event::AttemptScored(_)))
        .collect();
    assert_eq!(scored.len(), 3);
    let deliveries = t.events.deliveries();
    for e in &scored {
        t.events.redeliver(e.clone());
        t.events.publish(e.clone()).await.unwrap();
    }
    t.settle().await;
    assert!(t.events.deliveries() >= deliveries + 3);
    assert_eq!(mastery_snapshot(&pool).await, snap);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM skill_evidence").await,
        evidence
    );
    let Event::AttemptScored(first) = &scored[0] else {
        unreachable!()
    };
    assert_eq!(
        t.state.core.apply_attempt_scored(first).await.unwrap(),
        Applied::Duplicate
    );

    // Replaying the stream from scratch, twice, yields identical mastery state.
    for _ in 0..2 {
        for table in [
            "processed_events",
            "skill_evidence",
            "mastery_daily",
            "mastery_states",
        ] {
            sqlx::query(&format!("DELETE FROM {table}"))
                .execute(&pool)
                .await
                .unwrap();
        }
        for e in &scored {
            let Event::AttemptScored(x) = e else {
                unreachable!()
            };
            assert!(matches!(
                t.state.core.apply_attempt_scored(x).await.unwrap(),
                Applied::Updated(_)
            ));
        }
        assert_eq!(mastery_snapshot(&pool).await, snap);
    }

    // Progress reads the model.
    let skills = t.get("/v1/progress/skills", &s).await;
    assert_eq!(skills.status, StatusCode::OK);
    contract().assert_schema("SkillProgressList", &skills.body);
    assert_eq!(skills.body["is_stub"], false);
    let th = skills.body["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["skill_id"] == "phone:TH")
        .unwrap()
        .clone();
    assert_eq!(th["display_name"], "The TH sound");
    assert_eq!(th["attempts"], 3);
    // FakeEngine: Beta(1, 1) plus three successes of 0.62.
    assert!((th["p_mastery"].as_f64().unwrap() - 2.86 / 5.0).abs() < 1e-4);
    let hist = t
        .get(
            "/v1/progress/skills/phone:TH/history?days=7&tz=Asia/Tokyo",
            &s,
        )
        .await;
    assert_eq!(hist.status, StatusCode::OK, "{:#}", hist.body);
    contract().assert_schema("SkillHistory", &hist.body);
    assert_eq!(hist.body["points"].as_array().unwrap().len(), 1);
    assert_eq!(hist.body["points"][0]["attempts"], 3);
    let summary = t.get("/v1/progress/summary?tz=Asia/Tokyo", &s).await;
    contract().assert_schema("ProgressSummary", &summary.body);
    assert_eq!(summary.body["is_stub"], false);
    assert_eq!(summary.body["attempts_total"], 3);
    assert_eq!(summary.body["average_overall_0_100"], 62);
    assert_eq!(summary.body["streak"]["current_days"], 1);
    assert_eq!(summary.body["streak"]["practiced_today"], true);
    assert_eq!(summary.body["streak"]["timezone"], "Asia/Tokyo");
    // P5-UX-8 fields: a first day, done, nothing frozen.
    assert_eq!(summary.body["streak"]["at_risk"], false);
    assert_eq!(summary.body["streak"]["freeze_used_this_week"], false);
    assert_eq!(summary.body["streak"]["freeze_covered_yesterday"], false);
    assert_eq!(summary.body["streak"]["repair_needed_today"], false);
    // Lowest mastery first: contrast:TH-S has one 0.62 observation.
    assert_eq!(summary.body["focus_skills"][0], "contrast:TH-S");
    // Dashboard plan P1-7: the last takes' recording quality.
    assert_eq!(summary.body["recent_recordings"]["checked"], 3);
    assert!(summary.body["recent_recordings"]["noisy"].as_u64().unwrap() <= 3);

    // Dashboard plan P2-10: recent read-aloud takes, newest first, with verdict counts.
    let recent = t.get("/v1/me/recent-attempts", &s).await;
    assert_eq!(recent.status, StatusCode::OK, "{:#}", recent.body);
    contract().assert_schema("RecentAttemptList", &recent.body);
    let takes = recent.body["attempts"].as_array().unwrap();
    assert_eq!(takes.len(), 3);
    let times: Vec<&str> = takes
        .iter()
        .map(|x| x["scored_at"].as_str().unwrap())
        .collect();
    assert!(
        times.windows(2).all(|w| w[0] >= w[1]),
        "newest first: {times:?}"
    );
    for x in takes {
        let judged = x["sounds_judged"].as_u64().unwrap();
        assert!(
            x["sounds_close"].as_u64().unwrap() + x["sounds_different"].as_u64().unwrap() <= judged
        );
    }
    let one = t.get("/v1/me/recent-attempts?limit=1", &s).await;
    assert_eq!(one.body["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(one.body["attempts"][0], takes[0]);
    t.get("/v1/me/recent-attempts?limit=0", &s)
        .await
        .assert_problem(400, "bad_request");
    let act = t.get("/v1/progress/activity?days=30", &s).await;
    contract().assert_schema("Activity", &act.body);
    assert_eq!(act.body["days"][0]["attempts"], 3);
    assert!(act.body["days"][0]["minutes"].as_i64().unwrap() >= 1);

    // Bad input.
    t.get("/v1/progress/summary?tz=Mars/Olympus", &s)
        .await
        .assert_problem(400, "bad_request");
    t.get("/v1/progress/activity?days=0", &s)
        .await
        .assert_problem(400, "bad_request");
    t.get("/v1/progress/skills/phone:ZH/history", &s)
        .await
        .assert_problem(404, "not_found");
    t.get("/v1/progress/skills/nope/history", &s)
        .await
        .assert_problem(400, "bad_request");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn placement_flow_initialises_model_once(pool: PgPool) {
    let (t, s, _) = setup(&pool, Opts::default()).await;
    let start = t.send(post("/v1/placement", &s, None, None)).await;
    assert_eq!(start.status, StatusCode::CREATED, "{:#}", start.body);
    contract().assert_schema("PlacementStep", &start.body);
    assert_eq!(start.body["status"], "in_progress");
    assert_eq!(start.body["max_items"], 3);
    let pid = start.body["placement_id"].as_str().unwrap().to_owned();
    let mut step = start.body.clone();

    // A placement is not a learning session.
    t.get(&format!("/v1/sessions/{pid}"), &s)
        .await
        .assert_problem(404, "not_found");

    let answer = |a: &str| {
        post(
            &format!("/v1/placement/{pid}/answers"),
            &s,
            Some(json!({"attempt_id": a})),
            None,
        )
    };
    for i in 0..3 {
        let item = step["choice"]["item_id"].as_str().unwrap().to_owned();
        // GET re-serves the same probe.
        let cur = t.get(&format!("/v1/placement/{pid}"), &s).await;
        assert_eq!(cur.body["choice"]["item_id"], item.as_str());
        let a = record(&t, &s, &item, &pid).await;
        let r = t.send(answer(&a)).await;
        assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
        contract().assert_schema("PlacementStep", &r.body);
        assert_eq!(r.body["items_answered"], i + 1);
        // Idempotent on attempt_id.
        let again = t.send(answer(&a)).await;
        assert_eq!(again.body["items_answered"], i + 1);
        step = r.body;
    }
    assert_eq!(step["status"], "done");
    assert_eq!(step["result"]["items_answered"], 3);
    assert!(step["result"]["focus_skills"].as_array().unwrap().len() <= 3);
    let done = t.get(&format!("/v1/placement/{pid}"), &s).await;
    assert_eq!(done.body["status"], "done");
    contract().assert_schema("PlacementStep", &done.body);

    // Wrong attempts are 409.
    t.send(answer(&Uuid::new_v4().to_string()))
        .await
        .assert_problem(409, "invalid_state");

    t.settle().await;
    let placed = t
        .events
        .events()
        .into_iter()
        .filter(|e| matches!(e, Event::PlacementCompleted(x) if x.placement_id.to_string() == pid))
        .count();
    assert_eq!(placed, 1);
    // The model comes from the placement; the learner consumer skipped placement attempts.
    assert!(!mastery_snapshot(&pool).await.is_empty());
    assert_eq!(count(&pool, "SELECT count(*) FROM skill_evidence").await, 0);
    let summary = t.get("/v1/progress/summary", &s).await;
    assert_eq!(summary.body["placement_done"], true);

    // After a finished one, Start begins a new check (a retake). Starting again while it is
    // open resumes it: same placement, same pending probe, no restart from item 1.
    let p2 = t.send(post("/v1/placement", &s, None, None)).await;
    assert_eq!(p2.status, StatusCode::CREATED);
    assert_ne!(p2.body["placement_id"].as_str().unwrap(), pid);
    let p2_id = p2.body["placement_id"].as_str().unwrap().to_owned();
    let item = p2.body["choice"]["item_id"].as_str().unwrap().to_owned();
    let a = record(&t, &s, &item, &p2_id).await;
    let answered = t
        .send(post(
            &format!("/v1/placement/{p2_id}/answers"),
            &s,
            Some(json!({"attempt_id": a})),
            None,
        ))
        .await;
    assert_eq!(answered.body["items_answered"], 1);
    let p3 = t.send(post("/v1/placement", &s, None, None)).await;
    assert_eq!(p3.status, StatusCode::OK, "{:#}", p3.body);
    contract().assert_schema("PlacementStep", &p3.body);
    assert_eq!(p3.body["placement_id"], p2_id.as_str());
    assert_eq!(p3.body["items_answered"], 1);
    assert_eq!(
        p3.body["choice"]["item_id"],
        answered.body["choice"]["item_id"]
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn coach_streams_after_result_and_prosody_is_served(pool: PgPool) {
    let (t, s, items) = setup(&pool, Opts::default()).await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(&s, items[0], AUDIO, "audio/wav", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let mut seen_result = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let done = loop {
        let msg = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .unwrap()
            .unwrap();
        let v: Value = serde_json::from_str(&msg).unwrap();
        if v["payload"]["attempt_id"] != id.as_str() {
            continue;
        }
        contract().assert_ws(&v);
        match v["type"].as_str().unwrap() {
            "attempt.result" => seen_result = true,
            "coach.delta" => assert!(seen_result, "coach after scores"),
            "coach.done" => {
                assert!(seen_result, "coach after scores");
                break v;
            }
            _ => {}
        }
    };
    let coach = t.get(&format!("/v1/attempts/{id}/coach"), &s).await;
    assert_eq!(coach.status, StatusCode::OK, "{:#}", coach.body);
    contract().assert_schema("CoachMessage", &coach.body);
    assert_eq!(coach.body, done["payload"]);

    let p = t.get(&format!("/v1/attempts/{id}/prosody"), &s).await;
    assert_eq!(p.status, StatusCode::OK, "{:#}", p.body);
    contract().assert_schema("ProsodyDetail", &p.body);
    assert_eq!(p.body["attempt_id"], id.as_str());
    assert_eq!(p.body["learner_f0_hz"][0], Value::Null);

    let other = t.register("other@example.com").await;
    t.get(&format!("/v1/attempts/{id}/prosody"), &other)
        .await
        .assert_problem(404, "not_found");
    t.get(&format!("/v1/attempts/{id}/coach"), &other)
        .await
        .assert_problem(404, "not_found");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn coach_off_sends_no_coach_frames(pool: PgPool) {
    let (t, s, items) = setup(
        &pool,
        Opts {
            coach: None,
            ..Opts::default()
        },
    )
    .await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(&s, items[0], AUDIO, "audio/wav", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    while let Ok(m) = rx.try_recv() {
        assert!(!m.contains("coach."), "unexpected {m}");
    }
    t.get(&format!("/v1/attempts/{id}/coach"), &s)
        .await
        .assert_problem(404, "not_found");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn analytics_sink_only_stores_consented_users(pool: PgPool) {
    let (t, s, items) = setup(&pool, Opts::default()).await;
    let other = t.register("other@example.com").await;
    let r = t
        .json(
            Method::PATCH,
            "/v1/me",
            Some(&s),
            json!({"consents": [{"type": "analytics", "policy_version": POLICY, "granted": true}]}),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    for who in [&s, &other] {
        let mut rx = t.state.hub.subscribe(who.user_id);
        let r = t
            .multipart_attempt(who, items[1], AUDIO, "audio/wav", None)
            .await;
        TestApp::wait_done(&mut rx, r.body["attempt_id"].as_str().unwrap()).await;
    }
    t.settle().await;
    let mine: (i64,) = sqlx::query_as("SELECT count(*) FROM analytics_events WHERE user_id = $1")
        .bind(s.user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let theirs: (i64,) = sqlx::query_as("SELECT count(*) FROM analytics_events WHERE user_id = $1")
        .bind(other.user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    // attempt.scored + one mastery.updated per skill (phone:TH).
    assert_eq!(mine.0, 2);
    assert_eq!(theirs.0, 0);
}

/// Fails the first `n` publishes.
struct Flaky {
    inner: clearspeak_events::bus::InProcessBus,
    fail: std::sync::atomic::AtomicU32,
}

#[async_trait::async_trait]
impl EventPublisher for Flaky {
    async fn publish(&self, event: Event) -> Result<(), PublishError> {
        use std::sync::atomic::Ordering::SeqCst;
        let n = self.fail.load(SeqCst);
        if n > 0 {
            self.fail.store(n - 1, SeqCst);
            return Err(PublishError("nats down".into()));
        }
        self.inner.publish(event).await
    }
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn outbox_keeps_events_until_the_bus_accepts_them(pool: PgPool) {
    let bus = clearspeak_events::bus::InProcessBus::default();
    let flaky = Arc::new(Flaky {
        inner: bus.clone(),
        fail: std::sync::atomic::AtomicU32::new(1_000),
    });
    let (t, s, items) = setup(
        &pool,
        Opts {
            publisher: Some(flaky.clone()),
            consumers: false,
            ..Opts::default()
        },
    )
    .await;
    let mut rx = t.state.hub.subscribe(s.user_id);
    let r = t
        .multipart_attempt(&s, items[1], AUDIO, "audio/wav", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    TestApp::wait_done(&mut rx, &id).await;
    // Scores reached the learner even though the bus is down. Wait for the
    // scoring task's own flush attempt, then try again ourselves.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let (n,): (i32,) = sqlx::query_as("SELECT attempts FROM event_outbox")
            .fetch_one(&pool)
            .await
            .unwrap();
        if n >= 1 {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(t.state.core.flush_outbox().await.is_err());
    assert_eq!(t.state.core.outbox_pending().await.unwrap(), 1);
    flaky.fail.store(0, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(t.state.core.flush_outbox().await.unwrap(), 1);
    assert_eq!(t.state.core.outbox_pending().await.unwrap(), 0);
    assert!(
        matches!(&bus.events()[..], [Event::AttemptScored(e)] if e.attempt_id.to_string() == id)
    );
}
