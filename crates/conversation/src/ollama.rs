//! [`OllamaPartner`]: the default partner, local Ollama (`qwen2.5:3b`) with
//! token streaming so the first sentence reaches the TTS before the reply is
//! finished.
//!
//! The model writes JSON (`format` = [`output_schema`]); [`TextFieldStream`]
//! pulls the `text` string out of the partial JSON as it arrives, and each
//! finished sentence is checked with [`check_sentence`] before it is sent to
//! the sink. A sentence that fails before anything was spoken aborts the
//! attempt (one retry, then the scripted line); one that fails later ends the
//! reply at the last good sentence. Whole-reply rules ([`check_reply_with`])
//! run at the end; a failure there is recorded in
//! [`PartnerOutcome::late_violations`] because the audio is already out.
//! When the learner's turn leaves the scene
//! ([`crate::guard::learner_off_topic`]) nothing is streamed: the whole reply
//! is checked first, since that is when the model is most likely to follow
//! the learner off topic.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::guard::learner_off_topic;
use crate::prompt::{fallback_reply, finalize, output_schema, system_prompt, user_message};
use crate::{
    ConversationProvider, LlmError, PartnerConfig, PartnerOutcome, PartnerReply, PartnerRequest,
    ReplySource, ScenarioBank, ScenarioExtras, SentenceSink, check_reply_with, check_sentence,
    elapsed_ms, split_sentences,
};

/// Pulls the decoded value of the top-level `"text"` string out of JSON that
/// arrives in pieces.
#[derive(Debug, Default, Clone)]
pub struct TextFieldStream {
    raw: String,
    scan_from: usize,
    in_text: bool,
    done: bool,
    pending_escape: String,
}

impl TextFieldStream {
    /// Feed more raw output; returns newly decoded text.
    pub fn push(&mut self, chunk: &str) -> String {
        self.raw.push_str(chunk);
        let mut out = String::new();
        if self.done {
            return out;
        }
        if !self.in_text {
            let Some(rel) = self.raw[self.scan_from..].find("\"text\"") else {
                return out;
            };
            let after = self.scan_from + rel + 6;
            let rest = &self.raw[after..];
            let trimmed = rest.trim_start();
            if trimmed.is_empty() {
                return out;
            }
            let Some(r) = trimmed.strip_prefix(':') else {
                // `"text"` was a value, not the key; look further.
                self.scan_from = after;
                return self.push("");
            };
            let r2 = r.trim_start();
            if r2.is_empty() {
                return out;
            }
            if !r2.starts_with('"') {
                self.done = true;
                return out;
            }
            self.in_text = true;
            self.scan_from = self.raw.len() - r2.len() + 1;
        }
        let mut consumed = 0;
        for (i, c) in self.raw[self.scan_from..].char_indices() {
            if !self.pending_escape.is_empty() || c == '\\' {
                self.pending_escape.push(c);
                consumed = i + c.len_utf8();
                if let Some(s) = decode_escape(&self.pending_escape) {
                    out.push_str(&s);
                    self.pending_escape.clear();
                }
                continue;
            }
            consumed = i + c.len_utf8();
            if c == '"' {
                self.done = true;
                break;
            }
            out.push(c);
        }
        self.scan_from += consumed;
        out
    }

    /// True once the closing quote of `text` was seen.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Everything fed so far.
    pub fn raw(&self) -> &str {
        &self.raw
    }
}

/// Decode a complete escape (`\n`, `\"`, `é`), or `None` if more is needed.
fn decode_escape(e: &str) -> Option<String> {
    let mut it = e.chars();
    it.next()?; // backslash
    let c = it.next()?;
    Some(match c {
        'n' | 'r' | 't' => " ".into(),
        'u' => {
            let hex: String = it.collect();
            if hex.len() < 4 {
                return None;
            }
            u32::from_str_radix(&hex[..4], 16)
                .ok()
                .and_then(char::from_u32)
                .map(String::from)
                .unwrap_or_default()
        }
        other => other.to_string(),
    })
}

