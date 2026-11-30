//! The `/v1/ws` hub over a real socket, and the gRPC scoring adapter against a fake server.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use clearspeak_api_gateway::adapters::GrpcScorer;
use clearspeak_core::ports::{ScoreInput, Scorer, ScoringFailure};
use common::fake_grpc::{self, Behaviour};
use common::{Opts, TestApp, app, contract, seed_item};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use uuid::Uuid;

fn input(text: &str) -> ScoreInput {
    ScoreInput {
        attempt_id: Uuid::new_v4(),
        target_text: text.into(),
        item_kind: "word".into(),
        item_phones: "TH IH1 NG K".into(),
        expected: Vec::new(),
        l1: Some("ja".into()),
        target_accent: "us".into(),
        strictness: None,
        pcm16: vec![1, 2, 3, 4],
        reference_audio_key: None,
        sentence_stress: Vec::new(),
    }
}

#[tokio::test]
async fn grpc_scorer_maps_results_timeouts_and_outages() {
    let (ok, calls) = fake_grpc::start(Behaviour::Ok).await;
    let s = GrpcScorer::new(&ok.to_string(), Duration::from_millis(1500)).unwrap();
    let i = input("think");
    let r = s.score(i.clone()).await.unwrap();
    assert_eq!(r.attempt_id, i.attempt_id);
    assert_eq!(r.words[0].phones[1].recognized, None);
    r.validate().unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);

    let (slow, _) = fake_grpc::start(Behaviour::Sleep(Duration::from_secs(2))).await;
    let s = GrpcScorer::new(&slow.to_string(), Duration::from_millis(200)).unwrap();
    let started = std::time::Instant::now();
    assert_eq!(
        s.score(input("think")).await.unwrap_err(),
        ScoringFailure::Timeout
    );
    assert!(started.elapsed() < Duration::from_millis(1000));

    let (down, _) = fake_grpc::start(Behaviour::Unavailable).await;
    let s = GrpcScorer::new(&format!("http://{down}"), Duration::from_millis(500)).unwrap();
    assert!(matches!(
        s.score(input("think")).await.unwrap_err(),
        ScoringFailure::Unavailable(_)
    ));

    // Nothing listening.
    let s = GrpcScorer::new("127.0.0.1:1", Duration::from_millis(500)).unwrap();
    assert!(matches!(
        s.score(input("think")).await.unwrap_err(),
        ScoringFailure::Unavailable(_)
    ));
}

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

async fn next_json<S>(ws: &mut S) -> Value
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("ws timeout")
            .unwrap()
            .unwrap();
        if let Message::Text(t) = m {
            return serde_json::from_str(t.as_str()).unwrap();
        }
    }
}

#[sqlx::test(migrator = "clearspeak_store::MIGRATOR")]
async fn websocket_pushes_status_and_result_for_own_attempts(pool: PgPool) {
    let (grpc, _) = fake_grpc::start(Behaviour::Ok).await;
    let scorer = Arc::new(GrpcScorer::new(&grpc.to_string(), Duration::from_millis(1500)).unwrap());
    let t = app(
        pool.clone(),
        Opts {
            scorer,
            ..Opts::default()
        },
    );
    let item = seed_item(&pool, "w-th-0001", "word", "think", &["phone:TH"], &["ja"]).await;
    let s = t.register("ws@example.com").await;
    let other = t.register("ws-other@example.com").await;
    let addr = serve(&t).await;

    // Unauthenticated and cross-origin cookie upgrades are refused.
    let anon = format!("ws://{addr}/v1/ws").into_client_request().unwrap();
    assert!(tokio_tungstenite::connect_async(anon).await.is_err());
    let mut evil = format!("ws://{addr}/v1/ws").into_client_request().unwrap();
    evil.headers_mut()
        .insert("cookie", format!("cs_session={}", s.token).parse().unwrap());
    evil.headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    match tokio_tungstenite::connect_async(evil).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => assert_eq!(r.status(), 403),
        other => panic!("expected 403, got {other:?}"),
    }

    let connect = |tok: String, cookie: bool| {
        let mut req = format!("ws://{addr}/v1/ws").into_client_request().unwrap();
        if cookie {
            req.headers_mut()
                .insert("cookie", format!("cs_session={tok}").parse().unwrap());
            req.headers_mut()
                .insert("origin", "http://localhost:5173".parse().unwrap());
        } else {
            req.headers_mut()
                .insert("authorization", format!("Bearer {tok}").parse().unwrap());
        }
        req.headers_mut()
            .insert("sec-websocket-protocol", "clearspeak.v1".parse().unwrap());
        tokio_tungstenite::connect_async(req)
    };
    let (mut ws, resp) = connect(s.token.clone(), true).await.unwrap();
    assert_eq!(
        resp.headers().get("sec-websocket-protocol").unwrap(),
        "clearspeak.v1"
    );
    let (mut ws_other, _) = connect(other.token.clone(), false).await.unwrap();

    let ping = Uuid::new_v4();
    ws.send(Message::Text(
        json!({"type": "ping", "id": ping, "ts": "2026-11-27T10:00:00Z", "payload": {}})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    let pong = next_json(&mut ws).await;
    contract().assert_ws(&pong);
    assert_eq!(pong["payload"]["in_reply_to"], ping.to_string());
    ws.send(Message::Text("not json".into())).await.unwrap();
    let err = next_json(&mut ws).await;
    contract().assert_ws(&err);
    assert_eq!(err["type"], "error");

    let r = t
        .multipart_attempt(&s, item, b"some-audio-bytes-0123456789", "audio/webm", None)
        .await;
    let id = r.body["attempt_id"].as_str().unwrap().to_owned();
    let mut types = Vec::new();
    loop {
        let m = next_json(&mut ws).await;
        contract().assert_ws(&m);
        assert_eq!(m["payload"]["attempt_id"], id);
        types.push(format!(
            "{}:{}",
            m["type"].as_str().unwrap(),
            m["payload"]["status"].as_str().unwrap_or("-")
        ));
        if m["type"] == "attempt.result" {
            assert_eq!(m["payload"]["result"]["model_version"], "fake-grpc-1");
            break;
        }
    }
    assert_eq!(
        types,
        [
            "attempt.status:uploaded",
            "attempt.status:scoring",
            "attempt.status:scored",
            "attempt.result:-"
        ]
    );

    // The other user saw nothing but can still ping.
    let ping = Uuid::new_v4();
    ws_other
        .send(Message::Text(
            json!({"type": "ping", "id": ping, "ts": "2026-11-27T10:00:00Z", "payload": {}})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    assert_eq!(next_json(&mut ws_other).await["type"], "pong");
}
