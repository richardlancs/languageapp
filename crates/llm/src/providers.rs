//! Coach providers: local Ollama (default), Claude (paid, opt-in; see
//! [`crate::ClaudeProvider`]) and a deterministic fake.

use std::time::Duration;

use serde::Deserialize;

use crate::prompt::{PromptInput, parse_user_message};
use crate::{CoachProvider, LlmError, LlmRequest, LlmResponse};

/// Shared HTTP client settings.
pub(crate) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(1500))
        .pool_idle_timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_default()
}

pub(crate) fn net_error(e: &reqwest::Error) -> LlmError {
    if e.is_timeout() {
        LlmError::Timeout
    } else {
        LlmError::Unavailable(e.to_string())
    }
}

/// Run `fut` under the request deadline.
pub(crate) async fn with_deadline<T>(
    timeout_ms: u64,
    fut: impl std::future::Future<Output = Result<T, LlmError>>,
) -> Result<T, LlmError> {
    tokio::time::timeout(Duration::from_millis(timeout_ms.max(1)), fut)
        .await
        .map_err(|_| LlmError::Timeout)?
}

/// Local Ollama (`POST {base_url}/api/chat`, `format` = the output schema). Free; the default.
#[derive(Debug, Clone)]
pub struct OllamaProvider {
    base_url: String,
    model: String,
    client: reqwest::Client,
}

impl PartialEq for OllamaProvider {
    fn eq(&self, o: &Self) -> bool {
        self.base_url == o.base_url && self.model == o.model
    }
}
impl Eq for OllamaProvider {}

impl OllamaProvider {
    /// A provider for the given base URL and model tag.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            model: model.into(),
            client: http_client(),
        }
    }

    /// Base URL.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

#[derive(Deserialize)]
struct OllamaChat {
    #[serde(default)]
    model: Option<String>,
    message: OllamaMessage,
    #[serde(default)]
    prompt_eval_count: Option<u32>,
    #[serde(default)]
    eval_count: Option<u32>,
    #[serde(default)]
    done_reason: Option<String>,
}

#[derive(Deserialize)]
struct OllamaMessage {
    #[serde(default)]
    content: String,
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
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let body = serde_json::json!({
            "model": self.model,
            "stream": false,
            "format": request.output_schema,
            "keep_alive": "15m",
            "messages": [
                {"role": "system", "content": request.system},
                {"role": "user", "content": request.user},
            ],
            "options": {
                "temperature": request.temperature,
                "num_predict": request.max_output_tokens,
            },
        });
        let url = format!("{}/api/chat", self.base_url);
        with_deadline(request.timeout_ms, async {
            let resp = self
                .client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| net_error(&e))?;
            let status = resp.status();
            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                return Err(LlmError::Unavailable(format!(
                    "ollama HTTP {status}: {}",
                    text.chars().take(200).collect::<String>()
                )));
            }
            let chat: OllamaChat = resp
                .json()
                .await
                .map_err(|e| LlmError::BadResponse(e.to_string()))?;
            if chat.done_reason.as_deref() == Some("length") {
                return Err(LlmError::BadResponse("output hit the token cap".into()));
            }
            Ok(LlmResponse {
                text: chat.message.content,
                model: chat.model.unwrap_or_else(|| self.model.clone()),
                input_tokens: chat.prompt_eval_count,
                output_tokens: chat.eval_count,
            })
        })
        .await
    }
}

/// Deterministic provider for tests and CI.
///
/// [`FakeProvider::with_reply`] always returns the given text;
/// [`FakeProvider::grounded`] reads the request's input block and writes a
/// short, grounded message in the UI language about the first finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeProvider {
    reply: Option<String>,
}

impl FakeProvider {
    /// A fake that returns `reply` verbatim.
    pub fn with_reply(reply: impl Into<String>) -> Self {
        Self {
            reply: Some(reply.into()),
        }
    }

    /// A fake that writes a grounded reply from the request.
    pub fn grounded() -> Self {
        Self { reply: None }
    }
}

impl Default for FakeProvider {
    fn default() -> Self {
        Self::with_reply(
            r#"{"message":"Good effort. Keep practicing this sound.","words":[],"phonemes":[]}"#,
        )
    }
}

fn fake_reply(input: &PromptInput) -> String {
    let (with, without) = match input.ui_language.as_str() {
        "Simplified Chinese"
        | "Traditional Chinese"
        | "Cantonese (Traditional Chinese characters)" => (
            "做得不错。在 \"{w}\" 里，注意 {ipa} 这个音，再慢慢试一次。",
            "做得很好，发音清楚易懂。",
        ),
        "Japanese" => (
            "よくがんばりました。\"{w}\" の {ipa} の音に気をつけて、もう一度ゆっくり言ってみましょう。",
            "とてもよくできました。聞き取りやすい発音です。",
        ),
        "Korean" => (
            "잘했어요. \"{w}\"에서 {ipa} 소리에 집중해서 천천히 다시 해 보세요.",
            "아주 잘했어요. 알아듣기 쉬운 발음이에요.",
        ),
        "Vietnamese" => (
            "Cố gắng tốt lắm. Trong \"{w}\", hãy chú ý âm {ipa} và thử lại chậm hơn.",
            "Rất tốt. Phát âm của bạn rõ ràng và dễ hiểu.",
        ),
        "Hindi" => (
            "अच्छी कोशिश। \"{w}\" में {ipa} ध्वनि पर ध्यान दें और फिर से धीरे बोलें।",
            "बहुत बढ़िया। आपका उच्चारण साफ़ और समझने में आसान है।",
        ),
        _ => (
            "Good effort. In \"{w}\", focus on the {ipa} sound and try again slowly.",
            "Great work. That was clear and easy to understand.",
        ),
    };
    let first = input
        .findings
        .iter()
        .find_map(|f| f.expected_sound.as_ref().map(|s| (f, s)));
    let out = match first {
        Some((f, s)) => serde_json::json!({
            "message": with.replace("{w}", &f.word).replace("{ipa}", &s.ipa),
            "words": [f.word],
            "phonemes": [s.arpabet],
        }),
        None => serde_json::json!({"message": without, "words": [], "phonemes": []}),
    };
    out.to_string()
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
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let text = match &self.reply {
            Some(r) => r.clone(),
            None => parse_user_message(&request.user)
                .map(|i| fake_reply(&i))
                .ok_or_else(|| LlmError::BadResponse("no coach input block".into()))?,
        };
        Ok(LlmResponse {
            text,
            model: "fake".to_owned(),
            input_tokens: None,
            output_tokens: None,
        })
    }
}
