//! `GET /v1/ws`: the per-user WebSocket hub and audio streaming
//! (`openapi/ws-messages.schema.json`).
//!
//! Each connection subscribes to its user's broadcast channel; core pushes
//! `attempt.*`, `coach.*`, `stream.partial`, `free_speech.result` and `conversation.*`
//! through [`WsHub`] (an `AttemptNotifier`). A user only ever receives their own events.
//! Cookie-authenticated upgrades must come from an allowed `Origin` (cross-site
//! WebSocket hijacking guard). The session is re-checked every minute.
//!
//! Abuse limits (security review F-03): at most [`WsLimits::max_connections_per_user`]
//! sockets per learner (`429` on upgrade), a token bucket on inbound frames, and an idle
//! timeout.
//!
//! Streaming (P3-BE-2, F-04): one stream per connection, opened with `stream.start`
//! (core checks ownership, consent, age and entitlements before any audio is read).
//! Binary frames are a 4-byte big-endian sequence number, strictly increasing from 0,
//! then at most 64 KiB of audio. `pcm16le16k` audio is forwarded as it arrives, so
//! partial results flow while the learner speaks; compressed codecs (WebM/Ogg Opus,
//! MP4/AAC) are buffered (at most [`MAX_COMPRESSED_BYTES`]) and decoded once at
//! `stream.end` with the 90 s decoder cap, so their results come after end of speech.
//! `stream.ack` is sent at least every second while audio arrives; when the service
//! falls behind, the forwarding channel fills, the gateway stops reading the socket and
//! acks stop, so the client pauses (it keeps at most 5 s unacknowledged). Reaching
//! `max_duration_ms` sends `error audio_too_long`, stops reading and finalises. A gap,
//! duplicate or oversized frame cancels the stream with an `error`; streams are not
//! resumable across connections (the client starts a new `stream_id`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use clearspeak_core::freespeech::{PCM_BYTES_PER_MS, StreamStartRequest};
use clearspeak_core::ports::{AttemptNotifier, AttemptUpdate, StreamChunk};
use clearspeak_core::{CoreError, ErrorCode};
use clearspeak_domain::{FreeSpeechTask, MAX_STREAM_FRAME_BYTES, StreamCodec};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::{TokenSource, token};
use crate::problem::ApiError;

/// Subprotocol the server accepts.
pub const SUBPROTOCOL: &str = "clearspeak.v1";
/// Largest WebSocket message: a full audio frame (4-byte seq + 64 KiB) plus margin.
pub const MAX_WS_MESSAGE_BYTES: usize = MAX_STREAM_FRAME_BYTES as usize + 4 + 4096;
/// Compressed audio buffered for one stream (90 s of Opus is well under 1 MiB).
pub const MAX_COMPRESSED_BYTES: usize = 2 * 1024 * 1024;
/// How often `stream.ack` is sent while audio arrives.
const ACK_EVERY: Duration = Duration::from_millis(250);

/// Per-connection and per-user limits.
#[derive(Debug, Clone, Copy)]
pub struct WsLimits {
    /// Sockets per learner.
    pub max_connections_per_user: usize,
    /// Inbound frames per second (sustained).
    pub frames_per_sec: f64,
    /// Inbound burst.
    pub frame_burst: f64,
    /// Close after this long without any inbound frame.
    pub idle_timeout: Duration,
    /// Cancel an open stream after this long without audio.
    pub stream_idle_timeout: Duration,
}

impl Default for WsLimits {
    fn default() -> Self {
        WsLimits {
            max_connections_per_user: 5,
            frames_per_sec: 100.0,
            frame_burst: 200.0,
            idle_timeout: Duration::from_secs(90),
            stream_idle_timeout: Duration::from_secs(10),
        }
    }
}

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

fn error_msg(code: ErrorCode, detail: &str, in_reply_to: Option<Uuid>) -> String {
    envelope(
        "error",
        json!({ "code": code, "detail": detail, "in_reply_to": in_reply_to }),
    )
}