/// Cut finished sentences off the front of `buf` (a terminator followed by a
/// space); the unfinished tail stays.
fn take_sentences(buf: &mut String, finished: bool) -> Vec<String> {
    let mut out = Vec::new();
    loop {
        let chars: Vec<(usize, char)> = buf.char_indices().collect();
        let mut cut = None;
        let mut k = 0;
        while k < chars.len() {
            let (_, c) = chars[k];
            if matches!(c, '.' | '!' | '?') {
                let mut j = k + 1;
                while j < chars.len() && matches!(chars[j].1, '.' | '!' | '?' | '"' | '\'' | ')') {
                    j += 1;
                }
                if j < chars.len() && chars[j].1.is_whitespace() {
                    cut = Some(chars[j].0);
                    break;
                }
                k = j;
                continue;
            }
            k += 1;
        }
        match cut {
            Some(i) => {
                let s = buf[..i].trim().to_owned();
                *buf = buf[i..].trim_start().to_owned();
                if !s.is_empty() {
                    out.push(s);
                }
            }
            None => break,
        }
    }
    if finished {
        let s = buf.trim().to_owned();
        buf.clear();
        if !s.is_empty() {
            out.push(s);
        }
    }
    out
}

#[derive(Deserialize)]
struct ChatChunk {
    #[serde(default)]
    message: Option<ChatMessage>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct ChatMessage {
    #[serde(default)]
    content: String,
}

/// Local Ollama partner with streaming. Free; the default.
pub struct OllamaPartner {
    base_url: String,
    model: String,
    client: reqwest::Client,
    bank: Arc<ScenarioBank>,
    config: PartnerConfig,
}

impl std::fmt::Debug for OllamaPartner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OllamaPartner")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .finish()
    }
}

/// What one streamed attempt left behind.
#[derive(Default)]
struct Attempt {
    spoken: Vec<String>,
    first_sentence_ms: Option<u64>,
    rejected: Option<String>,
    late: Vec<String>,
}

