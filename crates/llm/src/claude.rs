//! Anthropic Claude provider (paid, opt-in): Messages API over `reqwest` +
//! rustls, streamed as server-sent events, with JSON structured output
//! (`output_config.format`).
//!
//! Constructed only by [`crate::provider_from_env`] when `LLM_PROVIDER=claude`
//! and both `LLM_API_KEY` and `LLM_MODEL` are set. Tests point it at a local
//! mock server with [`ClaudeProvider::with_base_url`].

use serde_json::Value;

use crate::providers::{http_client, net_error, with_deadline};
use crate::{CoachProvider, LlmError, LlmRequest, LlmResponse};

/// Default API base URL.
pub const CLAUDE_BASE_URL: &str = "https://api.anthropic.com";
/// `anthropic-version` header sent.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Output token floor: adaptive thinking counts against `max_tokens`, so the
/// coach's 300-token cap would truncate replies.
pub const CLAUDE_MIN_MAX_TOKENS: u32 = 4096;

/// Anthropic Claude (paid).
#[derive(Clone)]
pub struct ClaudeProvider {
    api_key: String,
    model: String,
    base_url: String,
    effort: Option<String>,
    client: reqwest::Client,
}

impl ClaudeProvider {
    /// A provider with an API key and model ID.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: model.into(),
            base_url: CLAUDE_BASE_URL.to_owned(),
            effort: None,
            client: http_client(),
        }
    }

    /// Use another base URL (tests: a local mock server).
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }

    /// Send `output_config.effort` (`low`, `medium`, ...). Unset = model default.
    pub fn with_effort(mut self, effort: Option<String>) -> Self {
        self.effort = effort.filter(|e| !e.trim().is_empty());
        self
    }

    /// True if a non-empty key is configured.
    pub fn has_key(&self) -> bool {
        !self.api_key.is_empty()
    }

    /// The request body for a completion (exposed for tests).
    pub fn request_body(&self, request: &LlmRequest) -> Value {
        let mut output_config = serde_json::json!({
            "format": {"type": "json_schema", "schema": strip_unsupported(&request.output_schema)},
        });
        if let Some(e) = &self.effort {
            output_config["effort"] = Value::String(e.clone());
        }
        // No `temperature`: API version 2026-10-21 rejects sampling parameters.
        serde_json::json!({
            "model": self.model,
            "max_tokens": request.max_output_tokens.max(CLAUDE_MIN_MAX_TOKENS),
            "stream": true,
            "system": request.system,
            "messages": [{"role": "user", "content": request.user}],
            "output_config": output_config,
        })
    }

    /// A streamed completion: `on_text` gets each text delta as it arrives.
    /// The returned response holds the whole text.
    pub async fn complete_streaming(
        &self,
        request: &LlmRequest,
        mut on_text: impl FnMut(&str) + Send,
    ) -> Result<LlmResponse, LlmError> {
        if !self.has_key() {
            return Err(LlmError::NotConfigured("LLM_API_KEY is empty".into()));
        }
        let body = self.request_body(request);
        let url = format!("{}/v1/messages", self.base_url);
        with_deadline(request.timeout_ms, async {
            let mut resp = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("accept", "text/event-stream")
                .json(&body)
                .send()
                .await
                .map_err(|e| net_error(&e))?;
            let status = resp.status();
            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                let msg = format!(
                    "claude HTTP {status}: {}",
                    text.chars().take(300).collect::<String>()
                );
                return Err(match status.as_u16() {
                    401 | 403 => LlmError::NotConfigured(msg),
                    400 | 404 | 413 | 422 => LlmError::BadResponse(msg),
                    _ => LlmError::Unavailable(msg),
                });
            }
            let mut parser = SseParser::default();
            let mut acc = StreamAccumulator::default();
            while let Some(chunk) = resp.chunk().await.map_err(|e| net_error(&e))? {
                for ev in parser.push(&chunk) {
                    if let Some(delta) = acc.apply(&ev)? {
                        on_text(&delta);
                    }
                }
                if acc.stopped {
                    break;
                }
            }
            acc.finish(&self.model)
        })
        .await
    }
}

impl std::fmt::Debug for ClaudeProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeProvider")
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("effort", &self.effort)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

#[async_trait::async_trait]
impl CoachProvider for ClaudeProvider {
    fn name(&self) -> &'static str {
        "claude"
    }
    fn model(&self) -> &str {
        &self.model
    }
    fn is_paid(&self) -> bool {
        true
    }
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.complete_streaming(request, |_| {}).await
    }
}

/// Structured outputs do not accept string length constraints: drop them
/// (the guardrail enforces the length).
fn strip_unsupported(schema: &Value) -> Value {
    match schema {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "minLength" | "maxLength"))
                .map(|(k, v)| (k.clone(), strip_unsupported(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(strip_unsupported).collect()),
        v => v.clone(),
    }
}

/// One server-sent event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// `event:` field (empty if absent).
    pub event: String,
    /// Joined `data:` lines.
    pub data: String,
}

