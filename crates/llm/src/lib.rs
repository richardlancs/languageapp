//! LLM coach (P2-ENG-5): provider-agnostic client, prompt, guardrails and fallback.
//!
//! Providers implement [`CoachProvider`]: [`OllamaProvider`] (local, free, the
//! default), [`ClaudeProvider`] (paid; only selected with `LLM_PROVIDER=claude`
//! plus `LLM_API_KEY` and `LLM_MODEL`), and [`FakeProvider`] (deterministic, CI).
//! Only scores, words, L1, level and UI language are ever sent: no raw audio,
//! names or email. [`Coach::coach`] never fails: on any provider or guardrail
//! error it returns the rule-template text.
//!
//! Status: frozen API; provider calls, prompt and cache are placeholders on
//! `phase2/foundation`, filled in on `phase2/coach`.

#![forbid(unsafe_code)]

mod providers;

use std::sync::Arc;

use clearspeak_domain::{
    CoachDelta, CoachMessage, CoachRequest, CoachSource, FeedbackTip, Phoneme,
};
use serde::{Deserialize, Serialize};

pub use providers::{ClaudeProvider, FakeProvider, OllamaProvider};

/// Env var choosing the provider: `ollama` (default), `claude`, `fake` or `off`.
pub const ENV_PROVIDER: &str = "LLM_PROVIDER";
/// Env var with the paid provider's API key.
pub const ENV_API_KEY: &str = "LLM_API_KEY";
/// Env var with the paid provider's model ID.
pub const ENV_MODEL: &str = "LLM_MODEL";
/// Env var with the Ollama base URL.
pub const ENV_OLLAMA_URL: &str = "OLLAMA_URL";
/// Env var with the Ollama model tag.
pub const ENV_OLLAMA_MODEL: &str = "OLLAMA_MODEL";
/// Default Ollama base URL.
pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
/// Default Ollama model (installed locally).
pub const DEFAULT_OLLAMA_MODEL: &str = "qwen2.5:3b";

/// A provider-level completion request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmRequest {
    /// System prompt.
    pub system: String,
    /// User message (the serialised [`CoachRequest`] plus instructions).
    pub user: String,
    /// JSON Schema the output must follow ([`output_schema`]).
    pub output_schema: serde_json::Value,
    /// Output token cap.
    pub max_output_tokens: u32,
    /// Sampling temperature.
    pub temperature: f32,
    /// Deadline for the whole call, milliseconds.
    pub timeout_ms: u64,
}

/// A provider-level completion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmResponse {
    /// Raw text (expected to be JSON per the schema).
    pub text: String,
    /// Model that answered.
    pub model: String,
    /// Input tokens, if reported.
    pub input_tokens: Option<u32>,
    /// Output tokens, if reported.
    pub output_tokens: Option<u32>,
}

/// Coach and provider errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LlmError {
    /// Missing configuration (key, model, URL).
    #[error("provider not configured: {0}")]
    NotConfigured(String),
    /// Provider unreachable or not implemented.
    #[error("provider unavailable: {0}")]
    Unavailable(String),
    /// Deadline exceeded.
    #[error("provider timed out")]
    Timeout,
    /// Provider answered with something unusable.
    #[error("bad provider response: {0}")]
    BadResponse(String),
    /// Output failed validation or grounding.
    #[error("guardrail rejected output: {0}")]
    Guardrail(String),
}

/// An LLM backend for the coach.
#[async_trait::async_trait]
pub trait CoachProvider: Send + Sync + 'static {
    /// `ollama`, `claude` or `fake`.
    fn name(&self) -> &'static str;
    /// Model ID or tag.
    fn model(&self) -> &str;
    /// True if calls cost money (callers meter and log them).
    fn is_paid(&self) -> bool;
    /// One completion, honouring `request.timeout_ms`.
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError>;
}

/// The JSON object every provider must return.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachOutput {
    /// Explanation and encouragement, in the UI language.
    pub message: String,
    /// Every target word the message mentions (must be in the request).
    pub words: Vec<String>,
    /// Every phoneme the message mentions (must be in the request's findings).
    pub phonemes: Vec<Phoneme>,
}