impl OllamaPartner {
    /// A partner for an Ollama base URL and model tag.
    pub fn new(
        base_url: impl Into<String>,
        model: impl Into<String>,
        bank: Arc<ScenarioBank>,
    ) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            model: model.into(),
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_millis(1500))
                .pool_idle_timeout(Duration::from_secs(120))
                .build()
                .unwrap_or_default(),
            bank,
            config: PartnerConfig::default(),
        }
    }

    /// Replace the tunables.
    pub fn with_config(mut self, config: PartnerConfig) -> Self {
        self.config = config;
        self
    }

    fn body(
        &self,
        system: &str,
        user: &str,
        stream: bool,
        num_predict: u32,
        temperature: f32,
    ) -> serde_json::Value {
        serde_json::json!({
            "model": self.model,
            "stream": stream,
            "format": output_schema(),
            "keep_alive": "30m",
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user},
            ],
            "options": {
                "temperature": temperature,
                "num_predict": num_predict,
                "num_ctx": 4096,
            },
        })
    }

    /// Load the model and fill Ollama's prompt cache with this conversation's
    /// system prompt (call when a conversation starts, while the opening line
    /// plays). Returns the time taken.
    pub async fn warm_up(&self, request: &PartnerRequest) -> Result<Duration, LlmError> {
        let t = Instant::now();
        let extras = self.bank.extras(&request.scenario.id);
        let body = self.body(
            &system_prompt(request, &extras),
            &user_message(request, &extras, None),
            false,
            1,
            self.config.temperature,
        );
        let url = format!("{}/api/chat", self.base_url);
        let resp = tokio::time::timeout(
            Duration::from_secs(60),
            self.client.post(&url).json(&body).send(),
        )
        .await
        .map_err(|_| LlmError::Timeout)?
        .map_err(|e| LlmError::Unavailable(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(LlmError::Unavailable(format!(
                "ollama HTTP {}",
                resp.status()
            )));
        }
        let _ = resp.bytes().await;
        Ok(t.elapsed())
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_attempt(
        &self,
        request: &PartnerRequest,
        extras: &ScenarioExtras,
        system: &str,
        hint: Option<&str>,
        sink: &SentenceSink,
        started: Instant,
        st: &mut Attempt,
    ) -> Result<(), LlmError> {
        let hold = learner_off_topic(request, Some(extras));
        let r = self
            .stream_inner(request, extras, system, hint, sink, started, st, hold)
            .await;
        if !hold || r.is_err() {
            if hold {
                st.spoken.clear();
            }
            return r;
        }
        // Held back: the whole reply must pass before anything is spoken.
        let reply = finalize(request, &st.spoken.join(" "));
        if let Err(e) = check_reply_with(request, &reply, Some(extras)) {
            st.spoken.clear();
            st.late.clear();
            return Err(e);
        }
        st.first_sentence_ms = Some(elapsed_ms(started));
        for s in &st.spoken {
            let _ = sink.send(s.clone());
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_inner(
        &self,
        request: &PartnerRequest,
        extras: &ScenarioExtras,
        system: &str,
        hint: Option<&str>,
        sink: &SentenceSink,
        started: Instant,
        st: &mut Attempt,
        hold: bool,
    ) -> Result<(), LlmError> {
        // A retry samples hotter so it does not repeat the rejected answer.
        let temperature = if hint.is_some() {
            (self.config.temperature + 0.3).min(1.2)
        } else {
            self.config.temperature
        };
        let body = self.body(
            system,
            &user_message(request, extras, hint),
            true,
            self.config.max_output_tokens,
            temperature,
        );
        let url = format!("{}/api/chat", self.base_url);
        let mut resp = self
            .client
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    LlmError::Timeout
                } else {
                    LlmError::Unavailable(e.to_string())
                }
            })?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(LlmError::Unavailable(format!(
                "ollama HTTP {status}: {}",
                text.chars().take(200).collect::<String>()
            )));
        }
        let mut lines = String::new();
        let mut field = TextFieldStream::default();
        let mut buf = String::new();
        let mut finished = false;
        while !finished {
            let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| LlmError::Unavailable(e.to_string()))?
            else {
                break;
            };
            lines.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(nl) = lines.find('\n') {
                let line: String = lines.drain(..=nl).collect();
                if line.trim().is_empty() {
                    continue;
                }
                let c: ChatChunk = serde_json::from_str(line.trim())
                    .map_err(|e| LlmError::BadResponse(e.to_string()))?;
                if let Some(e) = c.error {
                    return Err(LlmError::Unavailable(e));
                }
                if let Some(m) = c.message {
                    buf.push_str(&field.push(&m.content));
                }
                if c.done {
                    finished = true;
                }
            }
            let text_done = field.is_done() || finished;
            for s in take_sentences(&mut buf, text_done) {
                let before = st.spoken.join(" ");
                if let Err(e) = check_sentence(request, &s, &before) {
                    if st.spoken.is_empty() || hold {
                        st.rejected = Some(e.to_string());
                        return Err(e);
                    }
                    st.late.push(format!("dropped sentence: {e}"));
                    return Ok(());
                }
                if !hold {
                    if st.first_sentence_ms.is_none() {
                        st.first_sentence_ms = Some(elapsed_ms(started));
                    }
                    let _ = sink.send(s.clone());
                }
                let question = crate::prompt::is_real_question(&s);
                st.spoken.push(s);
                if question {
                    // One question per turn: the reply ends here.
                    return Ok(());
                }
            }
            if field.is_done() {
                // The rest of the JSON (recasts, wrap_up) is decided locally.
                return Ok(());
            }
        }
        if st.spoken.is_empty() {
            return Err(LlmError::BadResponse(format!(
                "no text in output: {}",
                field.raw().chars().take(200).collect::<String>()
            )));
        }
        Ok(())
    }

    /// A streamed reply with provenance. Never fails: the last resort is the
    /// scripted line (also streamed).
    pub async fn reply_detailed(
        &self,
        request: &PartnerRequest,
        sink: &SentenceSink,
    ) -> PartnerOutcome {
        let started = Instant::now();
        let extras = self.bank.extras(&request.scenario.id);
        let system = system_prompt(request, &extras);
        let mut rejected: Vec<String> = Vec::new();
        let mut attempts = 0;
        for attempt in 0..=self.config.retries {
            attempts += 1;
            let mut st = Attempt::default();
            let hint = rejected.last().cloned();
            let res = tokio::time::timeout(
                Duration::from_millis(self.config.timeout_ms),
                self.stream_attempt(
                    request,
                    &extras,
                    &system,
                    hint.as_deref(),
                    sink,
                    started,
                    &mut st,
                ),
            )
            .await
            .unwrap_or(Err(LlmError::Timeout));
            if st.spoken.is_empty() {
                rejected.push(match res {
                    Err(e) => e.to_string(),
                    Ok(()) => "empty reply".into(),
                });
                continue;
            }
            let reply = finalize(request, &st.spoken.join(" "));
            let mut late = st.late;
            if let Err(e) = res {
                late.push(format!("stream ended early: {e}"));
            }
            if let Err(e) = check_reply_with(request, &reply, Some(&extras)) {
                late.push(e.to_string());
            }
            return PartnerOutcome {
                reply,
                source: if attempt == 0 {
                    ReplySource::Llm
                } else {
                    ReplySource::Retry
                },
                attempts,
                first_sentence_ms: st.first_sentence_ms,
                total_ms: elapsed_ms(started),
                late_violations: late,
                rejected,
            };
        }
        let reply = fallback_reply(request, &extras);
        let first = Some(elapsed_ms(started));
        for s in split_sentences(&reply.text) {
            let _ = sink.send(s);
        }
        PartnerOutcome {
            reply,
            source: ReplySource::Fallback,
            attempts,
            first_sentence_ms: first,
            total_ms: elapsed_ms(started),
            late_violations: Vec::new(),
            rejected,
        }
    }
}