/// The JSON frame for an update.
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
        AttemptUpdate::StreamPartial { stream_id, result } => envelope(
            "stream.partial",
            json!({ "stream_id": stream_id, "result": result }),
        ),
        AttemptUpdate::FreeSpeechResult {
            attempt_id,
            stream_id,
            result,
            feedback,
        } => envelope(
            "free_speech.result",
            json!({ "attempt_id": attempt_id, "stream_id": stream_id, "result": result, "feedback": feedback }),
        ),
        AttemptUpdate::ConversationTurn {
            conversation_id,
            turn,
        } => envelope(
            "conversation.turn",
            json!({ "conversation_id": conversation_id, "turn": turn }),
        ),
        AttemptUpdate::ConversationStatus {
            conversation_id,
            status,
        } => envelope(
            "conversation.status",
            json!({ "conversation_id": conversation_id, "status": status }),
        ),
        AttemptUpdate::StreamError { code, detail } => error_msg(*code, detail, None),
    }
}

/// Per-user broadcast channels and connection counts.
#[derive(Debug, Default)]
pub struct WsHub {
    users: Mutex<HashMap<Uuid, broadcast::Sender<Arc<str>>>>,
    conns: Mutex<HashMap<Uuid, usize>>,
    limits: WsLimits,
}

/// Releases a connection slot when the socket task ends.
struct Slot {
    hub: Arc<WsHub>,
    user_id: Uuid,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut c = self.hub.conns.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(n) = c.get_mut(&self.user_id) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.remove(&self.user_id);
            }
        }
    }
}

impl WsHub {
    /// A hub with these limits.
    pub fn with_limits(limits: WsLimits) -> Self {
        WsHub {
            limits,
            ..WsHub::default()
        }
    }

    /// The limits.
    pub fn limits(&self) -> WsLimits {
        self.limits
    }

    /// Subscribe to a user's messages.
    pub fn subscribe(&self, user_id: Uuid) -> broadcast::Receiver<Arc<str>> {
        let mut users = self.users.lock().unwrap_or_else(|p| p.into_inner());
        users
            .entry(user_id)
            .or_insert_with(|| broadcast::channel(256).0)
            .subscribe()
    }

    fn prune(&self, user_id: Uuid) {
        let mut users = self.users.lock().unwrap_or_else(|p| p.into_inner());
        if users.get(&user_id).is_some_and(|s| s.receiver_count() == 0) {
            users.remove(&user_id);
        }
    }

    fn reserve(self: &Arc<Self>, user_id: Uuid) -> Option<Slot> {
        let mut c = self.conns.lock().unwrap_or_else(|p| p.into_inner());
        let n = c.entry(user_id).or_default();
        if *n >= self.limits.max_connections_per_user {
            return None;
        }
        *n += 1;
        Some(Slot {
            hub: Arc::clone(self),
            user_id,
        })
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
        tracing::warn!(
            origin = headers
                .get(header::ORIGIN)
                .and_then(|v| v.to_str().ok())
                .unwrap_or(""),
            allowed = ?state.cfg.allowed_origins,
            "WebSocket upgrade rejected: Origin is not in CORS_ALLOWED_ORIGINS \
             (running the web app on another dev port? add its origin)"
        );
        return Err(ApiError::new(ErrorCode::Forbidden, "Origin not allowed."));
    }
    let user_id = principal.user_id;
    let slot = state.hub.reserve(user_id).ok_or_else(|| {
        ApiError(CoreError {
            retry_after_secs: Some(5),
            ..CoreError::with_detail(ErrorCode::RateLimited, "Too many open connections.")
        })
    })?;
    Ok(ws
        .protocols([SUBPROTOCOL])
        .max_message_size(MAX_WS_MESSAGE_BYTES)
        .max_frame_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            serve(socket, state, user_id, tok).await;
            drop(slot);
        }))
}

