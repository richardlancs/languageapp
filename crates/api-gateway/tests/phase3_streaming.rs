//! Phase 3 end to end with fakes over a real socket: a 60 s streamed answer (partials,
//! final result, backpressure, per-chunk gateway overhead), a 5-turn conversation, the
//! stream error paths, and the Phase 3 HTTP endpoints against the contract.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use clearspeak_core::Phase3Deps;
use clearspeak_core::fakes::{FakeFreeSpeech, FakeFreeSpeechMode};
use clearspeak_domain::{CefrLevel, Scenario, ScenarioKind};
use common::{Opts, Session, TestApp, app, contract, seed_item};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use uuid::Uuid;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn serve(t: &TestApp) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = t.router.clone();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    addr
}

async fn connect(addr: SocketAddr, s: &Session) -> Ws {
    let mut req = format!("ws://{addr}/v1/ws").into_client_request().unwrap();
    req.headers_mut().insert(
        "authorization",
        format!("Bearer {}", s.token).parse().unwrap(),
    );
    req.headers_mut()
        .insert("sec-websocket-protocol", "clearspeak.v1".parse().unwrap());
    tokio_tungstenite::connect_async(req).await.unwrap().0
}

fn msg(kind: &str, payload: Value) -> Message {
    Message::Text(
        json!({ "type": kind, "id": Uuid::new_v4(), "ts": "2026-11-28T10:00:00Z", "payload": payload })
            .to_string()
            .into(),
    )
}

async fn next_json(ws: &mut Ws, secs: u64) -> Value {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(secs), ws.next())
            .await
            .expect("ws timeout")
            .expect("ws closed")
            .expect("ws error");
        if let Message::Text(t) = m {
            let v: Value = serde_json::from_str(t.as_str()).unwrap();
            contract().assert_ws(&v);
            return v;
        }
    }
}

/// Read messages until one matches `pred`; returns everything seen.
async fn until(ws: &mut Ws, secs: u64, pred: impl Fn(&Value) -> bool) -> Vec<Value> {
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_secs()
            .max(1);
        let v = next_json(ws, left).await;
        let done = pred(&v);
        seen.push(v);
        if done {
            return seen;
        }
    }
}

fn frame(seq: u32, pcm: &[u8]) -> Message {
    let mut b = seq.to_be_bytes().to_vec();
    b.extend_from_slice(pcm);
    Message::Binary(b.into())
}

async fn prompt_item(pool: &PgPool) -> Uuid {
    seed_item(
        pool,
        "pr-open-0001",
        "prompt",
        "Tell me about a project you worked on",
        &["phone:TH"],
        &["ja"],
    )
    .await
}