/// Coach tunables.
#[derive(Debug, Clone, PartialEq)]
pub struct CoachConfig {
    /// Provider deadline, milliseconds.
    pub timeout_ms: u64,
    /// Output token cap.
    pub max_output_tokens: u32,
    /// Sampling temperature.
    pub temperature: f32,
    /// Cache entries kept in memory.
    pub cache_capacity: usize,
    /// Characters per `coach.delta` chunk.
    pub stream_chunk_chars: usize,
}

impl Default for CoachConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 4000,
            max_output_tokens: 300,
            temperature: 0.3,
            cache_capacity: 10_000,
            stream_chunk_chars: 24,
        }
    }
}

/// The coach: cache, provider, guardrails and template fallback.
pub struct Coach {
    provider: Option<Arc<dyn CoachProvider>>,
    config: CoachConfig,
}

impl Coach {
    /// A coach with an explicit provider (`None` = templates only).
    pub fn new(provider: Option<Arc<dyn CoachProvider>>, config: CoachConfig) -> Self {
        Self { provider, config }
    }

    /// A coach configured from the environment ([`provider_from_env`]).
    pub fn from_env() -> Self {
        Self::new(provider_from_env(), CoachConfig::default())
    }

    /// The active provider.
    pub fn provider(&self) -> Option<&dyn CoachProvider> {
        self.provider.as_deref()
    }

    /// The configuration.
    pub fn config(&self) -> &CoachConfig {
        &self.config
    }

    /// Coach text for one attempt. Never fails. Placeholder: always the template.
    pub async fn coach(&self, request: &CoachRequest, fallback: &[FeedbackTip]) -> CoachMessage {
        template_message(request, fallback)
    }
}

/// Provider from `LLM_PROVIDER`: `off`/`none` gives none; `fake` gives the fake;
/// `claude` gives Claude only when `LLM_API_KEY` and `LLM_MODEL` are set (else
/// none); anything else (including unset) gives Ollama.
pub fn provider_from_env() -> Option<Arc<dyn CoachProvider>> {
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let choice = get(ENV_PROVIDER).unwrap_or_else(|| "ollama".to_owned());
    match choice.as_str() {
        "off" | "none" => None,
        "fake" => shared(FakeProvider::default()),
        "claude" => match (get(ENV_API_KEY), get(ENV_MODEL)) {
            (Some(key), Some(model)) => shared(ClaudeProvider::new(key, model)),
            _ => None,
        },
        _ => shared(OllamaProvider::new(
            get(ENV_OLLAMA_URL).unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_owned()),
            get(ENV_OLLAMA_MODEL).unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_owned()),
        )),
    }
}

fn shared<P: CoachProvider>(p: P) -> Option<Arc<dyn CoachProvider>> {
    Some(Arc::new(p))
}

/// JSON Schema of [`CoachOutput`].
pub fn output_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "required": ["message", "words", "phonemes"],
        "additionalProperties": false,
        "properties": {
            "message": { "type": "string", "minLength": 1, "maxLength": 600 },
            "words": { "type": "array", "items": { "type": "string" } },
            "phonemes": { "type": "array", "items": { "type": "string" } }
        }
    })
}

/// Build the provider request. Placeholder prompt.
pub fn build_prompt(request: &CoachRequest, config: &CoachConfig) -> LlmRequest {
    LlmRequest {
        system: String::from("You are a pronunciation coach. Placeholder prompt (P2-ENG-5)."),
        user: serde_json::to_string(request).unwrap_or_default(),
        output_schema: output_schema(),
        max_output_tokens: config.max_output_tokens,
        temperature: config.temperature,
        timeout_ms: config.timeout_ms,
    }
}

