//! `GET /v1/ws`: the per-user WebSocket hub (`openapi/ws-messages.schema.json`).
//!
//! Each connection subscribes to its user's broadcast channel; core pushes
//! `attempt.status` / `attempt.result` and then `coach.delta` / `coach.done`
//! through [`WsHub`] (an `AttemptNotifier`).
//! A user only ever receives their own events. Cookie-authenticated upgrades
//! must come from an allowed `Origin` (cross-site WebSocket hijacking guard).
//! The session is re-checked every minute; a revoked session closes the socket.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use clearspeak_core::ports::{AttemptNotifier, AttemptUpdate};
use clearspeak_core::{CoreError, ErrorCode};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::{TokenSource, token};
use crate::problem::ApiError;

/// Subprotocol the server accepts.
pub const SUBPROTOCOL: &str = "clearspeak.v1";

/// A JSON envelope `{type, id, ts, payload}`.
#[derive(Debug, Serialize)]
struct Envelope<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    ts: OffsetDateTime,
    payload: Value,
}

/// Serialise one server message.
pub fn envelope(kind: &str, payload: Value) -> String {
    serde_json::to_string(&Envelope {
        kind,
        id: Uuid::new_v4(),
        ts: OffsetDateTime::now_utc(),
        payload,
    })
    .unwrap_or_default()
}

/// The JSON frame for an attempt update.
pub fn update_message(update: &AttemptUpdate) -> String {
    match update {
        AttemptUpdate::Status {
            attempt_id,
            status,
            failure,
        } => envelope(
            "attempt.status",
            json!({ "attempt_id": attempt_id, "status": status, "failure": failure }),
        ),
        AttemptUpdate::Result {
            attempt_id,
            result,
            feedback,
        } => envelope(
            "attempt.result",
            json!({ "attempt_id": attempt_id, "result": result, "feedback": feedback }),
        ),
        AttemptUpdate::CoachDelta(d) => envelope(
            "coach.delta",
            serde_json::to_value(d).unwrap_or(Value::Null),
        ),
        AttemptUpdate::CoachDone(m) => {
            envelope("coach.done", serde_json::to_value(m).unwrap_or(Value::Null))
        }
    }
}

/// Per-user broadcast channels.
#[derive(Debug, Default)]
pub struct WsHub {
    users: Mutex<HashMap<Uuid, broadcast::Sender<Arc<str>>>>,
}

impl WsHub {
    /// Subscribe to a user's messages.
    pub fn subscribe(&self, user_id: Uuid) -> broadcast::Receiver<Arc<str>> {
        let mut users = self.users.lock().unwrap_or_else(|p| p.into_inner());
        users
            .entry(user_id)
            .or_insert_with(|| broadcast::channel(64).0)
            .subscribe()
    }

    fn prune(&self, user_id: Uuid) {
        let mut users = self.users.lock().unwrap_or_else(|p| p.into_inner());
        if users.get(&user_id).is_some_and(|s| s.receiver_count() == 0) {
            users.remove(&user_id);
        }
    }

    /// Number of users with live connections.
    pub fn connected_users(&self) -> usize {
        self.users.lock().map(|u| u.len()).unwrap_or(0)
    }
}

impl AttemptNotifier for WsHub {
    fn notify(&self, user_id: Uuid, update: AttemptUpdate) {
        let tx = self
            .users
            .lock()
            .ok()
            .and_then(|u| u.get(&user_id).cloned());
        if let Some(tx) = tx {
            let _ = tx.send(Arc::from(update_message(&update)));
        }
    }
}

fn origin_allowed(headers: &HeaderMap, allowed: &[String]) -> bool {
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        // Non-browser clients send no Origin.
        None => true,
        Some(o) => allowed.iter().any(|a| a == o.trim_end_matches('/')),
    }
}

/// `GET /v1/ws`.
pub async fn upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let (tok, source) =
        token(&headers).ok_or_else(|| ApiError(CoreError::new(ErrorCode::Unauthenticated)))?;
    let principal = state
        .core
        .authenticate(&tok)
        .await?
        .ok_or_else(|| ApiError(CoreError::new(ErrorCode::Unauthenticated)))?;
    if source == TokenSource::Cookie && !origin_allowed(&headers, &state.cfg.allowed_origins) {
        return Err(ApiError::new(ErrorCode::Forbidden, "Origin not allowed."));
    }
    let user_id = principal.user_id;
    Ok(ws
        .protocols([SUBPROTOCOL])
        .max_message_size(64 * 1024)
        .on_upgrade(move |socket| serve(socket, state, user_id, tok)))
}

fn client_reply(text: &str) -> Option<String> {
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => {
            return Some(envelope(
                "error",
                json!({ "code": "bad_request", "detail": "Frames must be JSON envelopes.", "in_reply_to": null }),
            ));
        }
    };
    let id = v
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok());
    match (v.get("type").and_then(Value::as_str), id) {
        (Some("ping"), Some(id)) => Some(envelope("pong", json!({ "in_reply_to": id }))),
        (Some("audio.chunk"), id) => Some(envelope(
            "error",
            json!({ "code": "bad_request", "detail": "Streaming audio is not available yet.", "in_reply_to": id }),
        )),
        (Some("ping"), None) => Some(envelope(
            "error",
            json!({ "code": "bad_request", "detail": "Message id must be a UUID.", "in_reply_to": null }),
        )),
        (_, id) => Some(envelope(
            "error",
            json!({ "code": "bad_request", "detail": "Unknown message type.", "in_reply_to": id }),
        )),
    }
}

async fn serve(socket: WebSocket, state: AppState, user_id: Uuid, tok: String) {
    let mut rx = state.hub.subscribe(user_id);
    let (mut sink, mut stream) = socket.split();
    let mut recheck = tokio::time::interval(Duration::from_secs(60));
    recheck.tick().await;
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => {
                    if sink.send(Message::Text(text.as_ref().into())).await.is_err() { break; }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(%user_id, skipped = n, "ws client lagging");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            incoming = stream.next() => match incoming {
                Some(Ok(Message::Text(t))) => {
                    if let Some(reply) = client_reply(t.as_str())
                        && sink.send(Message::Text(reply.into())).await.is_err() { break; }
                }
                Some(Ok(Message::Binary(_))) => {
                    let reply = envelope("error", json!({ "code": "bad_request", "detail": "Binary frames are not accepted yet.", "in_reply_to": null }));
                    if sink.send(Message::Text(reply.into())).await.is_err() { break; }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
            _ = recheck.tick() => {
                if !matches!(state.core.authenticate(&tok).await, Ok(Some(_))) {
                    let _ = sink.send(Message::Close(Some(CloseFrame { code: 4401, reason: "session ended".into() }))).await;
                    break;
                }
            }
        }
    }
    drop(rx);
    state.hub.prune(user_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_gets_pong_and_garbage_gets_error() {
        let id = Uuid::new_v4();
        let r: Value = serde_json::from_str(
            &client_reply(
                &json!({"type":"ping","id":id,"ts":"2026-11-27T10:00:00Z","payload":{}})
                    .to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(r["type"], "pong");
        assert_eq!(r["payload"]["in_reply_to"], id.to_string());
        let e: Value = serde_json::from_str(&client_reply("nope").unwrap()).unwrap();
        assert_eq!(e["type"], "error");
        assert_eq!(e["payload"]["code"], "bad_request");
    }
}
