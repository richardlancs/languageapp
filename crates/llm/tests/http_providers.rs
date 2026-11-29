//! Claude and Ollama providers against a local mock HTTP server. No network
//! calls leave the machine; the Claude stream is a fixture file.

use std::sync::Arc;
use std::time::Duration;

use clearspeak_domain::{
    CoachFinding, CoachRequest, CoachSource, PhoneError, Phoneme, SkillId, TipSeverity,
};
use clearspeak_llm::{
    ANTHROPIC_VERSION, ClaudeProvider, Coach, CoachConfig, CoachProvider, LlmError, LlmRequest,
    OllamaProvider, build_prompt,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const FIXTURE: &str = include_str!("fixtures/claude_stream.sse");

struct Captured {
    head: String,
    body: serde_json::Value,
}

/// Serve one request: `status`, `content_type`, then `body` in `chunks` pieces
/// with `gap` between them.
async fn serve_once(
    status: &'static str,
    content_type: &'static str,
    body: String,
    chunks: usize,
    gap: Duration,
) -> (String, oneshot::Receiver<Captured>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let (head, req_body) = loop {
            let n = sock.read(&mut tmp).await.unwrap();
            buf.extend_from_slice(&tmp[..n]);
            let text = String::from_utf8_lossy(&buf).to_string();
            if let Some(h) = text.find("\r\n\r\n") {
                let head = text[..h].to_string();
                let len: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if buf.len() >= h + 4 + len {
                    let body = buf[h + 4..h + 4 + len].to_vec();
                    break (head, body);
                }
            }
            if n == 0 {
                panic!("client closed early");
            }
        };
        let _ = tx.send(Captured {
            head,
            body: serde_json::from_slice(&req_body).unwrap_or(serde_json::Value::Null),
        });
        let header = format!(
            "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\nconnection: close\r\n\r\n"
        );
        sock.write_all(header.as_bytes()).await.unwrap();
        let bytes = body.into_bytes();
        let size = bytes.len().div_ceil(chunks.max(1)).max(1);
        for piece in bytes.chunks(size) {
            if sock.write_all(piece).await.is_err() {
                return;
            }
            let _ = sock.flush().await;
            tokio::time::sleep(gap).await;
        }
        let _ = sock.shutdown().await;
    });
    (url, rx)
}

fn request() -> CoachRequest {
    CoachRequest {
        attempt_id: uuid::Uuid::nil(),
        l1: Some("ja".into()),
        level: None,
        ui_lang: "en".into(),
        item_text: "think".into(),
        words: vec!["think".into()],
        overall_0_100: 62,
        findings: vec![CoachFinding {
            skill_id: "contrast:TH-S".parse::<SkillId>().unwrap(),
            word_index: 0,
            word: "think".into(),
            phone_index: Some(0),
            expected: Some(Phoneme::Th),
            recognized: Some(Phoneme::S),
            error: Some(PhoneError::Substitution),
            severity: TipSeverity::Major,
            template_tip: "Put your tongue between your teeth.".into(),
        }],
        history: vec![],
        sounds: vec![],
    }
}

fn llm_request(timeout_ms: u64) -> LlmRequest {
    let mut r = build_prompt(&request(), &CoachConfig::default());
    r.timeout_ms = timeout_ms;
    r
}