/// Parse and ground provider output: valid JSON per the schema, non-empty
/// message, and every word and phoneme listed must appear in the request.
pub fn validate_output(request: &CoachRequest, raw: &str) -> Result<CoachOutput, LlmError> {
    let out: CoachOutput =
        serde_json::from_str(raw).map_err(|e| LlmError::Guardrail(e.to_string()))?;
    if out.message.trim().is_empty() {
        return Err(LlmError::Guardrail("empty message".to_owned()));
    }
    for w in &out.words {
        if !request.words.iter().any(|x| x.eq_ignore_ascii_case(w)) {
            return Err(LlmError::Guardrail(format!(
                "word {w:?} is not in the input"
            )));
        }
    }
    for p in &out.phonemes {
        if !request
            .findings
            .iter()
            .any(|f| f.expected == Some(*p) || f.recognized == Some(*p))
        {
            return Err(LlmError::Guardrail(format!(
                "phoneme {p} is not in the input"
            )));
        }
    }
    Ok(out)
}

/// Rule-template fallback: the composer's tips joined.
pub fn template_message(request: &CoachRequest, fallback: &[FeedbackTip]) -> CoachMessage {
    let text = fallback
        .iter()
        .map(|t| t.message.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    CoachMessage {
        attempt_id: request.attempt_id,
        text,
        source: CoachSource::Template,
    }
}

/// Cache key: L1, level, UI language and the findings (incl. words). Placeholder encoding.
pub fn cache_key(request: &CoachRequest) -> String {
    serde_json::to_string(&(
        &request.l1,
        &request.level,
        &request.ui_lang,
        &request.findings,
    ))
    .unwrap_or_default()
}

/// Cut a validated message into `coach.delta` chunks of at most `max_chars`
/// characters; the last has `done = true`. Always at least one chunk.
pub fn chunk_message(message: &CoachMessage, max_chars: usize) -> Vec<CoachDelta> {
    let chars: Vec<char> = message.text.chars().collect();
    let mut out: Vec<CoachDelta> = chars
        .chunks(max_chars.max(1))
        .enumerate()
        .map(|(i, c)| CoachDelta {
            attempt_id: message.attempt_id,
            seq: u32::try_from(i).unwrap_or(u32::MAX),
            text_delta: c.iter().collect(),
            done: false,
        })
        .collect();
    if out.is_empty() {
        out.push(CoachDelta {
            attempt_id: message.attempt_id,
            seq: 0,
            text_delta: String::new(),
            done: false,
        });
    }
    if let Some(last) = out.last_mut() {
        last.done = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::{CoachFinding, PhoneError, SkillId, TipSeverity};
    use uuid::Uuid;

    fn request() -> CoachRequest {
        CoachRequest {
            attempt_id: Uuid::nil(),
            l1: Some("ja".into()),
            level: None,
            ui_lang: "en".into(),
            item_text: "think".into(),
            words: vec!["think".into()],
            overall_0_100: 62,
            findings: vec![CoachFinding {
                skill_id: "phone:TH".parse::<SkillId>().unwrap(),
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
        }
    }

    #[tokio::test]
    async fn fake_provider_output_passes_guardrails() {
        let req = request();
        let out = FakeProvider::default()
            .complete(&build_prompt(&req, &CoachConfig::default()))
            .await
            .unwrap();
        validate_output(&req, &out.text).unwrap();
    }

    #[test]
    fn ungrounded_output_is_rejected() {
        let raw = r#"{"message":"Try sink.","words":["sink"],"phonemes":[]}"#;
        assert!(validate_output(&request(), raw).is_err());
        let raw = r#"{"message":"Mind the R.","words":[],"phonemes":["R"]}"#;
        assert!(validate_output(&request(), raw).is_err());
    }

    #[test]
    fn chunks_end_with_done() {
        let msg = CoachMessage {
            attempt_id: Uuid::nil(),
            text: "abcdef".into(),
            source: CoachSource::Llm,
        };
        let d = chunk_message(&msg, 4);
        assert_eq!(d.len(), 2);
        assert!(d[1].done && !d[0].done);
        assert_eq!(
            d.iter().map(|x| x.text_delta.as_str()).collect::<String>(),
            "abcdef"
        );
    }
}