/// Incremental SSE parser (bytes may split anywhere, including inside UTF-8).
#[derive(Debug, Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    /// Feed bytes; returns the events completed by them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buf.extend(bytes.iter().filter(|b| **b != b'\r'));
        let mut out = Vec::new();
        while let Some(pos) = self.buf.windows(2).position(|w| w == b"\n\n") {
            let block: Vec<u8> = self.buf.drain(..pos + 2).collect();
            let text = String::from_utf8_lossy(&block);
            let mut ev = SseEvent {
                event: String::new(),
                data: String::new(),
            };
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    ev.event = v.trim().to_owned();
                } else if let Some(v) = line.strip_prefix("data:") {
                    if !ev.data.is_empty() {
                        ev.data.push('\n');
                    }
                    ev.data.push_str(v.strip_prefix(' ').unwrap_or(v));
                }
            }
            if !ev.event.is_empty() || !ev.data.is_empty() {
                out.push(ev);
            }
        }
        out
    }
}

/// Folds Messages API stream events into a response.
#[derive(Debug, Default)]
pub struct StreamAccumulator {
    text: String,
    model: Option<String>,
    input_tokens: Option<u32>,
    output_tokens: Option<u32>,
    stop_reason: Option<String>,
    /// True after `message_stop`.
    pub stopped: bool,
}

fn as_u32(v: &Value) -> Option<u32> {
    v.as_u64().and_then(|n| u32::try_from(n).ok())
}

impl StreamAccumulator {
    /// Apply one event; returns a text delta if the event carried one.
    pub fn apply(&mut self, ev: &SseEvent) -> Result<Option<String>, LlmError> {
        if ev.data.is_empty() {
            return Ok(None);
        }
        let v: Value = serde_json::from_str(&ev.data)
            .map_err(|e| LlmError::BadResponse(format!("bad SSE data: {e}")))?;
        let kind = v["type"].as_str().unwrap_or(ev.event.as_str());
        match kind {
            "message_start" => {
                self.model = v["message"]["model"].as_str().map(str::to_owned);
                self.input_tokens = as_u32(&v["message"]["usage"]["input_tokens"]);
            }
            "content_block_delta" => {
                if v["delta"]["type"] == "text_delta" {
                    let t = v["delta"]["text"].as_str().unwrap_or_default().to_owned();
                    self.text.push_str(&t);
                    return Ok(Some(t));
                }
            }
            "message_delta" => {
                if let Some(r) = v["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(r.to_owned());
                }
                if let Some(n) = as_u32(&v["usage"]["output_tokens"]) {
                    self.output_tokens = Some(n);
                }
            }
            "message_stop" => self.stopped = true,
            "error" => {
                let et = v["error"]["type"].as_str().unwrap_or("error");
                let msg = v["error"]["message"].as_str().unwrap_or_default();
                return Err(LlmError::Unavailable(format!("claude stream {et}: {msg}")));
            }
            _ => {} // ping, content_block_start/stop, thinking deltas
        }
        Ok(None)
    }

    /// The final response; fails on a truncated or refused message.
    pub fn finish(self, requested_model: &str) -> Result<LlmResponse, LlmError> {
        match self.stop_reason.as_deref() {
            Some("end_turn") | Some("stop_sequence") => {}
            Some(other) => {
                return Err(LlmError::BadResponse(format!("stop_reason {other}")));
            }
            None => return Err(LlmError::BadResponse("stream ended early".into())),
        }
        Ok(LlmResponse {
            text: self.text,
            model: self.model.unwrap_or_else(|| requested_model.to_owned()),
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_parser_handles_split_chunks() {
        let raw = "event: ping\r\ndata: {\"type\":\"ping\"}\r\n\r\nevent: x\ndata: {\"a\":\n";
        let mut p = SseParser::default();
        let bytes = raw.as_bytes();
        let mut evs = p.push(&bytes[..7]);
        evs.extend(p.push(&bytes[7..]));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].event, "ping");
        let evs = p.push(b"data: 1}\n\n");
        assert_eq!(evs[0].data, "{\"a\":\n1}");
    }

    #[test]
    fn schema_is_stripped() {
        let s = strip_unsupported(&crate::output_schema());
        assert!(!s.to_string().contains("Length"));
        assert_eq!(s["additionalProperties"], false);
    }

    #[test]
    fn body_has_no_sampling_params() {
        let p = ClaudeProvider::new("k", "m").with_effort(Some("low".into()));
        let req = LlmRequest {
            system: "s".into(),
            user: "u".into(),
            output_schema: crate::output_schema(),
            max_output_tokens: 300,
            temperature: 0.3,
            timeout_ms: 1000,
        };
        let b = p.request_body(&req);
        assert!(b.get("temperature").is_none());
        assert_eq!(b["max_tokens"], CLAUDE_MIN_MAX_TOKENS);
        assert_eq!(b["output_config"]["effort"], "low");
        assert_eq!(b["stream"], true);
    }
}