#[tokio::test]
async fn claude_streams_and_accumulates_text() {
    let (url, rx) = serve_once(
        "200 OK",
        "text/event-stream",
        FIXTURE.to_owned(),
        9,
        Duration::from_millis(5),
    )
    .await;
    let p = ClaudeProvider::new("test-key", "claude-mock-1")
        .with_base_url(&url)
        .with_effort(Some("low".into()));
    let mut deltas = Vec::new();
    let resp = p
        .complete_streaming(&llm_request(3000), |d| deltas.push(d.to_owned()))
        .await
        .unwrap();
    assert_eq!(deltas.len(), 3);
    assert_eq!(deltas.concat(), resp.text);
    assert!(resp.text.starts_with("{\"message\":\"Nice try!"));
    assert_eq!(resp.model, "claude-mock-1");
    assert_eq!(resp.input_tokens, Some(812));
    assert_eq!(resp.output_tokens, Some(57));
    let cap = rx.await.unwrap();
    let head = cap.head.to_ascii_lowercase();
    assert!(head.starts_with("post /v1/messages "));
    assert!(head.contains("x-api-key: test-key"));
    assert!(head.contains(&format!("anthropic-version: {ANTHROPIC_VERSION}")));
    assert_eq!(cap.body["stream"], true);
    assert_eq!(cap.body["model"], "claude-mock-1");
    assert!(cap.body.get("temperature").is_none());
    assert_eq!(cap.body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(cap.body["output_config"]["effort"], "low");
    // Only the reduced input goes out: no attempt ID.
    let user = cap.body["messages"][0]["content"].as_str().unwrap();
    assert!(user.contains("<coach_input>"));
}

#[tokio::test]
async fn coach_over_claude_mock_validates_and_streams() {
    let (url, _rx) = serve_once(
        "200 OK",
        "text/event-stream",
        FIXTURE.to_owned(),
        4,
        Duration::from_millis(1),
    )
    .await;
    let p = ClaudeProvider::new("k", "claude-mock-1").with_base_url(&url);
    let coach = Coach::new(Some(Arc::new(p)), CoachConfig::default());
    let (msg, deltas) = coach.coach_stream(&request(), &[]).await;
    assert_eq!(msg.source, CoachSource::Llm, "{msg:?}");
    assert!(msg.text.contains("\"think\""));
    assert!(deltas.last().unwrap().done);
    // Same pattern again: served from cache, no second HTTP call (the mock
    // serves only one connection, so a call would fail).
    let again = coach.coach(&request(), &[]).await;
    assert_eq!(again.source, CoachSource::Cache);
}

#[tokio::test]
async fn claude_stream_error_event_is_unavailable() {
    let body = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"m\",\"usage\":{\"input_tokens\":1}}}\n\n\
                event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
    let (url, _rx) = serve_once(
        "200 OK",
        "text/event-stream",
        body.to_owned(),
        1,
        Duration::ZERO,
    )
    .await;
    let p = ClaudeProvider::new("k", "m").with_base_url(&url);
    let err = p.complete(&llm_request(3000)).await.unwrap_err();
    assert!(
        matches!(err, LlmError::Unavailable(ref m) if m.contains("overloaded_error")),
        "{err:?}"
    );
}

#[tokio::test]
async fn claude_truncated_output_is_rejected() {
    let body = FIXTURE.replace("\"end_turn\"", "\"max_tokens\"");
    let (url, _rx) = serve_once("200 OK", "text/event-stream", body, 1, Duration::ZERO).await;
    let p = ClaudeProvider::new("k", "m").with_base_url(&url);
    let err = p.complete(&llm_request(3000)).await.unwrap_err();
    assert_eq!(err, LlmError::BadResponse("stop_reason max_tokens".into()));
}

#[tokio::test]
async fn claude_auth_error_is_not_configured() {
    let body =
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
    let (url, _rx) = serve_once(
        "401 Unauthorized",
        "application/json",
        body.to_owned(),
        1,
        Duration::ZERO,
    )
    .await;
    let p = ClaudeProvider::new("bad", "m").with_base_url(&url);
    let err = p.complete(&llm_request(3000)).await.unwrap_err();
    assert!(matches!(err, LlmError::NotConfigured(_)), "{err:?}");
}

#[tokio::test]
async fn claude_slow_stream_times_out() {
    let (url, _rx) = serve_once(
        "200 OK",
        "text/event-stream",
        FIXTURE.to_owned(),
        20,
        Duration::from_millis(100),
    )
    .await;
    let p = ClaudeProvider::new("k", "m").with_base_url(&url);
    let err = p.complete(&llm_request(300)).await.unwrap_err();
    assert_eq!(err, LlmError::Timeout);
}

#[tokio::test]
async fn claude_without_key_never_connects() {
    let p = ClaudeProvider::new("", "m").with_base_url("http://127.0.0.1:9");
    let err = p.complete(&llm_request(3000)).await.unwrap_err();
    assert!(matches!(err, LlmError::NotConfigured(_)));
}

#[tokio::test]
async fn ollama_chat_round_trip() {
    let reply = serde_json::json!({
        "model": "qwen2.5:3b",
        "message": {"role": "assistant", "content": "{\"message\":\"Good. Keep /θ/ in \\\"think\\\".\",\"words\":[\"think\"],\"phonemes\":[\"TH\"]}"},
        "done": true, "done_reason": "stop", "prompt_eval_count": 700, "eval_count": 40
    });
    let (url, rx) = serve_once(
        "200 OK",
        "application/json",
        reply.to_string(),
        1,
        Duration::ZERO,
    )
    .await;
    let p = OllamaProvider::new(&url, "qwen2.5:3b");
    let coach = Coach::new(Some(Arc::new(p)), CoachConfig::default());
    let o = coach.coach_detailed(&request(), &[]).await;
    assert_eq!(o.message.source, CoachSource::Llm, "{o:?}");
    assert_eq!(o.tokens, (Some(700), Some(40)));
    let cap = rx.await.unwrap();
    assert!(cap.head.starts_with("POST /api/chat "));
    assert_eq!(cap.body["stream"], false);
    assert_eq!(cap.body["format"]["required"][0], "message");
    assert_eq!(cap.body["messages"][0]["role"], "system");
    assert_eq!(cap.body["options"]["num_predict"], 400);
}

#[tokio::test]
async fn ollama_errors_fall_back() {
    let (url, _rx) = serve_once(
        "500 Internal Server Error",
        "application/json",
        "{\"error\":\"model not found\"}".into(),
        1,
        Duration::ZERO,
    )
    .await;
    let p = OllamaProvider::new(&url, "missing");
    let err = p.complete(&llm_request(3000)).await.unwrap_err();
    assert!(matches!(err, LlmError::Unavailable(ref m) if m.contains("model not found")));
    // Nothing listening: unavailable, quickly.
    let p = OllamaProvider::new("http://127.0.0.1:9", "m");
    let coach = Coach::new(Some(Arc::new(p)), CoachConfig::default());
    let o = coach.coach_detailed(&request(), &[]).await;
    assert_eq!(o.message.source, CoachSource::Template);
    assert!(o.fallback_reason.unwrap().contains("unavailable"));
}