#[derive(Debug, Deserialize)]
struct ClientEnvelope {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    #[serde(default)]
    payload: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartPayload {
    stream_id: Uuid,
    task: FreeSpeechTask,
    item_id: Option<Uuid>,
    conversation_id: Option<Uuid>,
    attempt_id: Option<Uuid>,
    codec: StreamCodec,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EndPayload {
    stream_id: Uuid,
    last_seq: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelPayload {
    stream_id: Uuid,
}

/// One open stream on a connection.
struct ActiveStream {
    stream_id: Uuid,
    attempt_id: Uuid,
    codec: StreamCodec,
    audio: mpsc::Sender<StreamChunk>,
    last_seq: Option<u32>,
    received_ms: u32,
    max_ms: u32,
    started: Instant,
    last_audio: Instant,
    last_ack: Instant,
    acked: (Option<u32>, u32),
    compressed: Vec<u8>,
}

impl ActiveStream {
    fn ack(&mut self) -> String {
        self.last_ack = Instant::now();
        self.acked = (self.last_seq, self.received_ms);
        envelope(
            "stream.ack",
            json!({
                "stream_id": self.stream_id,
                "attempt_id": self.attempt_id,
                "received_seq": self.last_seq,
                "received_ms": self.received_ms.min(self.max_ms),
                "max_duration_ms": self.max_ms,
            }),
        )
    }

    fn needs_ack(&self) -> bool {
        self.acked != (self.last_seq, self.received_ms)
    }
}

/// Token bucket on inbound frames.
struct Bucket {
    tokens: f64,
    rate: f64,
    burst: f64,
    at: Instant,
}

impl Bucket {
    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens =
            (self.tokens + now.duration_since(self.at).as_secs_f64() * self.rate).min(self.burst);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

type Sink = SplitSink<WebSocket, Message>;

struct Conn {
    state: AppState,
    user_id: Uuid,
    sink: Sink,
    stream: Option<ActiveStream>,
    /// A chunk waiting for room in the forwarding channel (backpressure).
    pending: Option<StreamChunk>,
    /// Finish the stream once `pending` is delivered.
    end_after_pending: bool,
}

enum Flow {
    Continue,
    Close,
}

fn flow(ok: bool) -> Flow {
    if ok { Flow::Continue } else { Flow::Close }
}

impl Conn {
    async fn send(&mut self, text: String) -> bool {
        self.sink.send(Message::Text(text.into())).await.is_ok()
    }

    async fn reply(&mut self, text: String) -> Flow {
        flow(self.send(text).await)
    }

    /// Abandon the open stream (core fails the attempt and deletes its audio).
    fn cancel_stream(&mut self) {
        self.stream = None;
        self.pending = None;
        self.end_after_pending = false;
    }

    async fn stream_error(
        &mut self,
        code: ErrorCode,
        detail: &str,
        in_reply_to: Option<Uuid>,
    ) -> Flow {
        self.cancel_stream();
        self.reply(error_msg(code, detail, in_reply_to)).await
    }

    /// Send End (decoding a compressed buffer first) and close the stream.
    async fn finish_stream(&mut self) -> Flow {
        let Some(mut s) = self.stream.take() else {
            return Flow::Continue;
        };
        if s.codec != StreamCodec::Pcm16le16k {
            let bytes = std::mem::take(&mut s.compressed);
            let mime = match s.codec {
                StreamCodec::WebmOpus => "audio/webm",
                StreamCodec::OggOpus => "audio/ogg",
                _ => "audio/mp4",
            };
            let audio = self.state.core.audio().clone();
            let max = s.max_ms;
            let decoded =
                tokio::task::spawn_blocking(move || audio.normalise_max(&bytes, mime, max)).await;
            match decoded {
                Ok(Ok(a)) => {
                    s.received_ms = a.duration_ms.min(max);
                    for c in a.pcm16.chunks(MAX_STREAM_FRAME_BYTES as usize) {
                        if s.audio.send(StreamChunk::Pcm(c.to_vec())).await.is_err() {
                            break;
                        }
                    }
                }
                // Dropping `s` cancels the stream.
                Ok(Err(r)) => return self.reply(error_msg(r.code, &r.detail, None)).await,
                Err(_) => {
                    return self
                        .reply(error_msg(ErrorCode::Internal, "Decoding failed.", None))
                        .await;
                }
            }
        }
        let _ = s.audio.send(StreamChunk::End).await;
        let ack = s.ack();
        self.reply(ack).await
    }

    async fn on_text(&mut self, text: &str) -> Flow {
        let env: ClientEnvelope = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(_) => {
                return self
                    .reply(error_msg(
                        ErrorCode::BadRequest,
                        "Frames must be JSON envelopes.",
                        None,
                    ))
                    .await;
            }
        };
        let Some(id) = env.id.as_deref().and_then(|s| Uuid::parse_str(s).ok()) else {
            return self
                .reply(error_msg(
                    ErrorCode::BadRequest,
                    "Message id must be a UUID.",
                    None,
                ))
                .await;
        };
        match env.kind.as_str() {
            "ping" => {
                self.reply(envelope("pong", json!({ "in_reply_to": id })))
                    .await
            }
            "stream.start" => self.on_start(id, env.payload).await,
            "stream.end" => {
                let Ok(p) = serde_json::from_value::<EndPayload>(env.payload) else {
                    return self
                        .reply(error_msg(
                            ErrorCode::BadRequest,
                            "Invalid stream.end payload.",
                            Some(id),
                        ))
                        .await;
                };
                let last = match &self.stream {
                    Some(s) if s.stream_id == p.stream_id => s.last_seq,
                    _ => {
                        return self
                            .reply(error_msg(
                                ErrorCode::InvalidState,
                                "No such open stream.",
                                Some(id),
                            ))
                            .await;
                    }
                };
                if last != Some(p.last_seq) {
                    return self
                        .stream_error(
                            ErrorCode::BadRequest,
                            "last_seq does not match the frames received; the stream was cancelled.",
                            Some(id),
                        )
                        .await;
                }
                if self.pending.is_some() {
                    self.end_after_pending = true;
                    Flow::Continue
                } else {
                    self.finish_stream().await
                }
            }
            "stream.cancel" => {
                let Ok(p) = serde_json::from_value::<CancelPayload>(env.payload) else {
                    return self
                        .reply(error_msg(
                            ErrorCode::BadRequest,
                            "Invalid stream.cancel payload.",
                            Some(id),
                        ))
                        .await;
                };
                if self
                    .stream
                    .as_ref()
                    .is_some_and(|s| s.stream_id == p.stream_id)
                {
                    self.cancel_stream();
                    Flow::Continue
                } else {
                    self.reply(error_msg(
                        ErrorCode::InvalidState,
                        "No such open stream.",
                        Some(id),
                    ))
                    .await
                }
            }
            "audio.chunk" => {
                self.reply(error_msg(
                    ErrorCode::BadRequest,
                    "audio.chunk is withdrawn; use stream.start and binary frames.",
                    Some(id),
                ))
                .await
            }
            _ => {
                self.reply(error_msg(
                    ErrorCode::BadRequest,
                    "Unknown message type.",
                    Some(id),
                ))
                .await
            }
        }
    }

    async fn on_start(&mut self, id: Uuid, payload: Value) -> Flow {
        if self.stream.is_some() {
            return self
                .reply(error_msg(
                    ErrorCode::InvalidState,
                    "A stream is already open on this connection.",
                    Some(id),
                ))
                .await;
        }
        let p: StartPayload = match serde_json::from_value(payload) {
            Ok(p) => p,
            Err(e) => {
                return self
                    .reply(error_msg(
                        ErrorCode::ValidationFailed,
                        &format!("Invalid stream.start payload: {e}"),
                        Some(id),
                    ))
                    .await;
            }
        };
        let req = StreamStartRequest {
            stream_id: p.stream_id,
            task: p.task,
            item_id: p.item_id,
            conversation_id: p.conversation_id,
            attempt_id: p.attempt_id,
            codec: p.codec,
        };
        match self.state.core.start_stream(self.user_id, req).await {
            Ok(h) => {
                let now = Instant::now();
                let mut s = ActiveStream {
                    stream_id: p.stream_id,
                    attempt_id: h.attempt_id,
                    codec: p.codec,
                    audio: h.audio,
                    last_seq: None,
                    received_ms: 0,
                    max_ms: h.max_duration_ms,
                    started: now,
                    last_audio: now,
                    last_ack: now,
                    acked: (None, 0),
                    compressed: Vec::new(),
                };
                let ack = s.ack();
                self.stream = Some(s);
                self.reply(ack).await
            }
            Err(e) => {
                let detail = e
                    .detail
                    .clone()
                    .or_else(|| {
                        e.errors
                            .first()
                            .map(|f| format!("{}: {}", f.pointer, f.detail))
                    })
                    .unwrap_or_else(|| e.code.title().to_owned());
                self.reply(error_msg(e.code, &detail, Some(id))).await
            }
        }
    }

    async fn on_binary(&mut self, data: &[u8]) -> Flow {
        let Some(s) = self.stream.as_mut() else {
            return self
                .reply(error_msg(
                    ErrorCode::BadRequest,
                    "Send stream.start before audio frames.",
                    None,
                ))
                .await;
        };
        if data.len() < 4 {
            return self
                .stream_error(
                    ErrorCode::BadRequest,
                    "Audio frames start with a 4-byte sequence number.",
                    None,
                )
                .await;
        }
        let seq = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        let audio = &data[4..];
        if audio.len() > MAX_STREAM_FRAME_BYTES as usize {
            return self
                .stream_error(
                    ErrorCode::PayloadTooLarge,
                    "Audio frames carry at most 65536 bytes.",
                    None,
                )
                .await;
        }
        let expected = s.last_seq.map_or(0, |l| l.wrapping_add(1));
        if seq != expected {
            return self
                .stream_error(
                    ErrorCode::BadRequest,
                    "Audio frame out of sequence (gap or duplicate); the stream was cancelled.",
                    None,
                )
                .await;
        }
        if s.codec == StreamCodec::Pcm16le16k && !audio.len().is_multiple_of(2) {
            return self
                .stream_error(
                    ErrorCode::BadRequest,
                    "PCM16 frames carry whole samples.",
                    None,
                )
                .await;
        }
        if s.codec != StreamCodec::Pcm16le16k
            && s.compressed.len() + audio.len() > MAX_COMPRESSED_BYTES
        {
            return self
                .stream_error(
                    ErrorCode::PayloadTooLarge,
                    "The recording is too large.",
                    None,
                )
                .await;
        }
        s.last_seq = Some(seq);
        s.last_audio = Instant::now();
        let hit_limit;
        let chunk = if s.codec == StreamCodec::Pcm16le16k {
            let room = (s.max_ms.saturating_sub(s.received_ms) as usize) * PCM_BYTES_PER_MS;
            let take = audio.len().min(room);
            s.received_ms += u32::try_from(take / PCM_BYTES_PER_MS).unwrap_or(0);
            hit_limit = s.received_ms >= s.max_ms;
            Some(StreamChunk::Pcm(audio[..take].to_vec()))
        } else {
            s.compressed.extend_from_slice(audio);
            // Compressed audio is sent in real time: estimate its length from the clock.
            let elapsed = s.started.elapsed();
            s.received_ms = u32::try_from(elapsed.as_millis())
                .unwrap_or(u32::MAX)
                .min(s.max_ms);
            hit_limit = elapsed >= Duration::from_millis(u64::from(s.max_ms) + 5_000);
            None
        };
        if let Some(c) = chunk {
            match s.audio.try_send(c) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(c)) => self.pending = Some(c),
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    // The service side ended; it reports why on the hub.
                    self.cancel_stream();
                    return Flow::Continue;
                }
            }
        }
        if hit_limit {
            if !self
                .send(error_msg(
                    ErrorCode::AudioTooLong,
                    "The answer reached the time limit; it is being scored now.",
                    None,
                ))
                .await
            {
                return Flow::Close;
            }
            if self.pending.is_some() {
                self.end_after_pending = true;
                return Flow::Continue;
            }
            return self.finish_stream().await;
        }
        if self.pending.is_none()
            && let Some(s) = self.stream.as_mut()
            && s.last_ack.elapsed() >= ACK_EVERY
        {
            let ack = s.ack();
            return self.reply(ack).await;
        }
        Flow::Continue
    }