/// Stream `ms` of PCM in `chunk_ms` frames, keeping at most 5 s unacknowledged.
/// Returns (frames sent, partials seen, all messages, per-frame send times).
async fn stream_pcm(
    ws: &mut Ws,
    stream_id: Uuid,
    ms: u32,
    chunk_ms: u32,
) -> (u32, Vec<Value>, Duration) {
    let chunk = vec![1u8; (chunk_ms * 32) as usize];
    let frames = ms / chunk_ms;
    let mut acked_ms = 0u32;
    let mut seen = Vec::new();
    let started = Instant::now();
    for seq in 0..frames {
        // Backpressure: pause while more than 5 s is unacknowledged.
        while (seq * chunk_ms).saturating_sub(acked_ms) > 5_000 {
            let v = next_json(ws, 10).await;
            if v["type"] == "stream.ack" {
                acked_ms = v["payload"]["received_ms"].as_u64().unwrap() as u32;
            }
            seen.push(v);
        }
        ws.send(frame(seq, &chunk)).await.unwrap();
        // Stay under the inbound frame rate limit (100/s sustained).
        if seq % 4 == 3 {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }
    let sending = started.elapsed();
    ws.send(msg(
        "stream.end",
        json!({ "stream_id": stream_id, "last_seq": frames - 1 }),
    ))
    .await
    .unwrap();
    (frames, seen, sending)
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn sixty_second_streamed_answer_end_to_end(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let item = prompt_item(&pool).await;
    let s = t.register("stream@example.com").await;
    let addr = serve(&t).await;
    let mut ws = connect(addr, &s).await;

    // Baseline: ping round trip on the same socket.
    let mut rtt = Vec::new();
    for _ in 0..50 {
        let at = Instant::now();
        ws.send(msg("ping", json!({}))).await.unwrap();
        let v = next_json(&mut ws, 5).await;
        assert_eq!(v["type"], "pong");
        rtt.push(at.elapsed());
    }
    rtt.sort();

    let stream_id = Uuid::new_v4();
    ws.send(msg(
        "stream.start",
        json!({ "stream_id": stream_id, "task": "open_question", "item_id": item,
                "conversation_id": null, "attempt_id": null, "codec": "pcm16le16k" }),
    ))
    .await
    .unwrap();
    let ack = next_json(&mut ws, 5).await;
    assert_eq!(ack["type"], "stream.ack", "{ack:#}");
    assert!(ack["payload"]["received_seq"].is_null());
    assert_eq!(ack["payload"]["max_duration_ms"], 90_000);
    let attempt_id = ack["payload"]["attempt_id"].as_str().unwrap().to_owned();

    let (frames, mut seen, sending) = stream_pcm(&mut ws, stream_id, 60_000, 100).await;
    seen.extend(until(&mut ws, 20, |v| v["type"] == "free_speech.result").await);
    let partials: Vec<&Value> = seen
        .iter()
        .filter(|v| v["type"] == "stream.partial")
        .collect();
    let acks = seen.iter().filter(|v| v["type"] == "stream.ack").count();
    assert!(partials.len() >= 25, "{} partials", partials.len());
    // Words only grow from one partial to the next.
    let lens: Vec<usize> = partials
        .iter()
        .map(|p| p["payload"]["result"]["words"].as_array().unwrap().len())
        .collect();
    assert!(lens.windows(2).all(|w| w[0] <= w[1]), "{lens:?}");
    assert!(
        partials
            .iter()
            .all(|p| p["payload"]["result"]["is_partial"] == true)
    );
    let fin = seen.last().unwrap();
    assert_eq!(fin["payload"]["attempt_id"], attempt_id);
    assert_eq!(fin["payload"]["stream_id"], stream_id.to_string());
    let result = &fin["payload"]["result"];
    assert_eq!(result["duration_ms"], 60_000);
    assert_eq!(result["is_partial"], false);
    assert!(
        !result["low_confidence_regions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    contract().assert_schema("FreeSpeechResult", result);

    // Persisted and served; the attempt is scored; usage recorded (60 s).
    let r = t
        .get(&format!("/v1/attempts/{attempt_id}/free-speech"), &s)
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    contract().assert_schema("FreeSpeechResult", &r.body);
    // Same answer (floats may differ in the last digit after the jsonb round trip).
    assert_eq!(r.body["transcript"], result["transcript"]);
    assert_eq!(
        r.body["words"].as_array().unwrap().len(),
        result["words"].as_array().unwrap().len()
    );
    let a = t.get(&format!("/v1/attempts/{attempt_id}"), &s).await;
    assert_eq!(a.body["status"], "scored");
    contract().assert_schema("Attempt", &a.body);
    let e = t.get("/v1/billing/entitlements", &s).await;
    contract().assert_schema("EntitlementState", &e.body);
    let fs = e.body["usage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["kind"] == "free_speech_seconds")
        .unwrap()["used"]
        .as_u64()
        .unwrap();
    assert_eq!(fs, 60);
    t.settle().await;
    let (folded,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM processed_events WHERE dedupe_key = $1")
            .bind(format!("free_speech.scored:{attempt_id}"))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(folded >= 1);
    let tr = t.get("/v1/progress/intelligibility", &s).await;
    assert_eq!(tr.status, StatusCode::OK, "{:#}", tr.body);
    contract().assert_schema("IntelligibilityTrend", &tr.body);
    assert_eq!(tr.body["points"].as_array().unwrap().len(), 1);

    let per_frame = sending / frames;
    eprintln!(
        "60 s stream: {frames} frames of 100 ms in {sending:?} ({per_frame:?}/frame incl. backpressure waits), \
         {acks} acks, {} partials; ping rtt p50 {:?} p95 {:?}",
        partials.len(),
        rtt[rtt.len() / 2],
        rtt[rtt.len() * 95 / 100],
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn gateway_overhead_per_streamed_chunk(pool: PgPool) {
    let t = app(pool.clone(), Opts::default());
    let item = prompt_item(&pool).await;
    let s = t.register("overhead@example.com").await;
    let addr = serve(&t).await;
    let mut ws = connect(addr, &s).await;
    let stream_id = Uuid::new_v4();
    ws.send(msg(
        "stream.start",
        json!({ "stream_id": stream_id, "task": "open_question", "item_id": item,
                "conversation_id": null, "attempt_id": null, "codec": "pcm16le16k" }),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws, 5).await["type"], "stream.ack");
    // Lock-step: one 100 ms frame, then wait for its ack (every frame is acked once
    // 250 ms have passed, so sleep that long first). Overhead = ack latency.
    let chunk = vec![1u8; 3_200];
    let mut lat = Vec::new();
    for seq in 0..40u32 {
        tokio::time::sleep(Duration::from_millis(260)).await;
        let at = Instant::now();
        ws.send(frame(seq, &chunk)).await.unwrap();
        loop {
            let v = next_json(&mut ws, 5).await;
            if v["type"] == "stream.ack" && v["payload"]["received_seq"] == seq {
                break;
            }
        }
        lat.push(at.elapsed());
    }
    lat.sort();
    let p50 = lat[lat.len() / 2];
    let p95 = lat[lat.len() * 95 / 100];
    eprintln!(
        "gateway per-chunk overhead (frame in -> forwarded -> ack out): p50 {p50:?} p95 {p95:?} max {:?}",
        lat[lat.len() - 1]
    );
    // Generous bound for a loaded machine; the measured numbers are reported above.
    assert!(p95 < Duration::from_millis(100), "p95 {p95:?}");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn stream_errors_are_clean(pool: PgPool) {
    let fs = Arc::new(FakeFreeSpeech::default());
    let t = app(
        pool.clone(),
        Opts {
            phase3: Phase3Deps {
                free_speech: fs.clone(),
                ..Phase3Deps::default()
            },
            ..Opts::default()
        },
    );
    let item = prompt_item(&pool).await;
    let read = seed_item(&pool, "w-th-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    let s = t.register("errs@example.com").await;
    let addr = serve(&t).await;
    let mut ws = connect(addr, &s).await;
    let start = |item: Uuid, sid: Uuid| {
        msg(
            "stream.start",
            json!({ "stream_id": sid, "task": "open_question", "item_id": item,
                    "conversation_id": null, "attempt_id": null, "codec": "pcm16le16k" }),
        )
    };

    // Binary before stream.start; read items cannot be streamed.
    ws.send(frame(0, &[0, 0])).await.unwrap();
    assert_eq!(
        next_json(&mut ws, 5).await["payload"]["code"],
        "bad_request"
    );
    ws.send(start(read, Uuid::new_v4())).await.unwrap();
    let e = next_json(&mut ws, 5).await;
    assert_eq!(e["payload"]["code"], "validation_failed", "{e:#}");
    assert!(e["payload"]["in_reply_to"].is_string());

    // Sequence gap cancels the stream; the attempt fails.
    let sid = Uuid::new_v4();
    ws.send(start(item, sid)).await.unwrap();
    let ack = next_json(&mut ws, 5).await;
    let attempt = ack["payload"]["attempt_id"].as_str().unwrap().to_owned();
    ws.send(frame(0, &[0; 3200])).await.unwrap();
    ws.send(frame(2, &[0; 3200])).await.unwrap();
    let e = until(&mut ws, 5, |v| v["type"] == "error").await;
    assert_eq!(e.last().unwrap()["payload"]["code"], "bad_request");
    let mut failed = false;
    for _ in 0..50 {
        if t.get(&format!("/v1/attempts/{attempt}"), &s).await.body["status"] == "failed" {
            failed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(failed, "cancelled stream's attempt must fail");

    // A second stream.start while one is open.
    let sid = Uuid::new_v4();
    ws.send(start(item, sid)).await.unwrap();
    until(&mut ws, 5, |v| v["type"] == "stream.ack").await;
    ws.send(start(item, Uuid::new_v4())).await.unwrap();
    let e = until(&mut ws, 5, |v| v["type"] == "error").await;
    assert_eq!(e.last().unwrap()["payload"]["code"], "invalid_state");
    // Oversized frame.
    ws.send(frame(0, &vec![0; 65_538])).await.unwrap();
    let e = until(&mut ws, 5, |v| v["type"] == "error").await;
    assert_eq!(e.last().unwrap()["payload"]["code"], "payload_too_large");

    // The 90 s cap: audio past max_duration_ms is cut, audio_too_long, then the result.
    let sid = Uuid::new_v4();
    ws.send(start(item, sid)).await.unwrap();
    until(&mut ws, 5, |v| v["type"] == "stream.ack").await;
    let big = vec![1u8; 64_000]; // 2 s per frame
    let mut seen = Vec::new();
    for seq in 0..46u32 {
        if ws.send(frame(seq, &big)).await.is_err() {
            break;
        }
        // Keep the window: drain acks as they come.
        while let Ok(Some(Ok(Message::Text(m)))) =
            tokio::time::timeout(Duration::from_millis(5), ws.next()).await
        {
            seen.push(serde_json::from_str::<Value>(m.as_str()).unwrap());
        }
        if seen
            .iter()
            .any(|v| v["payload"]["code"] == "audio_too_long")
        {
            break;
        }
    }
    seen.extend(until(&mut ws, 20, |v| v["type"] == "free_speech.result").await);
    assert!(
        seen.iter()
            .any(|v| v["payload"]["code"] == "audio_too_long")
    );
    assert_eq!(
        seen.last().unwrap()["payload"]["result"]["duration_ms"],
        90_000
    );

    // ASR model missing: asr_unavailable at stream.start.
    fs.set_mode(FakeFreeSpeechMode::AsrMissing);
    ws.send(start(item, Uuid::new_v4())).await.unwrap();
    let e = until(&mut ws, 5, |v| {
        v["type"] == "error" && !v["payload"]["in_reply_to"].is_null()
    })
    .await;
    assert_eq!(e.last().unwrap()["payload"]["code"], "asr_unavailable");

    // Per-user connection cap.
    let mut extra = Vec::new();
    for _ in 0..4 {
        extra.push(connect(addr, &s).await);
    }
    let mut req = format!("ws://{addr}/v1/ws").into_client_request().unwrap();
    req.headers_mut().insert(
        "authorization",
        format!("Bearer {}", s.token).parse().unwrap(),
    );
    match tokio_tungstenite::connect_async(req).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => assert_eq!(r.status(), 429),
        other => panic!("expected 429, got {:?}", other.map(|_| ())),
    }
}

fn scenario() -> Scenario {
    Scenario {
        id: "interview-software-01".into(),
        kind: ScenarioKind::JobInterview,
        title: "Software job interview".into(),
        description: "A first-round interview.".into(),
        level: CefrLevel::B1,
        partner_role: "Hiring manager".into(),
        learner_role: "Candidate".into(),
        goal: "Describe a recent project.".into(),
        opening_line: "Thanks for coming in. Could you tell me a little about yourself?".into(),
        target_words: vec!["really".into(), "role".into(), "project".into()],
        target_skills: vec!["phone:TH".parse().unwrap()],
        max_learner_turns: 5,
        l1_tags: vec!["ja".into()],
    }
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn five_turn_conversation_with_fakes(pool: PgPool) {
    let t = app(
        pool.clone(),
        Opts {
            phase3: Phase3Deps {
                scenarios: clearspeak_conversation::ScenarioBank::new([scenario()]),
                ..Phase3Deps::default()
            },
            ..Opts::default()
        },
    );
    let s = t.register("conv@example.com").await;
    let addr = serve(&t).await;
    let mut ws = connect(addr, &s).await;

    let sc = t.get("/v1/scenarios", &s).await;
    assert_eq!(sc.status, StatusCode::OK);
    assert_eq!(sc.body["scenarios"][0]["id"], "interview-software-01");
    for v in sc.body["scenarios"].as_array().unwrap() {
        contract().assert_schema("Scenario", v);
    }
    let c = t
        .json(
            Method::POST,
            "/v1/conversations",
            Some(&s),
            json!({ "scenario_id": "interview-software-01" }),
        )
        .await;
    assert_eq!(c.status, StatusCode::CREATED, "{:#}", c.body);
    contract().assert_schema("Conversation", &c.body);
    let cid = c.body["id"].as_str().unwrap().to_owned();
    // Turn 0 audio is synthesised in the background.
    let opening = until(&mut ws, 10, |v| {
        v["type"] == "conversation.turn" && v["payload"]["turn"]["audio_url"].is_string()
    })
    .await;
    assert_eq!(opening.last().unwrap()["payload"]["turn"]["index"], 0);

    let mut partner_latencies = Vec::new();
    for turn in 0..5u32 {
        let r = t
            .json(
                Method::POST,
                &format!("/v1/conversations/{cid}/turns"),
                Some(&s),
                json!({ "audio": null }),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "turn {turn}: {:#}", r.body);
        contract().assert_schema("TurnCreated", &r.body);
        assert_eq!(r.body["turn_index"], 1 + 2 * turn);
        let attempt = r.body["attempt_id"].as_str().unwrap().to_owned();
        // A second turn while this one is pending: 409.
        let dup = t
            .json(
                Method::POST,
                &format!("/v1/conversations/{cid}/turns"),
                Some(&s),
                json!({ "audio": null }),
            )
            .await;
        dup.assert_problem(409, "invalid_state");

        let sid = Uuid::new_v4();
        ws.send(msg(
            "stream.start",
            json!({ "stream_id": sid, "task": "conversation_turn", "item_id": null,
                    "conversation_id": cid, "attempt_id": attempt, "codec": "pcm16le16k" }),
        ))
        .await
        .unwrap();
        let ack = until(&mut ws, 5, |v| {
            v["type"] == "stream.ack" || v["type"] == "error"
        })
        .await;
        assert_eq!(
            ack.last().unwrap()["type"],
            "stream.ack",
            "{:#}",
            ack.last().unwrap()
        );
        let started = Instant::now();
        stream_pcm(&mut ws, sid, 5_000, 200).await;
        let seen = until(&mut ws, 20, |v| {
            v["type"] == "conversation.turn"
                && v["payload"]["turn"]["role"] == "partner"
                && v["payload"]["turn"]["audio_url"].is_string()
        })
        .await;
        partner_latencies.push(started.elapsed());
        assert!(seen.iter().any(|v| v["type"] == "free_speech.result"));
        assert!(seen.iter().any(
            |v| v["type"] == "conversation.status" && v["payload"]["status"] == "partner_turn"
        ));
        let learner = seen
            .iter()
            .find(|v| v["type"] == "conversation.turn" && v["payload"]["turn"]["role"] == "learner")
            .expect("learner turn with transcript");
        assert!(
            !learner["payload"]["turn"]["text"]
                .as_str()
                .unwrap()
                .is_empty()
        );
        let partner = &seen.last().unwrap()["payload"]["turn"];
        assert_eq!(partner["index"], 2 + 2 * turn);
        assert!(partner["latency_ms"].is_u64());
        // Status back to active (or ended after the last learner turn).
        let want = if turn == 4 { "ended" } else { "active" };
        until(&mut ws, 10, |v| {
            v["type"] == "conversation.status" && v["payload"]["status"] == want
        })
        .await;
    }

    let g = t.get(&format!("/v1/conversations/{cid}"), &s).await;
    contract().assert_schema("Conversation", &g.body);
    assert_eq!(g.body["status"], "ended");
    assert_eq!(g.body["turns"].as_array().unwrap().len(), 11);
    let audio = t
        .get(&format!("/v1/conversations/{cid}/turns/2/audio"), &s)
        .await;
    assert_eq!(audio.status, StatusCode::OK);
    assert_eq!(audio.headers["content-type"], "audio/wav");
    let none = t
        .get(&format!("/v1/conversations/{cid}/turns/1/audio"), &s)
        .await;
    none.assert_problem(404, "not_found");
    let end = t
        .json(
            Method::POST,
            &format!("/v1/conversations/{cid}/end"),
            Some(&s),
            json!({}),
        )
        .await;
    assert_eq!(end.status, StatusCode::OK, "{:#}", end.body);
    contract().assert_schema("ConversationSummary", &end.body);
    assert_eq!(end.body["learner_turns"], 5);
    assert_eq!(end.body["speaking_s"], 25);
    // Idempotent.
    let again = t
        .json(
            Method::POST,
            &format!("/v1/conversations/{cid}/end"),
            Some(&s),
            json!({}),
        )
        .await;
    assert_eq!(again.body, end.body);
    // Evidence reached the learner model at the conversation weight.
    t.settle().await;
    let (n,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM skill_evidence WHERE user_id = $1 AND evidence ->> 'source' = 'conversation'",
    )
    .bind(s.user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(n >= 5, "conversation evidence rows: {n}");
    let (ended,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM event_outbox WHERE subject = 'conversation.ended'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(ended, 1);
    // Another user cannot see it.
    let other = t.register("conv-other@example.com").await;
    t.get(&format!("/v1/conversations/{cid}"), &other)
        .await
        .assert_problem(404, "not_found");
    partner_latencies.sort();
    eprintln!(
        "conversation turns (5 s audio streamed + partner text + TTS audio): {partner_latencies:?}"
    );
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn phase3_http_endpoints_follow_the_contract(pool: PgPool) {
    let t = app(
        pool.clone(),
        Opts {
            phase3: Phase3Deps {
                scenarios: clearspeak_conversation::ScenarioBank::new([scenario()]),
                ..Phase3Deps::default()
            },
            ..Opts::default()
        },
    );
    let s = t.register("p3@example.com").await;

    // Me: locale from l1 (ja), zone, notifications, plan.
    let me = t.get("/v1/me", &s).await;
    contract().assert_schema("Me", &me.body);
    assert_eq!(me.body["ui_locale"], "ja");
    assert_eq!(me.body["plan_id"], "free");
    assert_eq!(me.body["notifications"]["weekly_report_email"], false);
    let p = t
        .json(
            Method::PATCH,
            "/v1/me",
            Some(&s),
            json!({ "ui_locale": "zh-Hant", "time_zone": "Asia/Tokyo",
                    "notifications": { "weekly_report_email": true } }),
        )
        .await;
    assert_eq!(p.status, StatusCode::OK, "{:#}", p.body);
    assert_eq!(p.body["ui_locale"], "zh-Hant");
    assert_eq!(p.body["time_zone"], "Asia/Tokyo");
    t.json(
        Method::PATCH,
        "/v1/me",
        Some(&s),
        json!({ "time_zone": "Mars/Base" }),
    )
    .await
    .assert_problem(422, "validation_failed");
    t.json(
        Method::PATCH,
        "/v1/me",
        Some(&s),
        json!({ "ui_locale": "fr" }),
    )
    .await
    .assert_problem(422, "validation_failed");

    // Config, plans.
    let anon = t
        .send(
            axum::http::Request::builder()
                .uri("/v1/config")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await;
    contract().assert_schema("PublicConfig", &anon.body);
    assert_eq!(anon.body["locales"].as_array().unwrap().len(), 7);
    let plans = t
        .send(
            axum::http::Request::builder()
                .uri("/v1/plans?region=JP")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(plans.status, StatusCode::OK);
    for p in plans.body["plans"].as_array().unwrap() {
        contract().assert_schema("Plan", p);
    }
    assert_eq!(plans.body["plans"][1]["prices"][0]["currency"], "jpy");

    // Checkout (fake provider) and the portal (no customer yet).
    let co = t
        .json(
            Method::POST,
            "/v1/billing/checkout",
            Some(&s),
            json!({ "plan_id": "plus", "interval": "month", "region": "JP" }),
        )
        .await;
    assert_eq!(co.status, StatusCode::CREATED, "{:#}", co.body);
    contract().assert_schema("RedirectUrl", &co.body);
    t.json(
        Method::POST,
        "/v1/billing/checkout",
        Some(&s),
        json!({ "plan_id": "free", "interval": "month" }),
    )
    .await
    .assert_problem(422, "validation_failed");
    t.json(Method::POST, "/v1/billing/portal", Some(&s), json!({}))
        .await
        .assert_problem(404, "not_found");

    // Webhook: no signature or a bad one is 400; no session needed.
    let wh = t
        .send(
            axum::http::Request::builder()
                .method(Method::POST)
                .uri("/v1/billing/webhooks/stripe")
                .header("content-type", "application/json")
                .header("stripe-signature", "t=1,v1=00")
                .body(axum::body::Body::from(
                    r#"{"id":"evt_test_1","type":"x","data":{}}"#,
                ))
                .unwrap(),
        )
        .await;
    wh.assert_problem(400, "bad_request");
    let big = t
        .send(
            axum::http::Request::builder()
                .method(Method::POST)
                .uri("/v1/billing/webhooks/stripe")
                .header("content-type", "application/json")
                .header("stripe-signature", "t=1,v1=00")
                .body(axum::body::Body::from(vec![b' '; 300 * 1024]))
                .unwrap(),
        )
        .await;
    big.assert_problem(400, "bad_request");

    // Conversation quota: 10 turns a day on the free plan.
    for _ in 0..10 {
        sqlx::query(
            "INSERT INTO usage_daily (user_id, day, kind, used) VALUES ($1, (now() AT TIME ZONE 'Asia/Tokyo')::date, 'conversation_turns', 10)
             ON CONFLICT DO NOTHING",
        )
        .bind(s.user_id)
        .execute(&pool)
        .await
        .unwrap();
    }
    t.json(
        Method::POST,
        "/v1/conversations",
        Some(&s),
        json!({ "scenario_id": "interview-software-01" }),
    )
    .await
    .assert_problem(402, "quota_exceeded");
    t.json(
        Method::POST,
        "/v1/conversations",
        Some(&s),
        json!({ "scenario_id": "no-such-scenario" }),
    )
    .await
    .assert_problem(404, "not_found");

    // Goals and reports.
    let g = t.get("/v1/goals/current", &s).await;
    assert_eq!(g.status, StatusCode::OK);
    assert!(g.body.is_null());
    let put = t
        .json(
            Method::PUT,
            "/v1/goals/current",
            Some(&s),
            json!({ "kind": "practice_minutes", "skill_id": null, "target": 60 }),
        )
        .await;
    assert_eq!(put.status, StatusCode::OK, "{:#}", put.body);
    contract().assert_schema("WeeklyGoal", &put.body);
    assert_eq!(put.body["met"], false);
    assert_eq!(t.get("/v1/goals/current", &s).await.body, put.body);
    t.json(
        Method::PUT,
        "/v1/goals/current",
        Some(&s),
        json!({ "kind": "skill_mastery", "skill_id": null, "target": 0.8 }),
    )
    .await
    .assert_problem(422, "validation_failed");
    let week_start = t
        .state
        .core
        .week_start_for(s.user_id, time::OffsetDateTime::now_utc())
        .await
        .unwrap();
    assert_eq!(week_start.offset().whole_hours(), 9, "fixed Tokyo offset");
    let rep = t
        .state
        .core
        .generate_report(
            s.user_id,
            week_start - time::Duration::days(7),
            clearspeak_domain::UiLocale::Ja,
            time::OffsetDateTime::now_utc(),
        )
        .await
        .unwrap();
    let list = t.get("/v1/reports/weekly?limit=5", &s).await;
    assert_eq!(list.status, StatusCode::OK, "{:#}", list.body);
    contract().assert_schema("WeeklyReportPage", &list.body);
    let one = t.get(&format!("/v1/reports/weekly/{}", rep.week), &s).await;
    assert_eq!(one.status, StatusCode::OK);
    contract().assert_schema("WeeklyReport", &one.body);
    t.get("/v1/reports/weekly/2019-W01", &s)
        .await
        .assert_problem(404, "not_found");
    t.get("/v1/reports/weekly?cursor=%21%21", &s)
        .await
        .assert_problem(400, "bad_request");

    // DSAR: export needs re-authentication too; then ready and downloadable (302).
    t.json(
        Method::POST,
        "/v1/me/dsar",
        Some(&s),
        json!({ "kind": "export" }),
    )
    .await
    .assert_problem(403, "reauth_required");
    let ex = t
        .json(
            Method::POST,
            "/v1/me/dsar",
            Some(&s),
            json!({ "kind": "export", "password": "correct-horse-battery-staple" }),
        )
        .await;
    assert_eq!(ex.status, StatusCode::ACCEPTED, "{:#}", ex.body);
    contract().assert_schema("DsarJob", &ex.body);
    let job = ex.body["id"].as_str().unwrap().to_owned();
    t.json(
        Method::POST,
        "/v1/me/dsar",
        Some(&s),
        json!({ "kind": "export", "password": "correct-horse-battery-staple" }),
    )
    .await
    .assert_problem(409, "invalid_state");
    let report = t
        .state
        .core
        .dsar()
        .run_once(time::OffsetDateTime::now_utc())
        .await
        .unwrap();
    assert_eq!(report.exports_ready, 1, "{report:?}");
    let dl = t.get(&format!("/v1/me/dsar/{job}/download"), &s).await;
    assert_eq!(dl.status, StatusCode::FOUND);
    assert!(dl.headers.contains_key("location"));
    let list = t.get("/v1/me/dsar", &s).await;
    for j in list.body["jobs"].as_array().unwrap() {
        contract().assert_schema("DsarJob", j);
    }
    t.json(
        Method::POST,
        &format!("/v1/me/dsar/{job}/cancel"),
        Some(&s),
        json!({}),
    )
    .await
    .assert_problem(409, "invalid_state");
    // Delete: schedules, signs out everywhere, keeps the email reserved (F-05).
    let del = t
        .json(
            Method::POST,
            "/v1/me/dsar",
            Some(&s),
            json!({ "kind": "delete", "password": "correct-horse-battery-staple" }),
        )
        .await;
    assert_eq!(del.status, StatusCode::ACCEPTED, "{:#}", del.body);
    assert_eq!(del.body["status"], "scheduled");
    t.get("/v1/me", &s)
        .await
        .assert_problem(401, "unauthenticated");
    let again = t
        .json(
            Method::POST,
            "/v1/auth/register",
            None,
            common::register_body("p3@example.com"),
        )
        .await;
    again.assert_problem(409, "email_taken");
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn webhook_refuses_a_modified_body_and_publishes_applied_changes(pool: PgPool) {
    let secret = "whsec_test_streaming";
    let t = app(
        pool.clone(),
        Opts {
            phase3: Phase3Deps {
                webhook_secret: secret.into(),
                ..Phase3Deps::default()
            },
            ..Opts::default()
        },
    );
    let s = t.register("hook@example.com").await;
    let post = |body: Vec<u8>, sig: String| {
        axum::http::Request::builder()
            .method(Method::POST)
            .uri("/v1/billing/webhooks/stripe")
            .header("content-type", "application/json")
            .header("stripe-signature", sig)
            .body(axum::body::Body::from(body))
            .unwrap()
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let ev = json!({
        "id": "evt_test_checkout_1", "type": "checkout.session.completed", "created": now,
        "data": { "object": { "id": "cs_test_1", "client_reference_id": s.user_id,
                              "customer": "cus_test_1", "subscription": "sub_test_1",
                              "mode": "subscription" } }
    })
    .to_string()
    .into_bytes();
    let sig = clearspeak_billing::sign_webhook(&ev, secret, now);
    let mut tampered = ev.clone();
    *tampered.last_mut().unwrap() = b' ';
    t.send(post(tampered, sig.clone()))
        .await
        .assert_problem(400, "bad_request");
    let ok = t.send(post(ev.clone(), sig.clone())).await;
    assert_eq!(ok.status, StatusCode::OK, "{:#}", ok.body);
    // Replayed delivery: acknowledged, nothing new.
    assert_eq!(t.send(post(ev, sig)).await.status, StatusCode::OK);
    let sub = json!({
        "id": "evt_test_sub_1", "type": "customer.subscription.updated", "created": now + 1,
        "data": { "object": { "id": "sub_test_1", "customer": "cus_test_1", "status": "active",
            "cancel_at_period_end": false, "current_period_end": now + 30 * 86_400,
            "items": { "data": [ { "price": { "id": "price_plus_month", "recurring": { "interval": "month" } } } ] },
            "metadata": { "plan_id": "plus" } } }
    })
    .to_string()
    .into_bytes();
    let sig = clearspeak_billing::sign_webhook(&sub, secret, now);
    let r = t.send(post(sub, sig)).await;
    assert_eq!(r.status, StatusCode::OK, "{:#}", r.body);
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM event_outbox WHERE subject = 'subscription.updated'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let me = t.get("/v1/me", &s).await;
    eprintln!(
        "subscription.updated events: {n}; plan now {}",
        me.body["plan_id"]
    );
    assert!(n >= 1, "an applied change publishes subscription.updated");
    assert_eq!(me.body["plan_id"], "plus");
}

/// F-07: the DSAR provider eraser cancels subscriptions and deletes the customer at the
/// payment provider. Runs against the local stripe-mock (skipped if it is not running).
#[tokio::test]
async fn stripe_eraser_against_stripe_mock() {
    let base = std::env::var("STRIPE_API_BASE").unwrap_or_else(|_| "http://127.0.0.1:12111".into());
    if tokio::net::TcpStream::connect(base.trim_start_matches("http://"))
        .await
        .is_err()
    {
        eprintln!("stripe-mock not running at {base}; skipped");
        return;
    }
    use clearspeak_dsar::ProviderEraser;
    assert!(clearspeak_api_gateway::adapters::StripeEraser::new(&base, "sk_live_x").is_err());
    let e = clearspeak_api_gateway::adapters::StripeEraser::new(&base, "sk_test_123").unwrap();
    e.erase(Uuid::new_v4(), &["cus_test_123".into()])
        .await
        .unwrap();
    e.erase(Uuid::new_v4(), &[]).await.unwrap();
    assert!(e.erase(Uuid::new_v4(), &["cus/../x".into()]).await.is_err());
}
