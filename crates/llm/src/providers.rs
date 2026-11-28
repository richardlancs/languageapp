//! Coach providers. Network calls are placeholders on `phase2/foundation`
//! (they answer `Unavailable`); `phase2/coach` implements them with `reqwest`.

use crate::{CoachProvider, LlmError, LlmRequest, LlmResponse};

/// Local Ollama (`POST {base_url}/api/chat`, `format` = the output schema). Free; the default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaProvider {
    base_url: String,
    model: String,
}

impl OllamaProvider {
    /// A provider for the given base URL and model tag.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: model.into(),
        }
    }

    /// Base URL.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

#[async_trait::async_trait]
impl CoachProvider for OllamaProvider {
    fn name(&self) -> &'static str {
        "ollama"
    }
    fn model(&self) -> &str {
        &self.model
    }
    fn is_paid(&self) -> bool {
        false
    }
    async fn complete(&self, _request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        Err(LlmError::Unavailable(format!(
            "ollama at {} is not implemented yet (P2-ENG-5)",
            self.base_url
        )))
    }
}

/// Anthropic Claude (paid). Constructed only by `provider_from_env` when
/// `LLM_PROVIDER=claude` and both `LLM_API_KEY` and `LLM_MODEL` are set.
#[derive(Clone)]
pub struct ClaudeProvider {
    api_key: String,
    model: String,
}

impl ClaudeProvider {
    /// A provider with an API key and model ID.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: model.into(),
        }
    }

    /// True if a non-empty key is configured.
    pub fn has_key(&self) -> bool {
        !self.api_key.is_empty()
    }
}

impl std::fmt::Debug for ClaudeProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeProvider")
            .field("model", &self.model)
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
    async fn complete(&self, _request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        Err(LlmError::Unavailable(
            "claude is not implemented yet (P2-ENG-5)".to_owned(),
        ))
    }
}

/// Deterministic provider for tests: always returns `reply`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeProvider {
    reply: String,
}

impl FakeProvider {
    /// A fake that returns `reply` verbatim.
    pub fn with_reply(reply: impl Into<String>) -> Self {
        Self {
            reply: reply.into(),
        }
    }
}

impl Default for FakeProvider {
    fn default() -> Self {
        Self::with_reply(
            r#"{"message":"Good effort. Keep practising this sound.","words":[],"phonemes":[]}"#,
        )
    }
}

#[async_trait::async_trait]
impl CoachProvider for FakeProvider {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn model(&self) -> &str {
        "fake"
    }
    fn is_paid(&self) -> bool {
        false
    }
    async fn complete(&self, _request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        Ok(LlmResponse {
            text: self.reply.clone(),
            model: "fake".to_owned(),
            input_tokens: None,
            output_tokens: None,
        })
    }
}