    /// Deliver the pending chunk (called when the channel has room).
    async fn on_room(&mut self, permit: mpsc::OwnedPermit<StreamChunk>) -> Flow {
        if let Some(c) = self.pending.take() {
            permit.send(c);
        }
        if self.end_after_pending {
            self.end_after_pending = false;
            return self.finish_stream().await;
        }
        match self.stream.as_mut() {
            Some(s) => {
                let ack = s.ack();
                self.reply(ack).await
            }
            None => Flow::Continue,
        }
    }
}

async fn reserve_room(
    tx: Option<mpsc::Sender<StreamChunk>>,
) -> Result<mpsc::OwnedPermit<StreamChunk>, ()> {
    match tx {
        Some(tx) => tx.reserve_owned().await.map_err(|_| ()),
        None => std::future::pending().await,
    }
}

async fn serve(socket: WebSocket, state: AppState, user_id: Uuid, tok: String) {
    let limits = state.hub.limits();
    let mut rx = state.hub.subscribe(user_id);
    let (sink, mut stream): (Sink, SplitStream<WebSocket>) = socket.split();
    let mut conn = Conn {
        state: state.clone(),
        user_id,
        sink,
        stream: None,
        pending: None,
        end_after_pending: false,
    };
    let mut recheck = tokio::time::interval(Duration::from_secs(60));
    recheck.tick().await;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut bucket = Bucket {
        tokens: limits.frame_burst,
        rate: limits.frames_per_sec,
        burst: limits.frame_burst,
        at: Instant::now(),
    };
    let mut last_inbound = Instant::now();
    loop {
        let room_tx = if conn.pending.is_some() {
            conn.stream.as_ref().map(|s| s.audio.clone())
        } else {
            None
        };
        let reading = conn.pending.is_none();
        let next = tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => conn.reply(text.as_ref().to_owned()).await,
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(%user_id, skipped = n, "ws client lagging");
                    Flow::Continue
                }
                Err(broadcast::error::RecvError::Closed) => Flow::Close,
            },
            permit = reserve_room(room_tx), if !reading => match permit {
                Ok(p) => conn.on_room(p).await,
                Err(()) => { conn.cancel_stream(); Flow::Continue }
            },
            incoming = stream.next(), if reading => {
                last_inbound = Instant::now();
                if bucket.take() {
                    match incoming {
                        Some(Ok(Message::Text(t))) => conn.on_text(t.as_str()).await,
                        Some(Ok(Message::Binary(b))) => conn.on_binary(&b).await,
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => Flow::Close,
                        Some(Ok(_)) => Flow::Continue,
                    }
                } else {
                    let _ = conn.send(error_msg(ErrorCode::RateLimited, "Too many messages.", None)).await;
                    let _ = conn.sink.send(Message::Close(Some(CloseFrame { code: 4429, reason: "rate limited".into() }))).await;
                    Flow::Close
                }
            },
            _ = tick.tick() => {
                if last_inbound.elapsed() >= limits.idle_timeout {
                    let _ = conn.sink.send(Message::Close(Some(CloseFrame { code: 4408, reason: "idle".into() }))).await;
                    Flow::Close
                } else if conn.stream.as_ref().is_some_and(|s| s.last_audio.elapsed() >= limits.stream_idle_timeout) {
                    conn.stream_error(ErrorCode::BadRequest, "No audio for too long; the stream was cancelled.", None).await
                } else if conn.pending.is_none() && conn.stream.as_ref().is_some_and(ActiveStream::needs_ack) {
                    let ack = conn.stream.as_mut().map(ActiveStream::ack).unwrap_or_default();
                    conn.reply(ack).await
                } else {
                    Flow::Continue
                }
            },
            _ = recheck.tick() => {
                if matches!(state.core.authenticate(&tok).await, Ok(Some(_))) {
                    Flow::Continue
                } else {
                    let _ = conn.sink.send(Message::Close(Some(CloseFrame { code: 4401, reason: "session ended".into() }))).await;
                    Flow::Close
                }
            }
        };
        if matches!(next, Flow::Close) {
            break;
        }
    }
    // Dropping an open stream cancels it (the attempt fails and its audio is deleted).
    conn.cancel_stream();
    drop(rx);
    state.hub.prune(user_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_limit_fits_a_full_audio_frame() {
        assert!(MAX_WS_MESSAGE_BYTES >= MAX_STREAM_FRAME_BYTES as usize + 4);
    }

    #[test]
    fn updates_render_as_envelopes() {
        let v: Value = serde_json::from_str(&update_message(&AttemptUpdate::StreamError {
            code: ErrorCode::TtsUnavailable,
            detail: "x".into(),
        }))
        .unwrap();
        assert_eq!(v["type"], "error");
        assert_eq!(v["payload"]["code"], "tts_unavailable");
        assert!(v["payload"]["in_reply_to"].is_null());
    }
}