#[async_trait::async_trait]
impl ConversationProvider for OllamaPartner {
    fn name(&self) -> &'static str {
        "ollama"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn is_paid(&self) -> bool {
        false
    }

    async fn reply(&self, request: &PartnerRequest) -> Result<PartnerReply, LlmError> {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        Ok(self.reply_detailed(request, &tx).await.reply)
    }

    async fn reply_streaming(
        &self,
        request: &PartnerRequest,
        sink: &SentenceSink,
    ) -> Result<PartnerOutcome, LlmError> {
        Ok(self.reply_detailed(request, sink).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_field_streams_across_chunk_boundaries() {
        let raw = r#"{"text": "Hi there. Café \"time\"? Sure!", "recasts": [], "wrap_up": false}"#;
        for size in [1, 2, 3, 7, 100] {
            let mut f = TextFieldStream::default();
            let mut out = String::new();
            let chars: Vec<char> = raw.chars().collect();
            for c in chars.chunks(size) {
                out.push_str(&f.push(&c.iter().collect::<String>()));
            }
            assert_eq!(out, "Hi there. Café \"time\"? Sure!", "chunk {size}");
            assert!(f.is_done());
        }
        let mut f = TextFieldStream::default();
        assert_eq!(f.push(r#"{"recasts":["text"],"text":"Ok."}"#), "Ok.");
    }

    #[test]
    fn sentences_are_cut_only_when_finished() {
        let mut b = String::from("Great. Do you");
        assert_eq!(take_sentences(&mut b, false), vec!["Great."]);
        assert_eq!(b, "Do you");
        b.push_str(" like rice?");
        assert!(take_sentences(&mut b, false).is_empty());
        assert_eq!(take_sentences(&mut b, true), vec!["Do you like rice?"]);
        let mut c = String::from("It costs 3.50 now! Wow... ok ");
        assert_eq!(
            take_sentences(&mut c, false),
            vec!["It costs 3.50 now!", "Wow..."]
        );
    }
}
