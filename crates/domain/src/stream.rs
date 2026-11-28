//! Streaming audio over the WebSocket (P3-BE-2). JSON control frames carry
//! these payloads; audio bytes travel in binary frames (see
//! `openapi/ws-messages.schema.json`, `StreamStartMessage`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::FreeSpeechTask;

/// Largest binary audio frame, bytes.
pub const MAX_STREAM_FRAME_BYTES: u32 = 65_536;
/// Unacknowledged audio the client may have in flight, milliseconds (backpressure).
pub const STREAM_WINDOW_MS: u32 = 5_000;

/// Audio codec of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamCodec {
    /// Opus in WebM (Chrome, Firefox, Edge MediaRecorder).
    WebmOpus,
    /// Opus in Ogg.
    OggOpus,
    /// AAC in MP4 (Safari MediaRecorder).
    Mp4Aac,
    /// Raw 16-bit little-endian PCM, 16 kHz mono (AudioWorklet capture).
    Pcm16le16k,
}

/// Client `stream.start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamStart {
    /// Client-chosen stream ID (UUID); every later frame refers to it.
    pub stream_id: Uuid,
    /// Task.
    pub task: FreeSpeechTask,
    /// Prompt item for picture/question/interview tasks.
    pub item_id: Option<Uuid>,
    /// Conversation for `conversation_turn`.
    pub conversation_id: Option<Uuid>,
    /// Codec of the binary frames.
    pub codec: StreamCodec,
}

/// Server `stream.ack`: how much audio the server has consumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamAck {
    /// Stream.
    pub stream_id: Uuid,
    /// The attempt created for this stream.
    pub attempt_id: Uuid,
    /// Highest binary frame sequence number received.
    pub received_seq: u32,
    /// Audio decoded so far, milliseconds.
    pub received_ms: u32,
    /// Hard limit for this stream, milliseconds.
    pub max_duration_ms: u32,
}
